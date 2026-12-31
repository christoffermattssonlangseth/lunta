//! Import from Zotero: its own database (zotero.sqlite in the Zotero data folder), not an export,
//! so the collection tree, notes, tags, the PDFs and the highlights made in Zotero's reader come
//! along (a BibTeX or RIS export loses the folders and every highlight).
//!
//! Zotero's files are never written or locked: zotero.sqlite and its write-ahead log are copied to
//! a temporary folder first and that copy is read, so a running Zotero is not disturbed and what
//! it has not yet folded into the database (the WAL) is included. The copy is opened read-write
//! only so SQLite can rebuild the WAL's index for it (the -shm file is not copied: one taken from a
//! running Zotero may not match the log copied a moment before); it is deleted afterwards.
//!
//! What is read (Zotero 5, 6 and 7; zotero/resource/schema/userdata.sql): the user's library (group
//! libraries when asked, each in a folder of its own), items and their fields, creators, tags
//! (manual ones; automatic ones when asked), collections (nested), child notes (HTML, as text),
//! attachments (stored files `storage:<name>` in `storage/<key>/`, linked files by their path or
//! `attachments:<relative>` under the base folder of linked files) and, from Zotero 6 on,
//! annotations made in Zotero's reader. Items in the trash, feeds, standalone notes and standalone
//! attachments are left out (and counted).
//!
//! In Lunta: a paper per item (the same DOI, other id or title as one in the library: that paper,
//! filled in), a folder per collection, tags, a paper note per child note, the first PDF when the
//! paper has none, and highlights. A highlight from Zotero has its quote and Zotero's colour (the
//! nearest of Lunta's four) and comment; it is a PDF highlight (`location` "pdf") without `spans`,
//! as made by Lunta versions before spans were kept: the PDF view finds it by its quote, and
//! `position`, roughly where it falls in the paper's text, is worked out from Zotero's page and
//! offset (`approx_position`) to choose between places with the same words. Notes on a page
//! (Zotero's sticky notes and text boxes) become paper notes beginning "Page N:"; images,
//! drawings and highlights in EPUBs and web snapshots are counted and left out. Highlights and
//! notes on a page are placed only in the PDF that is the paper's PDF in Lunta: the attachment
//! copied in, or one byte for byte the same. Highlights of another file (a paper that had its own
//! PDF, a further PDF, a file not on this computer) would be looked for in the wrong text: they
//! are counted (`annotations_deferred`) and left for an import after the paper has that file.
//! Notes on a page of another file come anyway (the owner's choice, 28 Dec 2026: a note is the
//! user's own words, worth more than its place), as paper notes saying the page is in Zotero's copy.
//!
//! Importing again is safe: which paper, folder, note and highlight each Zotero item became is
//! kept in the library (`zotero-import.json`, by Zotero's item keys), so nothing is added twice,
//! and what was deleted in Lunta since stays deleted.

use crate::model::*;
use crate::store::OpKind;
use crate::{Library, ProgressListener};
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Kept in the library's folder: which Lunta paper, folder and annotation each Zotero item became.
pub const MAP_FILE: &str = "zotero-import.json";

// ---------------------------------------------------------------- what is read

/// Zotero's library as read from its database.
#[derive(Clone, Debug, Default)]
pub struct ZoteroLibrary {
    /// The items that are references (not notes, attachments or annotations), not in the trash.
    pub items: Vec<ZoteroItem>,
    pub collections: Vec<ZoteroCollection>,
    /// Group libraries read (library id, name); empty unless groups were asked for.
    pub groups: Vec<(i64, String)>,
    /// References in Zotero's trash.
    pub deleted: u32,
    /// Notes not under a reference.
    pub standalone_notes: u32,
    /// Files and links not under a reference.
    pub standalone_attachments: u32,
    /// References in group libraries, not read (groups not asked for).
    pub group_items_skipped: u32,
    /// The database has annotations (Zotero 6 and later).
    pub has_annotations: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ZoteroItem {
    pub library_id: i64,
    /// Zotero's key for the item ("ABCD2345"), unique in its library.
    pub key: String,
    /// Zotero's item type ("journalArticle").
    pub item_type: String,
    pub meta: PaperMeta,
    pub tags: Vec<String>,
    /// Its collections (`ZoteroCollection::full_key`).
    pub collections: Vec<String>,
    pub notes: Vec<ZoteroNote>,
    pub attachments: Vec<ZoteroAttachment>,
    /// When it was added to Zotero, Unix ms.
    pub added: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ZoteroNote {
    pub key: String,
    /// The note as text (Zotero keeps HTML): paragraphs, "- " list items, "# " headings.
    pub text: String,
    pub added: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ZoteroAttachment {
    pub key: String,
    /// 0 stored file, 1 stored web snapshot, 2 linked file, 3 link, 4 embedded image.
    pub link_mode: i64,
    pub content_type: String,
    /// Where its file is on this computer (None: a link, or a linked file under a base folder
    /// that isn't known). It may not exist (not synced, moved, no access).
    pub path: Option<PathBuf>,
    /// The folder `path` must be inside, with no link on the way (`read_pdf_file`): storage/ for a
    /// stored file, the base folder for one linked under it. None for a linked file at its own
    /// absolute path, the one the user picked in Zotero.
    pub within: Option<PathBuf>,
    pub is_pdf: bool,
    pub annotations: Vec<ZoteroAnnotation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoteroAnnotationKind {
    Highlight,
    Underline,
    Note,
    Image,
    Ink,
    Text,
    Other,
}

impl ZoteroAnnotationKind {
    fn from_code(n: i64) -> Self {
        // Zotero.Annotations.ANNOTATION_TYPE_*
        match n {
            1 => Self::Highlight,
            2 => Self::Note,
            3 => Self::Image,
            4 => Self::Ink,
            5 => Self::Underline,
            6 => Self::Text,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ZoteroAnnotation {
    pub key: String,
    pub kind: ZoteroAnnotationKind,
    /// The text highlighted.
    pub text: String,
    /// The reader's comment on it.
    pub comment: String,
    /// "#ffd400".
    pub color: String,
    /// The page's label as printed ("iv", "12").
    pub page_label: String,
    /// The page, from 0 (its position's pageIndex).
    pub page_index: Option<u32>,
    /// "PPPPP|OOOOOO|TTTTT": page, offset on the page, distance from its top.
    pub sort_index: String,
    pub added: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ZoteroCollection {
    pub library_id: i64,
    pub key: String,
    /// "<library id>/<key>": unique across libraries.
    pub full_key: String,
    pub name: String,
    /// The parent collection's `full_key`.
    pub parent: Option<String>,
}

/// How to read the database.
#[derive(Clone, Debug, Default)]
pub struct ReadOptions {
    /// The base folder of linked files ("attachments:" paths), from Zotero's settings.
    pub base_dir: Option<PathBuf>,
    /// Also read group libraries.
    pub groups: bool,
    /// Also keep the tags Zotero added by itself (from the publisher's keywords).
    pub automatic_tags: bool,
}

/// Reads the user's library from a Zotero data folder (the folder with zotero.sqlite and storage),
/// with the base folder of linked files from Zotero's settings when they can be read.
pub fn read_zotero(data_dir: &Path) -> Result<ZoteroLibrary> {
    let base = locate(&home_dir(), appdata_dir()).base_attachment_dir.map(PathBuf::from);
    read_zotero_with(data_dir, &ReadOptions { base_dir: base, ..Default::default() })
}

pub fn read_zotero_with(data_dir: &Path, o: &ReadOptions) -> Result<ZoteroLibrary> {
    let copy = DbCopy::make(data_dir)?;
    let db = Connection::open_with_flags(&copy.file, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| CoreError::Db(format!("couldn't open the copy of Zotero's database: {e}")))?;
    let r = read_db(&db, data_dir, o);
    drop(db);
    drop(copy);
    r
}

/// A copy of zotero.sqlite (and its write-ahead log) in a temporary folder, removed when dropped.
struct DbCopy {
    dir: PathBuf,
    file: PathBuf,
}

impl DbCopy {
    fn make(data_dir: &Path) -> Result<DbCopy> {
        let src = data_dir.join("zotero.sqlite");
        if !src.is_file() {
            return Err(CoreError::NotFound(format!("no zotero.sqlite in {}: choose Zotero's data folder (Zotero › Settings › Advanced › Files and Folders shows it)", data_dir.display())));
        }
        let dir = std::env::temp_dir().join(format!("lunta-zotero-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let copy = DbCopy { file: dir.join("zotero.sqlite"), dir };
        fs::copy(&src, &copy.file).map_err(|e| CoreError::Io(format!("couldn't copy Zotero's database (quit Zotero and try again): {e}")))?;
        // the log, so changes Zotero hasn't folded into the database yet come along; not the -shm
        // index (SQLite makes it again from the log, a copied one may not match it)
        let wal = data_dir.join("zotero.sqlite-wal");
        if wal.is_file() {
            fs::copy(&wal, copy.dir.join("zotero.sqlite-wal")).map_err(|e| CoreError::Io(format!("couldn't copy Zotero's database log (quit Zotero and try again): {e}")))?;
        }
        Ok(copy)
    }
}

impl Drop for DbCopy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn has_table(db: &Connection, name: &str) -> bool {
    db.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |_| Ok(())).is_ok()
}

/// Every row of a query, its first `n` columns as they are stored (Zotero's columns are loosely typed).
fn rows(db: &Connection, sql: &str, n: usize) -> Result<Vec<Vec<Value>>> {
    let mut st = db.prepare(sql)?;
    let out = st.query_map([], |r| (0..n).map(|k| r.get::<_, Value>(k)).collect::<rusqlite::Result<Vec<Value>>>())?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(out)
}

fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => f.to_string(),
        Value::Text(t) => t.clone(),
        Value::Blob(b) => String::from_utf8_lossy(b).into_owned(),
    }
}

fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Integer(i) => Some(*i),
        Value::Real(f) => Some(*f as i64),
        Value::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
}

/// Item types that aren't references.
const NOT_REFERENCES: [&str; 3] = ["note", "attachment", "annotation"];

struct ItemRow {
    key: String,
    lib: i64,
    kind: String,
    added: i64,
}

fn read_db(db: &Connection, data_dir: &Path, o: &ReadOptions) -> Result<ZoteroLibrary> {
    let mut z = ZoteroLibrary { has_annotations: has_table(db, "itemAnnotations"), ..Default::default() };

    // the user's library, and the groups
    let mut user_lib = None;
    if has_table(db, "libraries") {
        for r in rows(db, "SELECT libraryID, type FROM libraries", 2)? {
            if text(&r[1]) == "user" {
                user_lib = int(&r[0]);
            }
        }
    }
    let user_lib = user_lib.unwrap_or(1);
    let mut groups: BTreeMap<i64, String> = BTreeMap::new();
    if has_table(db, "groups") {
        for r in rows(db, "SELECT libraryID, name FROM groups", 2)? {
            if let Some(l) = int(&r[0]) {
                groups.insert(l, text(&r[1]));
            }
        }
    }
    if o.groups {
        z.groups = groups.iter().map(|(l, n)| (*l, n.clone())).collect();
    }
    let wanted = |lib: i64| lib == user_lib || (o.groups && groups.contains_key(&lib));

    // the tables Zotero 7 makes at startup (with custom types and fields), else the older ones
    let types = if has_table(db, "itemTypesCombined") { "itemTypesCombined" } else { "itemTypes" };
    let fields = if has_table(db, "fieldsCombined") { "fieldsCombined" } else { "fields" };

    let deleted: HashSet<i64> = if has_table(db, "deletedItems") {
        rows(db, "SELECT itemID FROM deletedItems", 1)?.iter().filter_map(|r| int(&r[0])).collect()
    } else {
        HashSet::new()
    };

    let mut items: HashMap<i64, ItemRow> = HashMap::new();
    for r in rows(db, &format!("SELECT i.itemID, i.key, i.libraryID, t.typeName, i.dateAdded FROM items i LEFT JOIN {types} t ON t.itemTypeID = i.itemTypeID"), 5)? {
        let Some(id) = int(&r[0]) else { continue };
        items.insert(id, ItemRow { key: text(&r[1]), lib: int(&r[2]).unwrap_or(0), kind: text(&r[3]), added: sql_time_ms(&text(&r[4])) });
    }
    let is_ref = |row: &ItemRow| !NOT_REFERENCES.contains(&row.kind.as_str()) && !row.kind.is_empty();
    // (an item in the trash, or under one: its notes, files and highlights go with it)
    let live = |id: &i64| !deleted.contains(id);

    let mut refs: Vec<i64> = vec![];
    for (id, row) in &items {
        if !is_ref(row) {
            continue;
        }
        if !wanted(row.lib) {
            if groups.contains_key(&row.lib) && live(id) {
                z.group_items_skipped += 1;
            }
            continue;
        }
        if live(id) {
            refs.push(*id);
        } else {
            z.deleted += 1;
        }
    }
    refs.sort();
    let ref_set: HashSet<i64> = refs.iter().copied().collect();

    // fields
    let mut data: HashMap<i64, HashMap<String, String>> = HashMap::new();
    for r in rows(db, &format!("SELECT d.itemID, f.fieldName, v.value FROM itemData d JOIN {fields} f ON f.fieldID = d.fieldID JOIN itemDataValues v ON v.valueID = d.valueID"), 3)? {
        let Some(id) = int(&r[0]) else { continue };
        if ref_set.contains(&id) {
            data.entry(id).or_default().insert(text(&r[1]), text(&r[2]));
        }
    }

    // creators, in order: (name, creator type)
    let mut creators: HashMap<i64, Vec<(String, String)>> = HashMap::new();
    let sql = if has_table(db, "creatorTypes") {
        "SELECT ic.itemID, c.firstName, c.lastName, c.fieldMode, ct.creatorType FROM itemCreators ic JOIN creators c ON c.creatorID = ic.creatorID LEFT JOIN creatorTypes ct ON ct.creatorTypeID = ic.creatorTypeID ORDER BY ic.itemID, ic.orderIndex"
    } else {
        "SELECT ic.itemID, c.firstName, c.lastName, c.fieldMode, NULL FROM itemCreators ic JOIN creators c ON c.creatorID = ic.creatorID ORDER BY ic.itemID, ic.orderIndex"
    };
    if has_table(db, "itemCreators") && has_table(db, "creators") {
        for r in rows(db, sql, 5)? {
            let Some(id) = int(&r[0]) else { continue };
            if !ref_set.contains(&id) {
                continue;
            }
            let (first, last) = (text(&r[1]).trim().to_string(), text(&r[2]).trim().to_string());
            // fieldMode 1: one field, the whole name (an organisation) in lastName
            let name = if int(&r[3]) == Some(1) || first.is_empty() { last } else { format!("{first} {last}").trim().to_string() };
            if !name.is_empty() {
                creators.entry(id).or_default().push((name, text(&r[4])));
            }
        }
    }

    // tags (type 0: added by the user, 1: by Zotero)
    let mut tags: HashMap<i64, Vec<String>> = HashMap::new();
    if has_table(db, "itemTags") && has_table(db, "tags") {
        for r in rows(db, "SELECT it.itemID, t.name, it.type FROM itemTags it JOIN tags t ON t.tagID = it.tagID ORDER BY it.itemID, t.name", 3)? {
            let Some(id) = int(&r[0]) else { continue };
            let name = text(&r[1]).trim().to_string();
            if ref_set.contains(&id) && !name.is_empty() && (o.automatic_tags || int(&r[2]).unwrap_or(0) == 0) {
                let v = tags.entry(id).or_default();
                if !v.contains(&name) {
                    v.push(name);
                }
            }
        }
    }

    // collections
    let deleted_collections: HashSet<i64> = if has_table(db, "deletedCollections") {
        rows(db, "SELECT collectionID FROM deletedCollections", 1)?.iter().filter_map(|r| int(&r[0])).collect()
    } else {
        HashSet::new()
    };
    let mut coll_key: HashMap<i64, String> = HashMap::new();
    let mut coll_rows = vec![];
    if has_table(db, "collections") {
        for r in rows(db, "SELECT collectionID, collectionName, parentCollectionID, libraryID, key FROM collections ORDER BY collectionID", 5)? {
            let (Some(id), Some(lib)) = (int(&r[0]), int(&r[3])) else { continue };
            if !wanted(lib) || deleted_collections.contains(&id) {
                continue;
            }
            let key = text(&r[4]);
            coll_key.insert(id, format!("{lib}/{key}"));
            coll_rows.push((id, text(&r[1]), int(&r[2]), lib, key));
        }
    }
    for (_, name, parent, lib, key) in coll_rows {
        z.collections.push(ZoteroCollection {
            library_id: lib,
            full_key: format!("{lib}/{key}"),
            key,
            name: name.trim().to_string(),
            // (a parent in the trash: at the top)
            parent: parent.and_then(|p| coll_key.get(&p).cloned()),
        });
    }
    let mut in_colls: HashMap<i64, Vec<String>> = HashMap::new();
    if has_table(db, "collectionItems") {
        for r in rows(db, "SELECT collectionID, itemID FROM collectionItems ORDER BY collectionID", 2)? {
            let (Some(c), Some(i)) = (int(&r[0]), int(&r[1])) else { continue };
            if let (Some(k), true) = (coll_key.get(&c), ref_set.contains(&i)) {
                in_colls.entry(i).or_default().push(k.clone());
            }
        }
    }

    // notes: those under a reference become its notes
    let mut notes: HashMap<i64, Vec<ZoteroNote>> = HashMap::new();
    if has_table(db, "itemNotes") {
        for r in rows(db, "SELECT itemID, parentItemID, note FROM itemNotes ORDER BY itemID", 3)? {
            let Some(id) = int(&r[0]) else { continue };
            let Some(row) = items.get(&id) else { continue };
            // (attachments keep a note of their own in this table too)
            if row.kind != "note" || !wanted(row.lib) || !live(&id) {
                continue;
            }
            match int(&r[1]) {
                Some(p) if ref_set.contains(&p) => {
                    notes.entry(p).or_default().push(ZoteroNote { key: row.key.clone(), text: note_text(&text(&r[2])), added: row.added });
                }
                Some(_) => {} // under an item in the trash
                None => z.standalone_notes += 1,
            }
        }
    }

    // annotations, by the attachment they were made in
    let mut annotations: HashMap<i64, Vec<ZoteroAnnotation>> = HashMap::new();
    if z.has_annotations {
        for r in rows(db, "SELECT itemID, parentItemID, type, text, comment, color, pageLabel, sortIndex, position FROM itemAnnotations ORDER BY parentItemID, sortIndex", 9)? {
            let (Some(id), Some(parent)) = (int(&r[0]), int(&r[1])) else { continue };
            let Some(row) = items.get(&id) else { continue };
            if !live(&id) {
                continue;
            }
            let position: serde_json::Value = serde_json::from_str(&text(&r[8])).unwrap_or(serde_json::Value::Null);
            annotations.entry(parent).or_default().push(ZoteroAnnotation {
                key: row.key.clone(),
                kind: ZoteroAnnotationKind::from_code(int(&r[2]).unwrap_or(0)),
                text: text(&r[3]),
                comment: text(&r[4]),
                color: text(&r[5]),
                page_label: text(&r[6]).trim().to_string(),
                page_index: position.get("pageIndex").and_then(|p| p.as_u64()).map(|p| p as u32),
                sort_index: text(&r[7]),
                added: row.added,
            });
        }
    }

    // attachments
    let mut attachments: HashMap<i64, Vec<ZoteroAttachment>> = HashMap::new();
    if has_table(db, "itemAttachments") {
        for r in rows(db, "SELECT itemID, parentItemID, linkMode, contentType, path FROM itemAttachments ORDER BY itemID", 5)? {
            let Some(id) = int(&r[0]) else { continue };
            let Some(row) = items.get(&id) else { continue };
            if !wanted(row.lib) || !live(&id) {
                continue;
            }
            let link_mode = int(&r[2]).unwrap_or(-1);
            let content_type = text(&r[3]);
            let raw = text(&r[4]);
            let (path, within) = attachment_path(data_dir, o.base_dir.as_deref(), &row.key, link_mode, &raw).unzip();
            let is_pdf = matches!(link_mode, 0 | 1 | 2)
                && (content_type.eq_ignore_ascii_case("application/pdf") || raw.to_lowercase().ends_with(".pdf"));
            let a = ZoteroAttachment { key: row.key.clone(), link_mode, content_type, path, within: within.flatten(), is_pdf, annotations: annotations.remove(&id).unwrap_or_default() };
            match int(&r[1]) {
                Some(p) if ref_set.contains(&p) => attachments.entry(p).or_default().push(a),
                Some(_) => {}
                None => z.standalone_attachments += 1,
            }
        }
    }

    for id in refs {
        let row = &items[&id];
        let f = data.remove(&id).unwrap_or_default();
        let meta = meta_from(&row.kind, &f, creators.get(&id).map(Vec::as_slice).unwrap_or(&[]));
        z.items.push(ZoteroItem {
            library_id: row.lib,
            key: row.key.clone(),
            item_type: row.kind.clone(),
            meta,
            tags: tags.remove(&id).unwrap_or_default(),
            collections: in_colls.remove(&id).unwrap_or_default(),
            notes: notes.remove(&id).unwrap_or_default(),
            attachments: attachments.remove(&id).unwrap_or_default(),
            added: row.added,
        });
    }
    Ok(z)
}

/// The largest attachment the import copies into the library.
const MAX_PDF_BYTES: u64 = 512 * 1024 * 1024;

/// An attachment's bytes, only if it is a real PDF: a regular file (not a link to somewhere
/// else), at most `MAX_PDF_BYTES`, beginning as a PDF does, and inside `within` (Zotero's
/// storage folder, the base folder of linked files) with no link to somewhere else on the way
/// there. Zotero's database says where its files are and what they are; this keeps an odd entry
/// from bringing any other file into the library (and on to every device it syncs to). The file
/// is opened without following a link, and what was opened is what is checked and read.
fn read_pdf_file(p: &Path, within: Option<&Path>) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};
    if let Some(root) = within {
        // every folder between root and the file is a plain one (not storage/<key> -> elsewhere);
        // root itself may be anywhere, as Zotero's settings say
        let parent = p.parent().ok_or_else(|| Error::new(ErrorKind::InvalidInput, "no folder"))?;
        let rel = parent.strip_prefix(root).map_err(|_| Error::new(ErrorKind::InvalidInput, "not inside Zotero's folder"))?;
        let mut at = root.to_path_buf();
        for c in rel.components() {
            let std::path::Component::Normal(c) = c else {
                return Err(Error::new(ErrorKind::InvalidInput, "not inside Zotero's folder"));
            };
            at.push(c);
            if !fs::symlink_metadata(&at)?.file_type().is_dir() {
                return Err(Error::new(ErrorKind::InvalidInput, "its folder is a link to somewhere else"));
            }
        }
    }
    if fs::symlink_metadata(p)?.file_type().is_symlink() {
        return Err(Error::new(ErrorKind::InvalidInput, "not a plain file"));
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: a link is opened as itself, and refused below
        opts.custom_flags(0x0020_0000);
    }
    let f = opts.open(p)?;
    let m = f.metadata()?;
    if !m.file_type().is_file() {
        return Err(Error::new(ErrorKind::InvalidInput, "not a plain file"));
    }
    if m.len() > MAX_PDF_BYTES {
        return Err(Error::new(ErrorKind::InvalidInput, "larger than 512 MB"));
    }
    let mut d = Vec::with_capacity(m.len() as usize);
    f.take(MAX_PDF_BYTES + 1).read_to_end(&mut d)?;
    // "%PDF-" in the first KB, as PDF readers allow
    if !d.windows(5).take(1024).any(|w| w == b"%PDF-") {
        return Err(Error::new(ErrorKind::InvalidData, "not a PDF"));
    }
    Ok(d)
}

/// Where an attachment's file is, and the folder it must stay inside (`read_pdf_file`): a stored
/// file ("storage:paper.pdf") in `storage/<key>/`, a linked file ("attachments:Papers/x.pdf")
/// under the base folder of linked files, or one at its absolute path (no "..": the path the
/// user picked in Zotero, as it is).
fn attachment_path(data_dir: &Path, base: Option<&Path>, key: &str, link_mode: i64, raw: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    match link_mode {
        0 | 1 => {
            // a stored file is one name in the item's own folder, storage/<key>/: nothing that
            // climbs out of it
            let name = raw.strip_prefix("storage:").unwrap_or(raw);
            let plain = |s: &str| !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', '\0']);
            if !plain(name) || !plain(key) || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
                return None;
            }
            let storage = data_dir.join("storage");
            Some((storage.join(key).join(name), Some(storage)))
        }
        2 => match raw.strip_prefix("attachments:") {
            Some(rel) => {
                let parts: Vec<&str> = rel.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
                if parts.is_empty() || parts.iter().any(|p| *p == "." || *p == ".." || p.contains(['\0', ':'])) {
                    return None;
                }
                base.map(|b| (parts.iter().fold(b.to_path_buf(), |p, part| p.join(part)), Some(b.to_path_buf())))
            }
            None => {
                let p = PathBuf::from(raw);
                let plain = p.components().all(|c| !matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir));
                (p.is_absolute() && plain).then_some((p, None))
            }
        },
        _ => None,
    }
}

/// A Zotero item's fields as Lunta's details.
fn meta_from(kind: &str, f: &HashMap<String, String>, creators: &[(String, String)]) -> PaperMeta {
    let get = |names: &[&str]| names.iter().filter_map(|n| f.get(*n)).map(|v| v.trim()).find(|v| !v.is_empty()).unwrap_or("").to_string();
    let extra = get(&["extra"]);
    let from_extra = |label: &str| {
        extra.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(label).then(|| v.trim().to_string()).filter(|v| !v.is_empty())
        })
    };
    let doi_field = get(&["DOI"]);
    let doi = crate::metadata::doi_in(&doi_field)
        .or_else(|| from_extra("DOI").and_then(|d| crate::metadata::doi_in(&d)))
        .unwrap_or_default();
    let url = get(&["url"]);
    let arxiv = from_extra("arXiv")
        .and_then(|a| crate::metadata::arxiv_in(&format!("arXiv:{a}")))
        .or_else(|| crate::metadata::arxiv_in(&get(&["archiveID"])))
        .or_else(|| crate::metadata::arxiv_in(&url))
        .unwrap_or_default();
    let pmcid = from_extra("PMCID").map(|p| if p.to_uppercase().starts_with("PMC") { p.to_uppercase() } else { format!("PMC{p}") }).unwrap_or_default();
    let pmid = from_extra("PMID").filter(|p| p.chars().all(|c| c.is_ascii_digit())).unwrap_or_default();
    let authors: Vec<String> = {
        let a: Vec<String> = creators.iter().filter(|(_, t)| t == "author" || t.is_empty()).map(|(n, _)| n.clone()).collect();
        // a book edited, a film directed…: whoever is named first is its maker
        if a.is_empty() {
            creators.iter().filter(|(_, t)| t != "editor" && t != "seriesEditor" && t != "translator").map(|(n, _)| n.clone()).collect()
        } else {
            a
        }
    };
    let journal = if kind == "preprint" {
        get(&["repository", "publisher", "publicationTitle"])
    } else {
        get(&["publicationTitle", "bookTitle", "proceedingsTitle", "websiteTitle", "blogTitle", "forumTitle", "encyclopediaTitle", "dictionaryTitle", "programTitle"])
    };
    let publisher = if kind == "preprint" { String::new() } else { get(&["publisher", "university", "institution", "company", "label", "distributor", "studio", "network"]) };
    let accessed = get(&["accessDate"]).chars().take(10).collect::<String>();
    PaperMeta {
        title: get(&["title", "caseName", "nameOfAct", "subject"]),
        authors,
        date: zotero_date(&get(&["date"])),
        journal,
        volume: get(&["volume", "codeVolume", "reporterVolume"]),
        issue: get(&["issue"]),
        pages: get(&["pages"]).replace(['–', '—'], "-"),
        publisher,
        doi,
        pmid,
        pmcid,
        arxiv,
        url,
        abstract_text: get(&["abstractNote"]),
        keywords: vec![],
        license: get(&["rights"]),
        work_type: work_type(kind).to_string(),
        series: get(&["series", "seriesTitle"]),
        accessed: if accessed.len() == 10 && accessed.as_bytes()[4] == b'-' { accessed } else { String::new() },
        abstract_left_out: false,
    }
}

/// Zotero's item type as Lunta stores a work type ("" when Lunta should work it out).
fn work_type(kind: &str) -> &'static str {
    match kind {
        "journalArticle" => "journal-article",
        "magazineArticle" => "article-magazine",
        "newspaperArticle" => "article-newspaper",
        "conferencePaper" => "proceedings-article",
        "bookSection" => "book-chapter",
        "encyclopediaArticle" | "dictionaryEntry" => "reference-entry",
        "book" => "book",
        "preprint" => "posted-content",
        "report" => "report",
        "thesis" => "dissertation",
        "dataset" => "dataset",
        "standard" => "standard",
        "webpage" | "forumPost" => "webpage",
        "blogPost" => "post-weblog",
        _ => "",
    }
}

/// A Zotero date as Lunta keeps one ("2024", "2024-03", "2024-03-12"). Zotero stores what it
/// could read of a date before what was typed: "2024-03-00 March 2024", "0000-00-00 Spring".
pub fn zotero_date(v: &str) -> String {
    let v = v.trim();
    let (sql, rest) = v.split_once(' ').unwrap_or((v, ""));
    let parts: Vec<&str> = sql.split('-').collect();
    if parts.len() == 3 && parts[0].len() == 4 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) && parts[0] != "0000" {
        let mut out = parts[0].to_string();
        if parts[1] != "00" {
            out += &format!("-{}", parts[1]);
            if parts[2] != "00" {
                out += &format!("-{}", parts[2]);
            }
        }
        return out;
    }
    // as typed: its year, if it has one
    let source = if parts.len() == 3 && parts[0] == "0000" { rest } else { v };
    regex::Regex::new(r"\b(1[5-9]\d\d|20\d\d)\b").unwrap().captures(source).map(|c| c[1].to_string()).unwrap_or_default()
}

/// "YYYY-MM-DD HH:MM:SS" (UTC, as Zotero keeps times) as Unix ms; 0 if it isn't one.
pub fn sql_time_ms(s: &str) -> i64 {
    let d: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
    if d.len() < 3 || d[0] < 1970 {
        return 0;
    }
    let (y, m, day) = (d[0], d[1], d[2]);
    let (h, mi, sec) = (d.get(3).copied().unwrap_or(0), d.get(4).copied().unwrap_or(0), d.get(5).copied().unwrap_or(0));
    // days from the civil date (Howard Hinnant's algorithm)
    let yy = if m <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    ((days * 86400) + h * 3600 + mi * 60 + sec) * 1000
}

/// A Zotero note (HTML) as text: a blank line between paragraphs, "- " before list items, "#"s
/// before headings, entities decoded; script and style left out.
pub fn note_text(html: &str) -> String {
    fn put_text(out: &mut String, s: &str) {
        let mut t = String::new();
        crate::highlight::decode_into(s, &mut t);
        for (k, w) in t.split(|c: char| c.is_whitespace() && c != '\u{a0}').enumerate() {
            if k > 0 && !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            out.push_str(&w.replace('\u{a0}', " "));
        }
    }
    fn brk(out: &mut String, n: usize) {
        while out.ends_with(' ') {
            out.pop();
        }
        if out.is_empty() {
            return;
        }
        let have = out.chars().rev().take_while(|c| *c == '\n').count();
        for _ in have..n {
            out.push('\n');
        }
    }
    let mut out = String::new();
    let mut rest = html;
    let mut skip: Option<String> = None;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if skip.is_none() {
                put_text(&mut out, rest);
            }
            break;
        };
        if skip.is_none() {
            put_text(&mut out, &rest[..lt]);
        }
        let after = &rest[lt..];
        let Some(gt) = after.find('>') else { break };
        let tag = &after[1..gt];
        rest = &after[gt + 1..];
        let closing = tag.starts_with('/');
        let name = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        if let Some(s) = &skip {
            if closing && *s == name {
                skip = None;
            }
            continue;
        }
        match name.as_str() {
            "script" | "style" if !closing && !tag.ends_with('/') => skip = Some(name.clone()),
            "br" => brk(&mut out, 1),
            "li" if !closing => {
                brk(&mut out, 1);
                out.push_str("- ");
            }
            "li" | "tr" => brk(&mut out, 1),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                brk(&mut out, 2);
                if !closing {
                    let n = name[1..].parse::<usize>().unwrap_or(1);
                    out.push_str(&"#".repeat(n));
                    out.push(' ');
                }
            }
            "p" | "div" | "blockquote" | "pre" | "ul" | "ol" | "table" | "hr" => brk(&mut out, 2),
            "td" | "th" if closing => out.push(' '),
            _ => {}
        }
    }
    let lines: Vec<&str> = out.lines().map(str::trim_end).collect();
    let mut s = String::new();
    let mut blank = 0;
    for l in lines {
        if l.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !s.is_empty() {
            s.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        s.push_str(l.trim_start());
    }
    s
}

/// The nearest of Lunta's highlight colours to one of Zotero's ("#ffd400" yellow, "#ff6666" red →
/// pink, "#5fb236" green, "#2ea8e5" blue, "#a28ae5" purple → blue, "#e56eee" magenta → pink,
/// "#f19837" orange → yellow, "#aaaaaa" grey → green). Yellow when it can't be read.
pub fn nearest_color(hex: &str) -> &'static str {
    let h = hex.trim().trim_start_matches('#');
    let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    if h.len() != 6 || !h.is_ascii() {
        return "yellow";
    }
    let channel = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(i32::from);
    let (Some(r), Some(g), Some(b)) = (channel(0), channel(2), channel(4)) else { return "yellow" };
    // Lunta's colours as the apps draw them (apple/Shared/Highlights.swift)
    const PALETTE: [(&str, (i32, i32, i32)); 4] = [("yellow", (250, 212, 77)), ("green", (140, 209, 122)), ("blue", (122, 184, 242)), ("pink", (245, 143, 179))];
    PALETTE.iter().min_by_key(|(_, (pr, pg, pb))| (r - pr).pow(2) + (g - pg).pow(2) + (b - pb).pow(2)).map(|(n, _)| *n).unwrap_or("yellow")
}

/// Roughly where a Zotero highlight falls in the paper's text, as a Lunta PDF highlight's
/// `position` counts (the characters of the pages before, then the offset on its page): Zotero's
/// page and its offset on the page (from `sortIndex`, "PPPPP|OOOOOO|TTTTT"), pages taken as 3000
/// characters. Only orders highlights and picks the nearer of two places with the same words.
pub fn approx_position(a: &ZoteroAnnotation) -> String {
    let mut parts = a.sort_index.split('|');
    let page = a.page_index.map(|p| p as u64).or_else(|| parts.next().and_then(|p| p.trim().parse().ok()));
    if a.page_index.is_some() {
        parts.next();
    }
    let offset: u64 = parts.next().and_then(|p| p.trim().parse().ok()).unwrap_or(0);
    match page {
        Some(p) => (p * 3000 + offset.min(2999)).to_string(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------- finding the Zotero folder

/// Where Zotero keeps its things on this computer, from its settings (prefs.js in its profile).
#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct ZoteroLocation {
    /// The data folder (with zotero.sqlite and storage), if one was found.
    pub data_dir: Option<String>,
    /// The base folder of linked files (Settings › Advanced › Files and Folders), if one is set.
    pub base_attachment_dir: Option<String>,
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

/// True if the folder is a Zotero data folder (it has zotero.sqlite).
pub fn is_data_dir(dir: &Path) -> bool {
    dir.join("zotero.sqlite").is_file()
}

/// Zotero's profile folders' prefs.js files, the most recently changed first: macOS
/// ~/Library/Application Support/Zotero/Profiles/*, Windows %APPDATA%\Zotero\Zotero\Profiles\*,
/// Linux ~/.zotero/zotero/*.
fn prefs_files(home: &Path, appdata: Option<PathBuf>) -> Vec<PathBuf> {
    let appdata = appdata.unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let roots = [
        home.join("Library").join("Application Support").join("Zotero").join("Profiles"),
        appdata.join("Zotero").join("Zotero").join("Profiles"),
        home.join(".zotero").join("zotero"),
    ];
    let mut out: Vec<(std::time::SystemTime, PathBuf)> = vec![];
    for r in roots {
        let Ok(dir) = fs::read_dir(&r) else { continue };
        for e in dir.flatten() {
            let p = e.path().join("prefs.js");
            if let Ok(m) = fs::metadata(&p) {
                out.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), p));
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().map(|(_, p)| p).collect()
}

/// A setting's value in prefs.js (`user_pref("name", value);`, the last one), strings unquoted.
pub fn pref_value(prefs: &str, name: &str) -> Option<String> {
    let needle = format!("user_pref(\"{name}\",");
    let line = prefs.lines().map(str::trim).filter(|l| l.starts_with(&needle)).last()?;
    let v = line[needle.len()..].trim();
    let v = v.strip_suffix(';').unwrap_or(v).trim();
    let v = v.strip_suffix(')')?.trim();
    match v.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        Some(q) => Some(js_unescape(q)),
        None => Some(v.to_string()),
    }
}

fn js_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

/// Where Zotero's data folder and its base folder of linked files are, under this home folder:
/// the data folder Zotero's settings name (a custom one), else ~/Zotero (%USERPROFILE%\Zotero on
/// Windows), else (Zotero 4) the profile's own zotero folder. Only reads.
pub fn locate(home: &Path, appdata: Option<PathBuf>) -> ZoteroLocation {
    let mut loc = ZoteroLocation::default();
    let prefs = prefs_files(home, appdata);
    for p in &prefs {
        let Ok(text) = fs::read_to_string(p) else { continue };
        if loc.base_attachment_dir.is_none() {
            loc.base_attachment_dir = pref_value(&text, "extensions.zotero.baseAttachmentPath").filter(|b| !b.trim().is_empty());
        }
        if loc.data_dir.is_none() && pref_value(&text, "extensions.zotero.useDataDir").as_deref() != Some("false") {
            loc.data_dir = pref_value(&text, "extensions.zotero.dataDir").filter(|d| is_data_dir(Path::new(d)));
        }
    }
    if loc.data_dir.is_none() {
        let default = home.join("Zotero");
        if is_data_dir(&default) {
            loc.data_dir = Some(default.to_string_lossy().into_owned());
        }
    }
    if loc.data_dir.is_none() {
        loc.data_dir = prefs.iter().filter_map(|p| p.parent()).map(|d| d.join("zotero")).find(|d| is_data_dir(d)).map(|d| d.to_string_lossy().into_owned());
    }
    loc
}

/// Where Zotero's data folder and base folder of linked files are (see `locate`). `home`: the
/// user's home folder (a sandboxed Mac app's own HOME is its container: pass the real one, or let
/// the person choose the folder); None: HOME (USERPROFILE on Windows).
#[uniffi::export]
pub fn zotero_locate(home: Option<String>) -> ZoteroLocation {
    let home = home.filter(|h| !h.trim().is_empty()).map(PathBuf::from).unwrap_or_else(home_dir);
    locate(&home, appdata_dir())
}

/// True if the folder is a Zotero data folder (it has zotero.sqlite): a picked folder can be checked.
#[uniffi::export]
pub fn zotero_is_data_dir(path: String) -> bool {
    is_data_dir(Path::new(&path))
}

// ---------------------------------------------------------------- importing

#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct ZoteroImportOptions {
    /// Also import the group libraries, each into a folder named after the group.
    pub include_groups: bool,
    /// Also the tags Zotero added by itself (the publisher's keywords); otherwise only the
    /// person's own tags.
    pub automatic_tags: bool,
    /// The base folder of linked files ("attachments:" paths); None: from Zotero's settings, if
    /// they can be read; "": none.
    pub base_attachment_dir: Option<String>,
}

#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct ZoteroImportReport {
    /// Papers added to Lunta.
    pub added: u32,
    /// Items that were papers in Lunta already (the same DOI, other id or title, or imported
    /// before), filled in.
    pub matched: u32,
    /// Items in Zotero's trash.
    pub skipped_deleted: u32,
    /// Standalone notes and files, and items with neither a title nor a DOI.
    pub skipped_not_papers: u32,
    /// Items imported before whose paper was deleted in Lunta since: not added again.
    pub skipped_removed_in_lunta: u32,
    /// Items for papers in Lunta kept away from AI or added without online lookups: not added again
    /// (a plain copy would undo that).
    pub skipped_protected: u32,
    /// Items in group libraries, not imported (groups not asked for).
    pub group_items_skipped: u32,
    /// Folders made (for collections and groups).
    pub collections: u32,
    /// Notes added (Zotero's child notes).
    pub notes: u32,
    /// Highlights added (Zotero's highlights and underlines).
    pub highlights: u32,
    /// Notes on a page added (Zotero's sticky notes and text boxes), as paper notes.
    pub page_notes: u32,
    /// Image and ink annotations, and those in EPUBs and web snapshots: not imported.
    pub annotations_skipped: u32,
    /// Highlights made in a Zotero PDF that isn't the paper's PDF in Lunta (another file, or not
    /// on this computer to compare): left for later, as they would be looked for in the wrong
    /// file (that file's notes on a page come anyway, in `page_notes`). Not kept as imported, so importing again after the paper
    /// has that PDF (Replace PDF with Zotero's) brings them.
    pub annotations_deferred: u32,
    /// The titles of the papers with highlights left for later.
    pub deferred_papers: Vec<String>,
    /// PDFs copied in.
    pub files_attached: u32,
    /// PDFs Zotero lists whose file isn't on this computer (or can't be read here).
    pub files_missing: u32,
    /// Further PDFs of papers that got (or had) one: not attached, their paths.
    pub other_pdfs: Vec<String>,
    pub problems: Vec<String>,
    /// Papers added or matched (to make reading views for afterwards).
    pub paper_ids: Vec<String>,
}

/// What earlier imports made of Zotero's items ("<library id>/<key>"): kept in `MAP_FILE`.
#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
struct ZoteroMap {
    /// Item -> paper id.
    items: BTreeMap<String, String>,
    /// Collection (or "group/<library id>") -> folder id.
    collections: BTreeMap<String, String>,
    /// Notes and annotations imported.
    annotations: BTreeSet<String>,
}

/// Empty only if there is none: one still syncing (or an iCloud placeholder) is an error, else
/// this import would add again what earlier ones did (and papers deleted since) and write over it.
fn load_map(path: &Path) -> Result<ZoteroMap> {
    crate::foryou::state::read_to_change(path)
}

fn save_map(path: &Path, map: &ZoteroMap) -> Result<()> {
    let data = serde_json::to_vec_pretty(map).map_err(|e| CoreError::Invalid(e.to_string()))?;
    let tmp = path.with_extension(format!("json.tmp-{}", uuid::Uuid::new_v4()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// A Lunta annotation id for a Zotero note or annotation: the same on every import.
fn annotation_id(library_id: i64, key: &str) -> String {
    format!("zotero-{library_id}-{key}")
}

/// The attachment's file is on this computer.
fn present(a: &ZoteroAttachment) -> bool {
    a.path.as_ref().is_some_and(|p| p.is_file())
}

/// The attachment's file is byte for byte this one (the paper's PDF in Lunta). Sizes first, so
/// another file is told apart without reading it.
fn same_pdf(a: &ZoteroAttachment, lunta: &Path) -> bool {
    let Some(p) = a.path.as_ref() else { return false };
    let size = |p: &Path| fs::metadata(p).ok().map(|m| m.len());
    if size(p).is_none() || size(p) != size(lunta) {
        return false;
    }
    match (read_pdf_file(p, a.within.as_deref()), fs::read(lunta)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// A Zotero annotation the import makes a highlight or a note of (not an image, a drawing, or
/// an empty one).
/// A highlight or underline with words: placed by its quote, so only in the PDF it was made in.
fn is_mark(z: &ZoteroAnnotation) -> bool {
    matches!(z.kind, ZoteroAnnotationKind::Highlight | ZoteroAnnotationKind::Underline) && !one_line(&z.text).is_empty()
}

/// What a note on a page says: its comment, else its words.
fn page_note_body(z: &ZoteroAnnotation) -> String {
    if !z.comment.trim().is_empty() {
        if z.comment.contains('<') { note_text(&z.comment) } else { z.comment.trim().to_string() }
    } else {
        one_line(&z.text)
    }
}

fn importable(z: &ZoteroAnnotation) -> bool {
    match z.kind {
        ZoteroAnnotationKind::Image | ZoteroAnnotationKind::Ink | ZoteroAnnotationKind::Other => false,
        _ => !z.text.trim().is_empty() || !z.comment.trim().is_empty(),
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[uniffi::export]
impl Library {
    /// Imports a Zotero library from its data folder (the folder with zotero.sqlite; `zotero_locate`
    /// finds it): papers (matched to those in Lunta by DOI, other ids or title), collections as
    /// folders, tags, notes, the first PDF of each paper that has none, and highlights made in
    /// Zotero's reader. Zotero's files are only read (a copy of its database is). Importing again
    /// adds only what is new. Blocking: call off the main thread; reading views are left to the
    /// app (`paper_ids`).
    pub fn import_zotero(&self, data_dir: String, options: ZoteroImportOptions, progress: Option<Arc<dyn ProgressListener>>) -> Result<ZoteroImportReport> {
        let say = |m: String| {
            if let Some(p) = &progress {
                p.on_progress(m);
            }
        };
        say("Reading Zotero's database…".into());
        // (Some(""): none, and Zotero's settings aren't read)
        let base = match &options.base_attachment_dir {
            Some(b) => Some(b.trim()).filter(|b| !b.is_empty()).map(PathBuf::from),
            None => zotero_locate(None).base_attachment_dir.map(PathBuf::from),
        };
        let z = read_zotero_with(Path::new(&data_dir), &ReadOptions { base_dir: base, groups: options.include_groups, automatic_tags: options.automatic_tags })?;
        let mut rep = ZoteroImportReport {
            skipped_deleted: z.deleted,
            skipped_not_papers: z.standalone_notes + z.standalone_attachments,
            group_items_skipped: z.group_items_skipped,
            ..Default::default()
        };
        let map_path = self.inner.lock().unwrap().store.root.join(MAP_FILE);
        let mut map = load_map(&map_path)?;
        let folders = self.zotero_folders(&z, &mut map, &mut rep)?;
        let mut known: HashSet<String> = {
            let g = self.inner.lock().unwrap();
            g.state.annotations.values().flat_map(|m| m.keys().cloned()).collect()
        };
        let total = z.items.len();
        for (n, it) in z.items.iter().enumerate() {
            say(format!("Importing {} of {total}: {}", n + 1, it.meta.title));
            if let Err(e) = self.zotero_item(it, &folders, &mut map, &mut known, &mut rep) {
                let name = if it.meta.title.is_empty() { it.key.clone() } else { it.meta.title.clone() };
                rep.problems.push(format!("{name}: {e}"));
            }
            if n % 25 == 24 {
                if let Err(e) = save_map(&map_path, &map) {
                    rep.problems.push(format!("couldn't keep what was imported (importing again may add notes twice): {e}"));
                }
            }
        }
        if let Err(e) = save_map(&map_path, &map) {
            rep.problems.push(format!("couldn't keep what was imported (importing again may add notes twice): {e}"));
        }
        self.reindex()?;
        Ok(rep)
    }
}

impl Library {
    /// The folders for the collections (and groups), made where needed: collection full key (or
    /// "group/<library id>") -> folder id. A folder made by an earlier import is used again, else
    /// one of the same name in the same place.
    fn zotero_folders(&self, z: &ZoteroLibrary, map: &mut ZoteroMap, rep: &mut ZoteroImportReport) -> Result<HashMap<String, String>> {
        let mut out: HashMap<String, String> = HashMap::new();
        for (lib, name) in &z.groups {
            let key = format!("group/{lib}");
            let name = if name.trim().is_empty() { format!("Zotero group {lib}") } else { name.trim().to_string() };
            let id = self.zotero_folder(&key, &name, None, map, rep)?;
            out.insert(key, id);
        }
        let known: HashSet<&str> = z.collections.iter().map(|c| c.full_key.as_str()).collect();
        let mut left: Vec<&ZoteroCollection> = z.collections.iter().collect();
        while !left.is_empty() {
            let mut next = vec![];
            let mut progressed = false;
            for c in left {
                let parent = match &c.parent {
                    Some(p) if known.contains(p.as_str()) => match out.get(p) {
                        Some(id) => Some(id.clone()),
                        None => {
                            next.push(c);
                            continue;
                        }
                    },
                    _ => out.get(&format!("group/{}", c.library_id)).cloned(),
                };
                let name = if c.name.is_empty() { "Untitled".to_string() } else { c.name.clone() };
                let id = self.zotero_folder(&c.full_key, &name, parent, map, rep)?;
                out.insert(c.full_key.clone(), id);
                progressed = true;
            }
            if !progressed {
                for c in &next {
                    rep.problems.push(format!("collection {}: its parent collections go round in a circle; not imported", c.name));
                }
                break;
            }
            left = next;
        }
        Ok(out)
    }

    fn zotero_folder(&self, key: &str, name: &str, parent: Option<String>, map: &mut ZoteroMap, rep: &mut ZoteroImportReport) -> Result<String> {
        let folders = self.inner.lock().unwrap().state.collections.clone();
        // the one made last time, wherever it was moved and whatever it was renamed to
        if let Some(id) = map.collections.get(key).filter(|id| folders.contains_key(*id)) {
            return Ok(id.clone());
        }
        if let Some((id, _)) = folders.iter().find(|(_, (n, p))| n.trim().eq_ignore_ascii_case(name) && *p == parent) {
            map.collections.insert(key.to_string(), id.clone());
            return Ok(id.clone());
        }
        let c = self.create_collection(name.to_string(), parent)?;
        rep.collections += 1;
        map.collections.insert(key.to_string(), c.id.clone());
        Ok(c.id)
    }

    fn has_pdf_file(&self, id: &str) -> bool {
        self.inner.lock().unwrap().store.has_file(id, FileKind::Pdf)
    }

    fn zotero_item(&self, it: &ZoteroItem, folders: &HashMap<String, String>, map: &mut ZoteroMap, known: &mut HashSet<String>, rep: &mut ZoteroImportReport) -> Result<()> {
        if it.meta.title.trim().is_empty() && it.meta.doi.trim().is_empty() {
            rep.skipped_not_papers += 1;
            return Ok(());
        }
        let item_key = format!("{}/{}", it.library_id, it.key);
        let mapped = map.items.get(&item_key).cloned();
        if let Some(id) = &mapped {
            // deleted for good, or in Recently Deleted (put back from there if wanted, not imported again)
            let removed = { let g = self.inner.lock().unwrap(); g.state.deleted.contains(id) || g.state.trashed.contains_key(id) };
            if self.paper(id.clone()).is_none() && removed {
                rep.skipped_removed_in_lunta += 1;
                return Ok(());
            }
        }
        // the paper it became last time; else the same DOI or other id; else the same title,
        // unless their ids differ (two works)
        let existing = mapped
            .and_then(|id| self.paper(id))
            .or_else(|| self.doi_match(&it.meta.doi, true))
            .or_else(|| self.find_by_other_id(&it.meta, None).and_then(|id| self.paper(id)))
            .or_else(|| self.title_match(&it.meta, true));

        let pdfs: Vec<&ZoteroAttachment> = it.attachments.iter().filter(|a| a.is_pdf).collect();
        rep.files_missing += pdfs.iter().filter(|a| !present(a)).count() as u32;
        let first = pdfs.iter().find(|a| present(a)).copied();
        let read = |a: &ZoteroAttachment, rep: &mut ZoteroImportReport| -> Option<Vec<u8>> {
            let p = a.path.as_ref()?;
            match read_pdf_file(p, a.within.as_deref()) {
                Ok(d) => Some(d),
                Err(e) => {
                    rep.problems.push(format!("{}: couldn't read {}: {e}", it.meta.title, p.display()));
                    None
                }
            }
        };
        // the attachment whose file became the paper's PDF in this import
        let mut copied: Option<String> = None;
        let paper_id = match existing {
            Some(p) => {
                let mut m = p.meta.clone();
                crate::merge_meta(&mut m, &it.meta);
                if m != p.meta {
                    self.update_meta(p.id.clone(), m)?;
                }
                rep.matched += 1;
                if let Some(a) = first.filter(|_| !self.has_pdf_file(&p.id)) {
                    if let Some(d) = read(a, &mut *rep) {
                        if self.attach_pdf_if_missing(p.id.clone(), d)? {
                            rep.files_attached += 1;
                            copied = Some(a.key.clone());
                        }
                    }
                }
                p.id
            }
            // a paper kept away from AI or added without online lookups: not added again as a plain copy
            None if self.would_copy_protected(&it.meta) => {
                rep.skipped_protected += 1;
                return Ok(());
            }
            None => {
                let pdf = first.and_then(|a| read(a, &mut *rep));
                if pdf.is_some() {
                    rep.files_attached += 1;
                    copied = first.map(|a| a.key.clone());
                }
                rep.added += 1;
                self.add_paper(it.meta.clone(), pdf, None, None)?.id
            }
        };
        for a in pdfs.iter().filter(|a| present(a)).skip(1) {
            rep.other_pdfs.push(a.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
        }
        map.items.insert(item_key, paper_id.clone());
        if !rep.paper_ids.contains(&paper_id) {
            rep.paper_ids.push(paper_id.clone());
        }

        // tags and folders
        let paper = self.paper(paper_id.clone()).ok_or_else(|| CoreError::NotFound(paper_id.clone()))?;
        for t in it.tags.iter().filter(|t| !paper.tags.contains(t)) {
            self.set_tag(paper_id.clone(), t.clone(), true)?;
        }
        let mut wanted: Vec<&String> = it.collections.iter().filter_map(|k| folders.get(k)).collect();
        if wanted.is_empty() {
            // a group's item in none of its collections: in the group's folder
            wanted.extend(folders.get(&format!("group/{}", it.library_id)));
        }
        for f in wanted {
            if !paper.collections.contains(f) {
                self.set_membership(f.clone(), paper_id.clone(), true)?;
            }
        }

        // notes and highlights, each once
        let have = self.annotations(paper_id.clone());
        let add = |key: &str, mut a: Annotation, rep_count: &mut u32, known: &mut HashSet<String>, map: &mut ZoteroMap| -> Result<()> {
            let k = format!("{}/{}", it.library_id, key);
            a.id = annotation_id(it.library_id, key);
            if map.annotations.contains(&k) || known.contains(&a.id) {
                return Ok(());
            }
            // the same note or highlight there already (a BibTeX import's note)
            let same = have.iter().any(|h| one_line(&h.quote) == one_line(&a.quote) && one_line(&h.note) == one_line(&a.note));
            if !same {
                a.modified = now_ms();
                self.op(OpKind::AnnotationUpsert { annotation: a.clone() })?;
                *rep_count += 1;
            }
            known.insert(a.id);
            map.annotations.insert(k);
            Ok(())
        };
        let blank = |kind: AnnotationKind, created: i64| Annotation {
            id: String::new(),
            paper_id: paper_id.clone(),
            kind,
            color: "yellow".into(),
            location: "paper".into(),
            position: String::new(),
            quote: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            note: String::new(),
            created,
            modified: 0,
            spans: String::new(),
        };
        for n in it.notes.iter().filter(|n| !n.text.trim().is_empty()) {
            let a = Annotation { note: n.text.clone(), ..blank(AnnotationKind::Note, n.added) };
            add(&n.key, a, &mut rep.notes, &mut *known, &mut *map)?;
        }
        // (highlights in an EPUB or a web snapshot, located in Zotero by CFI or selector: not
        // placeable from their quote in the PDF, left out)
        rep.annotations_skipped += it.attachments.iter().filter(|a| !a.is_pdf).map(|a| a.annotations.len() as u32).sum::<u32>();
        // a PDF's highlights are found again by their words in the file they were made in: only
        // those of the attachment copied in, or of one byte for byte the paper's PDF in Lunta.
        // The others wait (counted, and not kept as imported, so a later import can bring them)
        let lunta_pdf = self.inner.lock().unwrap().store.local_file(&paper_id, FileKind::Pdf);
        let mut placeable: Vec<&ZoteroAttachment> = vec![];
        let mut deferred = 0;
        for a in it.attachments.iter().filter(|a| a.is_pdf) {
            let waiting: Vec<&ZoteroAnnotation> = a
                .annotations
                .iter()
                .filter(|z| importable(z) && !map.annotations.contains(&format!("{}/{}", it.library_id, z.key)) && !known.contains(&annotation_id(it.library_id, &z.key)))
                .collect();
            if waiting.is_empty() || copied.as_deref() == Some(a.key.as_str()) || lunta_pdf.as_deref().is_some_and(|l| same_pdf(a, l)) {
                placeable.push(a);
            } else {
                // its highlights wait; its notes on a page come now, as notes on Zotero's copy
                deferred += waiting.iter().filter(|z| is_mark(z)).count() as u32;
                rep.annotations_skipped += a.annotations.iter().filter(|z| !importable(z)).count() as u32;
                for z in waiting.iter().filter(|z| !is_mark(z)) {
                    let body = page_note_body(z);
                    let note = if z.page_label.is_empty() { format!("In Zotero's copy of the PDF: {body}") } else { format!("Page {} of Zotero's copy of the PDF: {body}", z.page_label) };
                    let n = Annotation { note, color: nearest_color(&z.color).into(), ..blank(AnnotationKind::Note, z.added) };
                    add(&z.key, n, &mut rep.page_notes, &mut *known, &mut *map)?;
                }
            }
        }
        if deferred > 0 {
            rep.annotations_deferred += deferred;
            rep.deferred_papers.push(if it.meta.title.is_empty() { it.key.clone() } else { it.meta.title.clone() });
        }
        for z in placeable.iter().flat_map(|a| a.annotations.iter()) {
            let comment = if z.comment.contains('<') { note_text(&z.comment) } else { z.comment.trim().to_string() };
            let quote = one_line(&z.text);
            let page_note = |body: &str| {
                let note = if z.page_label.is_empty() { body.to_string() } else { format!("Page {}: {body}", z.page_label) };
                Annotation { note, color: nearest_color(&z.color).into(), ..blank(AnnotationKind::Note, z.added) }
            };
            match z.kind {
                ZoteroAnnotationKind::Highlight | ZoteroAnnotationKind::Underline if !quote.is_empty() => {
                    let a = Annotation {
                        kind: if comment.is_empty() { AnnotationKind::Highlight } else { AnnotationKind::Note },
                        color: nearest_color(&z.color).into(),
                        location: "pdf".into(),
                        position: approx_position(z),
                        quote,
                        note: comment,
                        ..blank(AnnotationKind::Highlight, z.added)
                    };
                    add(&z.key, a, &mut rep.highlights, &mut *known, &mut *map)?;
                }
                ZoteroAnnotationKind::Highlight | ZoteroAnnotationKind::Underline | ZoteroAnnotationKind::Note | ZoteroAnnotationKind::Text => {
                    let body = page_note_body(z);
                    if !body.is_empty() {
                        add(&z.key, page_note(&body), &mut rep.page_notes, &mut *known, &mut *map)?;
                    }
                }
                ZoteroAnnotationKind::Image | ZoteroAnnotationKind::Ink | ZoteroAnnotationKind::Other => rep.annotations_skipped += 1,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_real_pdfs_inside_their_folder_are_imported() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        // a stored file can't climb out of storage/<key>/
        assert!(super::attachment_path(dir, None, "ABCD1234", 1, "storage:../../secret.pdf").is_none());
        assert!(super::attachment_path(dir, None, "../x", 1, "storage:a.pdf").is_none());
        assert_eq!(super::attachment_path(dir, None, "ABCD1234", 1, "storage:a.pdf"), Some((dir.join("storage/ABCD1234/a.pdf"), Some(dir.join("storage")))));
        // a PDF is read; another file, or a link, isn't
        let pdf = dir.join("a.pdf");
        std::fs::write(&pdf, b"%PDF-1.7\n...").unwrap();
        assert!(super::read_pdf_file(&pdf, None).is_ok());
        let other = dir.join("notes.pdf");
        std::fs::write(&other, b"secret").unwrap();
        assert!(super::read_pdf_file(&other, None).is_err());
        #[cfg(unix)]
        {
            let link = dir.join("link.pdf");
            std::os::unix::fs::symlink(&pdf, &link).unwrap();
            assert!(super::read_pdf_file(&link, None).is_err());
        }
    }

    #[test]
    fn attachments_stay_inside_zoteros_folders() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("Zotero");
        let base = d.path().join("Papers");
        let outside = d.path().join("outside");
        for f in [&dir, &base, &outside] {
            std::fs::create_dir_all(f).unwrap();
        }
        let pdf = b"%PDF-1.7\n...".to_vec();
        std::fs::write(outside.join("secret.pdf"), &pdf).unwrap();
        // a relative linked file can't climb out of the base folder; one that isn't absolute is no path
        assert!(super::attachment_path(&dir, Some(&base), "ABCD1234", 2, "attachments:../outside/secret.pdf").is_none());
        assert!(super::attachment_path(&dir, Some(&base), "ABCD1234", 2, "attachments:a\\..\\..\\outside\\secret.pdf").is_none());
        assert!(super::attachment_path(&dir, None, "ABCD1234", 2, "outside/secret.pdf").is_none());
        let abs = outside.join("..").join("outside").join("secret.pdf");
        assert!(super::attachment_path(&dir, None, "ABCD1234", 2, &abs.to_string_lossy()).is_none());
        // an ordinary linked PDF, picked in Zotero wherever it is, still comes in
        let linked = outside.join("secret.pdf");
        let (p, within) = super::attachment_path(&dir, None, "ABCD1234", 2, &linked.to_string_lossy()).unwrap();
        assert_eq!(super::read_pdf_file(&p, within.as_deref()).unwrap(), pdf);
        std::fs::create_dir_all(base.join("Sub")).unwrap();
        std::fs::write(base.join("Sub/b.pdf"), &pdf).unwrap();
        let (p, within) = super::attachment_path(&dir, Some(&base), "ABCD1234", 2, "attachments:Sub/b.pdf").unwrap();
        assert_eq!(super::read_pdf_file(&p, within.as_deref()).unwrap(), pdf);
        std::fs::create_dir_all(dir.join("storage/GOODGOOD")).unwrap();
        std::fs::write(dir.join("storage/GOODGOOD/c.pdf"), &pdf).unwrap();
        let (p, within) = super::attachment_path(&dir, None, "GOODGOOD", 0, "storage:c.pdf").unwrap();
        assert_eq!(super::read_pdf_file(&p, within.as_deref()).unwrap(), pdf);
        #[cfg(unix)]
        {
            // a stored file's folder, or a folder under the base folder, that links elsewhere isn't followed
            std::os::unix::fs::symlink(&outside, dir.join("storage/LINKLINK")).unwrap();
            let (p, within) = super::attachment_path(&dir, None, "LINKLINK", 0, "storage:secret.pdf").unwrap();
            assert!(super::read_pdf_file(&p, within.as_deref()).is_err());
            std::os::unix::fs::symlink(&outside, base.join("Linked")).unwrap();
            let (p, within) = super::attachment_path(&dir, Some(&base), "ABCD1234", 2, "attachments:Linked/secret.pdf").unwrap();
            assert!(super::read_pdf_file(&p, within.as_deref()).is_err());
        }
    }

    use super::*;

    /// The tables of Zotero's userdata.sql the import reads, as Zotero makes them (trimmed).
    const SCHEMA: &str = r#"
        CREATE TABLE itemTypes (itemTypeID INTEGER PRIMARY KEY, typeName TEXT, templateItemTypeID INT, display INT DEFAULT 1);
        CREATE TABLE fields (fieldID INTEGER PRIMARY KEY, fieldName TEXT, fieldFormatID INT);
        CREATE TABLE creatorTypes (creatorTypeID INTEGER PRIMARY KEY, creatorType TEXT);
        CREATE TABLE libraries (libraryID INTEGER PRIMARY KEY, type TEXT NOT NULL, editable INT NOT NULL, filesEditable INT NOT NULL, version INT NOT NULL DEFAULT 0, clientVersion INT NOT NULL DEFAULT 0, storageVersion INT NOT NULL DEFAULT 0, lastSync INT NOT NULL DEFAULT 0, archived INT NOT NULL DEFAULT 0, isAdmin INT NOT NULL DEFAULT 0);
        CREATE TABLE groups (groupID INTEGER PRIMARY KEY, libraryID INT NOT NULL UNIQUE, name TEXT NOT NULL, description TEXT NOT NULL, version INT NOT NULL, owner INT);
        CREATE TABLE items (itemID INTEGER PRIMARY KEY, itemTypeID INT NOT NULL, dateAdded TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, dateModified TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, clientDateModified TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, libraryID INT NOT NULL, key TEXT NOT NULL, version INT NOT NULL DEFAULT 0, clientVersion INT NOT NULL DEFAULT 0, synced INT NOT NULL DEFAULT 0, UNIQUE (libraryID, key));
        CREATE TABLE itemDataValues (valueID INTEGER PRIMARY KEY, value UNIQUE, valueNormalized TEXT);
        CREATE TABLE itemData (itemID INT, fieldID INT, valueID, PRIMARY KEY (itemID, fieldID));
        CREATE TABLE itemNotes (itemID INTEGER PRIMARY KEY, parentItemID INT, note TEXT, title TEXT);
        CREATE TABLE itemAttachments (itemID INTEGER PRIMARY KEY, parentItemID INT, linkMode INT, contentType TEXT, charsetID INT, path TEXT, syncState INT DEFAULT 0, storageModTime INT, storageHash TEXT, lastProcessedModificationTime INT, lastRead INT);
        CREATE TABLE tags (tagID INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, nameNormalized TEXT);
        CREATE TABLE itemTags (itemID INT NOT NULL, tagID INT NOT NULL, type INT NOT NULL, PRIMARY KEY (itemID, tagID));
        CREATE TABLE creators (creatorID INTEGER PRIMARY KEY, firstName TEXT, lastName TEXT, fieldMode INT, firstNameNormalized TEXT, lastNameNormalized TEXT, UNIQUE (lastName, firstName, fieldMode));
        CREATE TABLE itemCreators (itemID INT NOT NULL, creatorID INT NOT NULL, creatorTypeID INT NOT NULL DEFAULT 1, orderIndex INT NOT NULL DEFAULT 0, PRIMARY KEY (itemID, creatorID, creatorTypeID, orderIndex), UNIQUE (itemID, orderIndex));
        CREATE TABLE collections (collectionID INTEGER PRIMARY KEY, collectionName TEXT NOT NULL, parentCollectionID INT DEFAULT NULL, clientDateModified TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, libraryID INT NOT NULL, key TEXT NOT NULL, version INT NOT NULL DEFAULT 0, clientVersion INT NOT NULL DEFAULT 0, synced INT NOT NULL DEFAULT 0, UNIQUE (libraryID, key));
        CREATE TABLE collectionItems (collectionID INT NOT NULL, itemID INT NOT NULL, orderIndex INT NOT NULL DEFAULT 0, PRIMARY KEY (collectionID, itemID));
        CREATE TABLE deletedItems (itemID INTEGER PRIMARY KEY, dateDeleted DEFAULT CURRENT_TIMESTAMP NOT NULL);
    "#;

    const ANNOTATIONS: &str = r#"
        CREATE TABLE itemAnnotations (itemID INTEGER PRIMARY KEY, parentItemID INT NOT NULL, type INTEGER NOT NULL, authorName TEXT, text TEXT, textNormalized TEXT, comment TEXT, commentNormalized TEXT, color TEXT, pageLabel TEXT, sortIndex TEXT NOT NULL, position TEXT NOT NULL, isExternal INT NOT NULL);
    "#;

    const DOI: &str = "10.1000/zotero.1";

    /// A Zotero data folder: zotero.sqlite and a stored PDF, Zotero 6+ (with annotations) or 5.
    fn fixture(dir: &Path, with_annotations: bool) {
        fs::create_dir_all(dir.join("storage").join("PDFAAAAA")).unwrap();
        fs::write(dir.join("storage").join("PDFAAAAA").join("Kukanja 2024.pdf"), b"%PDF-1.4\n% fixture\n").unwrap();
        let db = Connection::open(dir.join("zotero.sqlite")).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        if with_annotations {
            db.execute_batch(ANNOTATIONS).unwrap();
        }
        db.execute_batch(
            r#"
            INSERT INTO libraries (libraryID, type, editable, filesEditable) VALUES (1, 'user', 1, 1), (2, 'group', 1, 1), (3, 'feed', 1, 1);
            INSERT INTO groups VALUES (77, 2, 'Lab group', '', 0, NULL);
            INSERT INTO itemTypes (itemTypeID, typeName) VALUES (1, 'annotation'), (2, 'attachment'), (3, 'note'), (4, 'journalArticle'), (5, 'preprint'), (6, 'book');
            INSERT INTO fields (fieldID, fieldName) VALUES (1, 'title'), (2, 'DOI'), (3, 'date'), (4, 'publicationTitle'), (5, 'url'), (6, 'abstractNote'), (7, 'extra'), (8, 'volume'), (9, 'pages'), (10, 'repository');
            INSERT INTO creatorTypes VALUES (1, 'author'), (2, 'editor');

            -- 1: a journal article with a DOI, in a nested collection, tags, a note, a PDF and highlights
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (1, 4, '2024-05-01 10:00:00', 1, 'ITEMAAAA');
            -- 2: in the trash
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (2, 4, '2024-05-01 10:00:00', 1, 'ITEMBBBB');
            -- 3: a paper Lunta has (same DOI as the one added first)
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (3, 4, '2024-05-02 10:00:00', 1, 'ITEMCCCC');
            -- 4: a standalone note
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (4, 3, '2024-05-02 10:00:00', 1, 'NOTEDDDD');
            -- 5: a preprint without a DOI, ids in Extra
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (5, 5, '2024-05-03 10:00:00', 1, 'ITEMEEEE');
            -- 6: a group's item; 7: a feed's
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (6, 4, '2024-05-03 10:00:00', 2, 'ITEMFFFF');
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (7, 4, '2024-05-03 10:00:00', 3, 'ITEMGGGG');
            -- children of 1: a note, a stored PDF; of the PDF: four annotations
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (10, 3, '2024-05-04 10:00:00', 1, 'NOTEAAAA');
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (11, 2, '2024-05-04 10:00:00', 1, 'PDFAAAAA');
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (12, 1, '2024-05-05 10:00:00', 1, 'ANNAAAA1');
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (13, 1, '2024-05-05 10:01:00', 1, 'ANNAAAA2');
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (14, 1, '2024-05-05 10:02:00', 1, 'ANNAAAA3');
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (15, 1, '2024-05-05 10:03:00', 1, 'ANNAAAA4');
            -- a linked PDF of 1 that isn't on this computer
            INSERT INTO items (itemID, itemTypeID, dateAdded, libraryID, key) VALUES (16, 2, '2024-05-04 10:00:00', 1, 'PDFAAAA2');

            INSERT INTO itemDataValues (valueID, value) VALUES
              (1, 'A fixture article about white matter lesions'), (2, '10.1000/zotero.1'), (3, '2024-04-11 2024-04-11'), (4, 'Cell'),
              (5, 'A trashed paper about something else entirely'), (6, 'Cellular architecture of evolving neuroinflammatory lesions'),
              (7, '10.1016/j.cell.2024.02.030'), (8, 'A preprint about oligodendrocyte precursor cells'), (9, 'arXiv: 2101.00001' || char(10) || 'PMID: 123456'),
              (10, '2021-01-00 January 2021'), (11, 'arXiv'), (12, 'A group paper from the lab library'), (13, 'A feed item never imported');
            INSERT INTO itemData VALUES (1, 1, 1), (1, 2, 2), (1, 3, 3), (1, 4, 4),
              (2, 1, 5), (3, 1, 6), (3, 2, 7), (5, 1, 8), (5, 7, 9), (5, 3, 10), (5, 10, 11), (6, 1, 12), (7, 1, 13);
            INSERT INTO creators VALUES (1, 'Petra', 'Kukanja', 0, NULL, NULL), (2, NULL, 'Castelo-Branco Lab', 1, NULL, NULL), (3, 'Ed', 'Itor', 0, NULL, NULL);
            INSERT INTO itemCreators VALUES (1, 1, 1, 0), (1, 2, 1, 1), (1, 3, 2, 2), (5, 1, 1, 0);
            INSERT INTO tags VALUES (1, 'MS', NULL), (2, 'Publisher keyword', NULL), (3, 'dup', NULL);
            INSERT INTO itemTags VALUES (1, 1, 0), (1, 2, 1), (3, 3, 0);
            INSERT INTO collections (collectionID, collectionName, parentCollectionID, libraryID, key) VALUES (1, 'Neuro', NULL, 1, 'COLLAAAA'), (2, 'Lesions', 1, 1, 'COLLBBBB');
            INSERT INTO collectionItems VALUES (2, 1, 0), (1, 5, 0);
            INSERT INTO deletedItems (itemID) VALUES (2);
            INSERT INTO itemNotes VALUES (10, 1, '<div data-schema-version="8"><h1>Reading notes</h1><p>Lesions &amp; <b>myelin</b>.</p><ul><li>one</li><li>two</li></ul></div>', 'Reading notes');
            INSERT INTO itemNotes VALUES (4, NULL, '<p>A standalone note</p>', 'A standalone note');
            INSERT INTO itemAttachments (itemID, parentItemID, linkMode, contentType, path) VALUES (11, 1, 0, 'application/pdf', 'storage:Kukanja 2024.pdf');
            INSERT INTO itemAttachments (itemID, parentItemID, linkMode, contentType, path) VALUES (16, 1, 2, 'application/pdf', '/nowhere/at/all/paper.pdf');
            "#,
        )
        .unwrap();
        if with_annotations {
            db.execute_batch(
                r#"
                INSERT INTO itemAnnotations VALUES (12, 11, 1, NULL, 'white matter
                  lesions expand', NULL, '', NULL, '#ffd400', '2', '00001|000120|00300', '{"pageIndex":1,"rects":[[0,0,10,10]]}', 0);
                INSERT INTO itemAnnotations VALUES (13, 11, 5, NULL, 'microglia surround the rim', NULL, 'Key finding', NULL, '#2ea8e5', '3', '00002|000040|00100', '{"pageIndex":2,"rects":[[0,0,10,10]]}', 0);
                INSERT INTO itemAnnotations VALUES (14, 11, 2, NULL, NULL, NULL, 'Check the methods', NULL, '#ff6666', '4', '00003|000000|00000', '{"pageIndex":3}', 0);
                INSERT INTO itemAnnotations VALUES (15, 11, 4, NULL, NULL, NULL, NULL, NULL, '#000000', '5', '00004|000000|00000', '{"pageIndex":4,"paths":[]}', 0);
                "#,
            )
            .unwrap();
        }
    }

    /// Options that leave this computer's own Zotero settings unread.
    fn opts() -> ZoteroImportOptions {
        ZoteroImportOptions { base_attachment_dir: Some(String::new()), ..Default::default() }
    }

    fn library(dir: &Path) -> Arc<Library> {
        let root = dir.join("lib");
        Library::open(root.to_string_lossy().into(), dir.join("cache").to_string_lossy().into(), "test-1".into()).unwrap()
    }

    fn existing_paper(lib: &Library) -> Paper {
        lib.add_paper(
            PaperMeta {
                title: "Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology".into(),
                authors: vec!["Petra Kukanja".into()],
                date: "2024-04-11".into(),
                doi: "10.1016/j.cell.2024.02.030".into(),
                ..Default::default()
            },
            None,
            None,
            None,
        )
        .unwrap()
    }

    fn by_title(lib: &Library, start: &str) -> Paper {
        lib.full_papers(PaperFilter::default(), SortKey::Added).into_iter().find(|p| p.meta.title.starts_with(start)).unwrap()
    }

    #[test]
    fn reads_the_database() {
        let t = tempfile::tempdir().unwrap();
        let zdir = t.path().join("Zotero");
        fs::create_dir_all(&zdir).unwrap();
        fixture(&zdir, true);
        let z = read_zotero_with(&zdir, &ReadOptions::default()).unwrap();
        assert_eq!(z.items.len(), 3, "the article, the duplicate and the preprint; not the trashed, group or feed items");
        assert_eq!((z.deleted, z.standalone_notes, z.group_items_skipped), (1, 1, 1));
        let a = z.items.iter().find(|i| i.key == "ITEMAAAA").unwrap();
        assert_eq!(a.meta.doi, DOI);
        assert_eq!(a.meta.date, "2024-04-11");
        assert_eq!(a.meta.journal, "Cell");
        assert_eq!(a.meta.work_type, "journal-article");
        assert_eq!(a.meta.authors, vec!["Petra Kukanja".to_string(), "Castelo-Branco Lab".to_string()], "editors aren't authors");
        assert_eq!(a.tags, vec!["MS".to_string()], "automatic tags left out");
        assert_eq!(a.collections, vec!["1/COLLBBBB".to_string()]);
        assert_eq!(a.notes.len(), 1);
        assert_eq!(a.notes[0].text, "# Reading notes\n\nLesions & myelin.\n\n- one\n- two");
        assert_eq!(a.attachments.len(), 2);
        assert!(a.attachments[0].path.as_ref().unwrap().ends_with("storage/PDFAAAAA/Kukanja 2024.pdf"));
        assert_eq!(a.attachments[0].annotations.len(), 4);
        assert_eq!(a.attachments[0].annotations[0].page_index, Some(1));
        let pre = z.items.iter().find(|i| i.key == "ITEMEEEE").unwrap();
        assert_eq!((pre.meta.arxiv.as_str(), pre.meta.pmid.as_str(), pre.meta.date.as_str()), ("2101.00001", "123456", "2021-01"));
        assert_eq!(pre.meta.journal, "arXiv");
        let child = z.collections.iter().find(|c| c.name == "Lesions").unwrap();
        assert_eq!(child.parent.as_deref(), Some("1/COLLAAAA"));
        assert!(zdir.join("zotero.sqlite").exists() && !zdir.join("zotero.sqlite-shm").exists(), "Zotero's folder is left as it was");

        let groups = read_zotero_with(&zdir, &ReadOptions { groups: true, ..Default::default() }).unwrap();
        assert_eq!(groups.items.len(), 4);
        assert_eq!(groups.groups, vec![(2, "Lab group".to_string())]);
    }

    #[test]
    fn imports_and_imports_again() {
        let t = tempfile::tempdir().unwrap();
        let zdir = t.path().join("Zotero");
        fs::create_dir_all(&zdir).unwrap();
        fixture(&zdir, true);
        let lib = library(t.path());
        let had = existing_paper(&lib);

        let r = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r.added, r.matched), (2, 1), "{r:?}");
        assert_eq!((r.skipped_deleted, r.skipped_not_papers, r.group_items_skipped), (1, 1, 1));
        assert_eq!(r.collections, 2);
        assert_eq!((r.notes, r.highlights, r.page_notes, r.annotations_skipped), (1, 2, 1, 1));
        assert_eq!((r.files_attached, r.files_missing), (1, 1));
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 3);

        // the duplicate: the paper Lunta had, with its tag
        let dup = lib.paper(had.id.clone()).unwrap();
        assert!(dup.tags.contains(&"dup".to_string()));

        let a = by_title(&lib, "A fixture article");
        assert!(lib.file_path(a.id.clone(), FileKind::Pdf).is_some(), "the stored PDF is copied in");
        assert_eq!(a.tags, vec!["MS".to_string()]);
        let folders = lib.collections();
        let neuro = folders.iter().find(|c| c.name == "Neuro").unwrap();
        let lesions = folders.iter().find(|c| c.name == "Lesions").unwrap();
        assert_eq!(lesions.parent.as_deref(), Some(neuro.id.as_str()), "collections nest");
        assert_eq!(a.collections, vec![lesions.id.clone()]);
        assert!(by_title(&lib, "A preprint").collections.contains(&neuro.id));

        let anns = lib.annotations(a.id.clone());
        assert_eq!(anns.len(), 4);
        let h1 = anns.iter().find(|x| x.quote == "white matter lesions expand").unwrap();
        assert_eq!((h1.kind, h1.color.as_str(), h1.location.as_str(), h1.position.as_str()), (AnnotationKind::Highlight, "yellow", "pdf", "3120"));
        assert_eq!(h1.created, sql_time_ms("2024-05-05 10:00:00"));
        let h2 = anns.iter().find(|x| x.quote == "microglia surround the rim").unwrap();
        assert_eq!((h2.kind, h2.color.as_str(), h2.note.as_str()), (AnnotationKind::Note, "blue", "Key finding"));
        assert!(anns.iter().any(|x| x.location == "paper" && x.note == "Page 4: Check the methods" && x.color == "pink"));
        assert!(anns.iter().any(|x| x.location == "paper" && x.note.starts_with("# Reading notes")));

        // again: nothing new, nothing twice
        let r2 = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r2.added, r2.matched), (0, 3), "{r2:?}");
        assert_eq!((r2.collections, r2.notes, r2.highlights, r2.page_notes, r2.files_attached), (0, 0, 0, 0, 0));
        assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 3);
        assert_eq!(lib.annotations(a.id.clone()).len(), 4);
        assert_eq!(lib.collections().len(), 2);

        // a highlight deleted in Lunta stays deleted; a paper deleted stays deleted
        lib.delete_annotation(a.id.clone(), h1.id.clone()).unwrap();
        let pre = by_title(&lib, "A preprint");
        lib.delete_paper(pre.id.clone()).unwrap();
        let r3 = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r3.added, r3.skipped_removed_in_lunta, r3.highlights), (0, 1, 0), "{r3:?}");
        assert_eq!(lib.annotations(a.id.clone()).len(), 3);

        // what earlier imports made still syncing: no import (it would bring the paper back) and
        // the file isn't written over
        let map = t.path().join("lib").join(MAP_FILE);
        let whole = fs::read_to_string(&map).unwrap();
        fs::write(&map, &whole[..whole.len() / 2]).unwrap();
        assert!(lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).is_err());
        assert_eq!(fs::read_to_string(&map).unwrap(), whole[..whole.len() / 2]);
        fs::remove_file(&map).unwrap();
        fs::write(t.path().join("lib").join(format!(".{MAP_FILE}.icloud")), b"").unwrap();
        assert!(lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).is_err());
        assert!(!map.exists());
        assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 2);
    }

    #[test]
    fn zotero_5_without_annotations() {
        let t = tempfile::tempdir().unwrap();
        let zdir = t.path().join("Zotero");
        fs::create_dir_all(&zdir).unwrap();
        fixture(&zdir, false);
        let lib = library(t.path());
        let r = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r.added, r.highlights, r.notes, r.files_attached), (3, 0, 1, 1), "{r:?}");
    }

    #[test]
    fn groups_go_in_their_folder() {
        let t = tempfile::tempdir().unwrap();
        let zdir = t.path().join("Zotero");
        fs::create_dir_all(&zdir).unwrap();
        fixture(&zdir, true);
        let lib = library(t.path());
        let r = lib.import_zotero(zdir.to_string_lossy().into(), ZoteroImportOptions { include_groups: true, ..opts() }, None).unwrap();
        assert_eq!((r.added, r.group_items_skipped), (4, 0));
        let group = lib.collections().into_iter().find(|c| c.name == "Lab group").unwrap();
        assert!(by_title(&lib, "A group paper").collections.contains(&group.id));
    }

    /// The fixture's article, in Lunta before the import with a PDF of its own.
    fn article_with_pdf(lib: &Library, pdf: &[u8]) -> Paper {
        let m = PaperMeta { title: "A fixture article about white matter lesions".into(), doi: DOI.into(), ..Default::default() };
        lib.add_paper(m, Some(pdf.to_vec()), None, None).unwrap()
    }

    #[test]
    fn highlights_made_in_another_pdf_wait_until_the_paper_has_it() {
        let t = tempfile::tempdir().unwrap();
        let zdir = t.path().join("Zotero");
        fs::create_dir_all(&zdir).unwrap();
        fixture(&zdir, true);
        let lib = library(t.path());
        let a = article_with_pdf(&lib, b"%PDF-1.4\n% the publisher's version, not Zotero's\n");

        let r = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        // the paper keeps its PDF; Zotero's marks would be looked for in the wrong file
        assert_eq!(std::fs::read(lib.file_path(a.id.clone(), FileKind::Pdf).unwrap()).unwrap(), b"%PDF-1.4\n% the publisher's version, not Zotero's\n");
        assert_eq!((r.highlights, r.page_notes, r.annotations_deferred, r.annotations_skipped), (0, 1, 2, 1), "{r:?}");
        assert_eq!(r.deferred_papers, vec!["A fixture article about white matter lesions".to_string()]);
        assert_eq!(r.notes, 1, "a child note isn't in a PDF: it comes");
        let anns = lib.annotations(a.id.clone());
        assert!(anns.iter().all(|x| x.location == "paper"), "{anns:?}");
        assert!(anns.iter().any(|x| x.note.starts_with("# Reading notes")), "{anns:?}");
        assert!(anns.iter().any(|x| x.note.contains("of Zotero's copy of the PDF: ") || x.note.starts_with("In Zotero's copy of the PDF: ")), "the note on a page comes now: {anns:?}");
        let map = load_map(&t.path().join("lib").join(MAP_FILE)).unwrap();
        assert!(!map.annotations.iter().any(|k| k == "1/ANNAAAA1" || k == "1/ANNAAAA2"), "deferred marks aren't kept as imported: {:?}", map.annotations);
        assert!(map.annotations.contains("1/ANNAAAA3"), "the note on a page came, so it is kept as imported: {:?}", map.annotations);

        // again: still waiting, counted again, nothing twice
        let r2 = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r2.highlights, r2.notes, r2.page_notes, r2.annotations_deferred), (0, 0, 0, 2), "{r2:?}");

        // the paper given Zotero's PDF (Replace PDF): the next import brings them
        let zpdf = fs::read(zdir.join("storage/PDFAAAAA/Kukanja 2024.pdf")).unwrap();
        lib.attach_file(a.id.clone(), FileKind::Pdf, zpdf).unwrap();
        let r3 = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r3.highlights, r3.page_notes, r3.annotations_deferred), (2, 0, 0), "{r3:?}");
        assert!(r3.deferred_papers.is_empty());
        assert_eq!(lib.annotations(a.id.clone()).len(), 4);
        let r4 = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r4.highlights, r4.page_notes, r4.annotations_deferred), (0, 0, 0), "{r4:?}");
    }

    #[test]
    fn highlights_come_when_the_paper_has_the_same_pdf() {
        let t = tempfile::tempdir().unwrap();
        let zdir = t.path().join("Zotero");
        fs::create_dir_all(&zdir).unwrap();
        fixture(&zdir, true);
        let lib = library(t.path());
        // the same file Zotero has (added to Lunta before, from the same download)
        let a = article_with_pdf(&lib, &fs::read(zdir.join("storage/PDFAAAAA/Kukanja 2024.pdf")).unwrap());
        let r = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r.highlights, r.page_notes, r.annotations_deferred, r.files_attached), (2, 1, 0, 0), "{r:?}");
        assert_eq!(lib.annotations(a.id).len(), 4);
    }

    #[test]
    fn highlights_of_a_pdf_not_on_this_computer_wait() {
        let t = tempfile::tempdir().unwrap();
        let zdir = t.path().join("Zotero");
        fs::create_dir_all(&zdir).unwrap();
        fixture(&zdir, true);
        // Zotero's file not synced here: nothing to copy or compare
        fs::remove_file(zdir.join("storage/PDFAAAAA/Kukanja 2024.pdf")).unwrap();
        let lib = library(t.path());
        let r = lib.import_zotero(zdir.to_string_lossy().into(), opts(), None).unwrap();
        assert_eq!((r.files_attached, r.highlights, r.page_notes, r.annotations_deferred), (0, 0, 1, 2), "{r:?}");
        let a = by_title(&lib, "A fixture article");
        assert!(!a.has_pdf);
    }

    #[test]
    fn a_missing_database_is_an_error() {
        let t = tempfile::tempdir().unwrap();
        assert!(matches!(read_zotero_with(t.path(), &ReadOptions::default()), Err(CoreError::NotFound(_))));
    }

    #[test]
    fn dates_colors_notes_positions() {
        assert_eq!(zotero_date("2024-03-00 March 2024"), "2024-03");
        assert_eq!(zotero_date("2024-00-00 2024"), "2024");
        assert_eq!(zotero_date("0000-00-00 Spring 1998"), "1998");
        assert_eq!(zotero_date("Spring 2019"), "2019");
        assert_eq!(zotero_date(""), "");
        assert_eq!(sql_time_ms("1970-01-01 00:00:01"), 1000);
        assert_eq!(sql_time_ms("2000-03-01 00:00:00"), 951_868_800_000);
        assert_eq!(nearest_color("#ffd400"), "yellow");
        assert_eq!(nearest_color("#ff6666"), "pink");
        assert_eq!(nearest_color("#5fb236"), "green");
        assert_eq!(nearest_color("#2ea8e5"), "blue");
        assert_eq!(nearest_color("#a28ae5"), "blue");
        assert_eq!(nearest_color("#e56eee"), "pink");
        assert_eq!(nearest_color("#f19837"), "yellow");
        assert_eq!(nearest_color("nonsense"), "yellow");
        assert_eq!(note_text("<p>One&nbsp;two</p><p>three<br>four</p>"), "One two\n\nthree\nfour");
        assert_eq!(note_text("plain <style>p{}</style>text"), "plain text");
        let a = ZoteroAnnotation {
            key: "K".into(), kind: ZoteroAnnotationKind::Highlight, text: String::new(), comment: String::new(), color: String::new(),
            page_label: String::new(), page_index: None, sort_index: "00002|000015|00100".into(), added: 0,
        };
        assert_eq!(approx_position(&a), "6015");
        assert_eq!(approx_position(&ZoteroAnnotation { sort_index: String::new(), ..a }), "");
    }

    #[test]
    fn finds_the_folder_from_prefs() {
        let prefs = "user_pref(\"extensions.zotero.dataDir\", \"C:\\\\Users\\\\x\\\\Zotero\");\nuser_pref(\"extensions.zotero.useDataDir\", true);\n";
        assert_eq!(pref_value(prefs, "extensions.zotero.dataDir").as_deref(), Some("C:\\Users\\x\\Zotero"));
        assert_eq!(pref_value(prefs, "extensions.zotero.useDataDir").as_deref(), Some("true"));
        assert_eq!(pref_value(prefs, "extensions.zotero.baseAttachmentPath"), None);

        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let data = home.join("Elsewhere").join("ZoteroData");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("zotero.sqlite"), b"").unwrap();
        let profile = home.join(".zotero").join("zotero").join("abcd.default");
        fs::create_dir_all(&profile).unwrap();
        fs::write(
            profile.join("prefs.js"),
            format!(
                "user_pref(\"extensions.zotero.dataDir\", \"{}\");\nuser_pref(\"extensions.zotero.baseAttachmentPath\", \"{}\");\n",
                data.display().to_string().replace('\\', "\\\\"),
                home.join("Papers").display().to_string().replace('\\', "\\\\")
            ),
        )
        .unwrap();
        let loc = locate(home, None);
        assert_eq!(loc.data_dir.as_deref(), Some(data.to_str().unwrap()));
        assert_eq!(loc.base_attachment_dir.as_deref(), Some(home.join("Papers").to_str().unwrap()));

        // without settings: ~/Zotero
        let t2 = tempfile::tempdir().unwrap();
        fs::create_dir_all(t2.path().join("Zotero")).unwrap();
        fs::write(t2.path().join("Zotero").join("zotero.sqlite"), b"").unwrap();
        assert_eq!(locate(t2.path(), Some(t2.path().join("none"))).data_dir, Some(t2.path().join("Zotero").to_string_lossy().into_owned()));
        assert_eq!(locate(&t2.path().join("nobody"), Some(t2.path().join("none"))), ZoteroLocation::default());

        // a linked file under the base folder
        let (p, within) = attachment_path(Path::new("/z"), Some(Path::new("/base")), "KEY", 2, "attachments:Sub/paper.pdf").unwrap();
        assert_eq!((p, within), (Path::new("/base").join("Sub").join("paper.pdf"), Some(Path::new("/base").to_path_buf())));
        assert_eq!(attachment_path(Path::new("/z"), None, "KEY", 2, "attachments:Sub/paper.pdf"), None);
        assert_eq!(attachment_path(Path::new("/z"), None, "KEY", 0, "storage:a.pdf").unwrap().0, Path::new("/z").join("storage").join("KEY").join("a.pdf"));
        assert_eq!(attachment_path(Path::new("/z"), None, "KEY", 3, "https://example.org"), None);
    }
}
