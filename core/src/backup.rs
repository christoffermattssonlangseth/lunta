//! Daily snapshots of the library's sync state, and Restore from one.
//!
//! iCloud and Google Drive faithfully sync a deletion, or a damaged change log, to every device.
//! A snapshot is a copy of what the library's state is made of, kept on this device only (never
//! in the synced folder):
//!
//! - every device's change log (`ops/*.jsonl`), which is where papers, details, tags, folders,
//!   highlights and notes are;
//! - the reading positions (`positions/*.json`) and the root `*.json` files (smart folders,
//!   watched authors, New for You);
//! - the Pencil drawings (`papers/<id>/ink-page-<n>.drawing`), the only paper files that change
//!   in place.
//!
//! PDFs, reading views, full texts and narrations are not copied: they are written once and only
//! removed with their paper (Delete Now). So a snapshot is small, and is skipped when none of
//! those files changed since the last one. `Library::daily_snapshot` makes one when the newest is
//! about a day old (`DAILY_MS`); snapshots older than `KEEP_DAYS` days go, the newest always stays.
//! A snapshot is a folder in the library's layout (`snapshot-<ms>/`, with `.lunta-snapshot.json`
//! saying when it was made and how many papers it had), so it can be opened as a library too.
//!
//! **Restore** (`Library::restore_from`) merges a snapshot, or any library folder (an Export
//! Library's `Library` folder), into the library: it brings back what is gone and never changes
//! what is there. The logs are append-only and a `DeletePaper` wins over everything for its id
//! (a deleted paper's id stays deleted on every device), so merging the old logs back would not
//! bring a deleted paper back; and writing into another device's log would break the sync rule
//! that each device writes only its own. So Restore compares the snapshot's state with the
//! library's and writes, in this device's own log, new changes for what is missing:
//!
//! - a paper deleted for good comes back as a restored copy under a new id (with its details,
//!   date added, read/starred/Must Read, tags, folders, highlights and notes, BibTeX fields,
//!   contribution, its citation key if it is free, Keep Away from AI and no online lookups as it
//!   had them, and whatever files the source has for it: Pencil drawings from a snapshot,
//!   everything from an export); if the library has the same paper again (same DOI, or same title, first author and year),
//!   only its highlights and notes that paper lacks are added to it;
//! - a paper in Recently Deleted is put back; a paper the logs no longer have at all (a damaged
//!   or lost log) is added again under its own id, so its folder's files are its own again;
//! - for papers in both: highlights and notes the library no longer has are added again, and
//!   files missing from the paper's folder are copied in. Details, flags, tags and folders the
//!   paper has now are left as they are (newer work wins);
//! - folders and tags that no paper has any more come back, with the papers they had;
//! - a root `*.json` file that is missing or can't be read is copied back (the damaged one kept
//!   beside it).
//!
//! `restore_preview` says all that before anything is written; `undo_restore` takes it back
//! (restored papers go to Recently Deleted, the highlights, folders, tags and files added go).

use crate::model::*;
use crate::store::{self, OpKind, State, Store};
use crate::{Inner, Library};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

/// Snapshots are kept this many days (the newest is kept whatever its age).
pub const KEEP_DAYS: i64 = 14;
const DAY_MS: i64 = 86_400_000;
/// `daily_snapshot` makes one when the newest is at least this old: a little under a day, so a
/// library opened at about the same time every morning gets one every day.
pub const DAILY_MS: i64 = 20 * 3_600_000;
/// The manifest in a snapshot's folder.
const MANIFEST: &str = ".lunta-snapshot.json";

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LibrarySnapshot {
    /// The folder's name in the snapshots folder ("snapshot-<ms>").
    pub id: String,
    /// Its full path (what `restore_preview` and `restore_from` take).
    pub path: String,
    /// When it was made, Unix ms.
    pub created: i64,
    /// Papers in the library then (Recently Deleted left out).
    pub papers: u32,
    /// Highlights and notes then.
    pub highlights: u32,
    /// Bytes on disk.
    pub bytes: u64,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotReason {
    Made,
    /// The newest snapshot is less than `DAILY_MS` old (`daily_snapshot` only).
    Recent,
    /// Nothing changed since the newest snapshot.
    Unchanged,
    /// The library has no change logs yet (new, or still arriving on a new device).
    Empty,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct SnapshotResult {
    pub reason: SnapshotReason,
    pub made: Option<LibrarySnapshot>,
    /// Old snapshots removed.
    pub pruned: u32,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Manifest {
    version: u32,
    created: i64,
    papers: u32,
    highlights: u32,
    files: u32,
    bytes: u64,
    /// What the copied files were (names, sizes, times), to skip a snapshot when nothing changed.
    fingerprint: String,
    /// The library folder it was made from.
    library: String,
}

/// The files a snapshot copies, library-relative with '/': change logs, positions, root
/// `*.json`, Pencil drawings. Hidden files (iCloud placeholders, temporary and cut-short copies,
/// the sync's bookkeeping) and sync clients' conflict copies ("x 2.json") are left out.
pub(crate) fn state_files(root: &Path) -> Vec<String> {
    let names = |dir: &Path| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_file()))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| !n.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    };
    let mut out = vec![];
    out.extend(names(&root.join("ops")).into_iter().filter(|n| n.ends_with(".jsonl")).map(|n| format!("ops/{n}")));
    out.extend(names(&root.join("positions")).into_iter().filter(|n| n.ends_with(".json") && !n.contains(' ')).map(|n| format!("positions/{n}")));
    out.extend(names(root).into_iter().filter(|n| n.ends_with(".json") && !n.contains(' ')));
    let mut ids: Vec<String> = std::fs::read_dir(root.join("papers"))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|id| store::is_paper_id(id)).collect())
        .unwrap_or_default();
    ids.sort();
    for id in ids {
        let dir = root.join("papers").join(&id);
        if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        out.extend(names(&dir).into_iter().filter(|n| is_drawing(n)).map(|n| format!("papers/{id}/{n}")));
    }
    out
}

fn is_drawing(name: &str) -> bool {
    name.strip_prefix("ink-page-").and_then(|s| s.strip_suffix(".drawing")).is_some_and(|k| k.parse::<u32>().is_ok())
}

/// FNV-1a, so the fingerprint is the same from one version of the app to the next.
fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= *b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

/// The files' names, sizes and modification times, hashed.
fn fingerprint(root: &Path, files: &[String]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for rel in files {
        let m = std::fs::metadata(root.join(rel)).ok();
        let len = m.as_ref().map(|m| m.len()).unwrap_or(0);
        let t = m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
        fnv(&mut h, rel.as_bytes());
        fnv(&mut h, &len.to_le_bytes());
        fnv(&mut h, &t.to_le_bytes());
    }
    format!("{h:016x}-{}", files.len())
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()
}

/// The snapshots in `dir`, the newest first.
#[uniffi::export]
pub fn library_snapshots(dir: String) -> Vec<LibrarySnapshot> {
    let mut v: Vec<LibrarySnapshot> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().starts_with("snapshot-"))
                .filter_map(|e| {
                    let m = read_manifest(&e.path())?;
                    Some(LibrarySnapshot {
                        id: e.file_name().to_string_lossy().into_owned(),
                        path: e.path().to_string_lossy().into_owned(),
                        created: m.created,
                        papers: m.papers,
                        highlights: m.highlights,
                        bytes: m.bytes,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id)));
    v
}

/// Removes the snapshots older than `KEEP_DAYS` days at `now` (the newest stays), and copies
/// left half made by a snapshot that was stopped (an hour old or more).
fn prune(dir: &Path, now: i64) -> u32 {
    let mut n = 0;
    let list = library_snapshots(dir.to_string_lossy().into_owned());
    for s in list.iter().skip(1) {
        if now - s.created > KEEP_DAYS * DAY_MS && std::fs::remove_dir_all(&s.path).is_ok() {
            n += 1;
        }
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.filter_map(|e| e.ok()) {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() >= 3600);
            if e.file_name().to_string_lossy().starts_with(".partial-") && old {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    n
}

/// A file copied into a new place: next to it first, then renamed, so a copy cut short never
/// takes the name.
pub(crate) fn copy_file(from: &Path, to: &Path) -> std::io::Result<u64> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = to.with_file_name(format!(".lunta-copy-{}", uuid::Uuid::new_v4().simple()));
    let n = std::fs::copy(from, &tmp).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    std::fs::rename(&tmp, to).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(n)
}

// ---- restore ----

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreReason {
    /// Deleted for good (Delete Now, Empty Recently Deleted): comes back as a restored copy.
    DeletedForGood,
    /// In Recently Deleted: put back.
    RecentlyDeleted,
    /// No longer in the change logs at all (a damaged or lost log): added again as it was.
    Missing,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct RestorePaperInfo {
    pub title: String,
    pub reason: RestoreReason,
    /// Its highlights and notes.
    pub highlights: u32,
}

/// What `restore_from` would bring back (nothing is written).
#[derive(uniffi::Record, Clone, Debug, PartialEq, Default)]
pub struct RestorePreview {
    pub papers: Vec<RestorePaperInfo>,
    /// Highlights and notes of papers in the library now that it no longer has (or, for a
    /// deleted paper that is in the library again, that the paper lacks).
    pub highlights: u32,
    /// Folders no paper is in any more, by name.
    pub folders: Vec<String>,
    /// Tags no paper has any more.
    pub tags: Vec<String>,
    /// Files copied back: missing from a paper's folder (Pencil drawings, from an export also
    /// PDFs and reading views), or root `*.json` files missing or damaged here.
    pub files: u32,
    /// Papers in the source.
    pub source_papers: u32,
}

impl RestorePreview {
    fn is_empty(&self) -> bool {
        self.papers.is_empty() && self.highlights == 0 && self.folders.is_empty() && self.tags.is_empty() && self.files == 0
    }
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct RestoredAnnotation {
    pub paper: String,
    pub id: String,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct RestoredTag {
    pub paper: String,
    pub tag: String,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct RestoredFile {
    /// Library-relative.
    pub path: String,
    /// The damaged file it replaced, kept beside it (library-relative), or "".
    pub aside: String,
}

/// What `restore_from` did, for `undo_restore`.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Default)]
pub struct RestoreReport {
    pub preview: RestorePreview,
    /// Papers added again (restored copies, and papers missing from the logs).
    pub papers: Vec<String>,
    /// Papers put back from Recently Deleted.
    pub put_back: Vec<String>,
    /// Highlights and notes added to papers that were in the library.
    pub annotations: Vec<RestoredAnnotation>,
    pub folders: Vec<String>,
    /// Tags added to papers that were in the library.
    pub tags: Vec<RestoredTag>,
    /// Files copied in for papers that were in the library, and root files.
    pub files: Vec<RestoredFile>,
    /// Files that could not be copied (library-relative).
    pub failed: Vec<String>,
}

/// A paper of the source the library doesn't have.
struct ReAdd {
    src: String,
    /// Its id here: a new one for a paper deleted for good, its own for one missing from the logs.
    id: String,
}

#[derive(Default)]
struct Plan {
    readd: Vec<ReAdd>,
    put_back: Vec<String>,
    /// (id, name, parent), parents first.
    folders: Vec<(String, String, Option<String>)>,
    /// For papers in the library: added as they are (ids final).
    annotations: Vec<Annotation>,
    tags: Vec<(String, String)>,
    /// (folder, paper in the library).
    members: Vec<(String, String)>,
    /// (source path, library-relative destination).
    files: Vec<(PathBuf, String)>,
    preview: RestorePreview,
}

/// The folder to restore from: `src` itself, or its `Library` folder (an Export Library folder).
fn source_root(src: &Path) -> Result<PathBuf> {
    let has_logs = |d: &Path| std::fs::read_dir(d.join("ops")).is_ok_and(|rd| rd.filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().ends_with(".jsonl")));
    if has_logs(src) {
        return Ok(src.to_path_buf());
    }
    if has_logs(&src.join("Library")) {
        return Ok(src.join("Library"));
    }
    Err(CoreError::Invalid("This folder isn't a Lunta library, snapshot or export: it has no change logs (an ops folder).".into()))
}

fn norm_title(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// What a paper without a matching DOI is recognised by: its title (at least 12 letters or digits)
/// with its first author's family name and its year, so two papers that only share a title
/// ("Editorial", "Correction to …", a conference and a journal version) are not taken for one.
fn title_key(m: &PaperMeta) -> Option<String> {
    let title = norm_title(&m.title);
    if title.chars().count() < 12 {
        return None;
    }
    // "Smith, Anna" or "Anna Smith"
    let family = match m.authors.first() {
        Some(a) if a.contains(',') => norm_title(a.split(',').next().unwrap_or("")),
        Some(a) => norm_title(a.split_whitespace().last().unwrap_or("")),
        None => String::new(),
    };
    let year: String = m.date.chars().take(4).filter(|c| c.is_ascii_digit()).collect();
    Some(format!("{title}|{family}|{year}"))
}

/// The plain files in a paper's folder in `root` (one level, nothing hidden).
fn paper_folder_files(root: &Path, id: &str) -> Vec<String> {
    if !store::is_paper_id(id) {
        return vec![];
    }
    let dir = root.join("papers").join(id);
    if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return vec![];
    }
    let mut v: Vec<String> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_file()))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| store::is_plain_name(n))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn make_plan(g: &Inner, src_root: &Path, src: &State) -> Plan {
    let cur = &g.state;
    let mut plan = Plan { preview: RestorePreview { source_papers: src.papers.len() as u32, ..Default::default() }, ..Default::default() };

    // folders no paper here is in any more: parents first
    let mut folders: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
    let missing: Vec<&String> = src.collections.keys().filter(|id| !cur.collections.contains_key(*id)).collect();
    let mut left: Vec<&String> = missing.clone();
    while !left.is_empty() {
        let before = left.len();
        left.retain(|id| {
            let (name, parent) = &src.collections[*id];
            let ready = match parent {
                None => true,
                Some(p) => cur.collections.contains_key(p) || folders.contains_key(p) || !missing.contains(&p),
            };
            if ready {
                let parent = parent.clone().filter(|p| cur.collections.contains_key(p) || folders.contains_key(p));
                folders.insert((*id).clone(), (name.clone(), parent.clone()));
                plan.folders.push(((*id).clone(), name.clone(), parent));
            }
            !ready
        });
        if left.len() == before {
            // a cycle among them: the rest at the top level
            for id in left.drain(..) {
                let name = src.collections[id].0.clone();
                folders.insert(id.clone(), (name.clone(), None));
                plan.folders.push((id.clone(), name, None));
            }
        }
    }
    plan.preview.folders = plan.folders.iter().map(|f| f.1.clone()).collect();

    // tags no paper here has any more
    let tags_now: HashSet<&String> = cur.papers.values().chain(cur.trashed.values().map(|t| &t.paper)).flat_map(|p| p.tags.iter()).collect();
    let gone_tags: BTreeSet<String> = src.papers.values().flat_map(|p| p.tags.iter()).filter(|t| !tags_now.contains(t)).cloned().collect();
    plan.preview.tags = gone_tags.iter().cloned().collect();

    // the library's papers by DOI and title, for a deleted paper that is in the library again
    // (a restored copy from an earlier restore, or added again): only with the same protection,
    // so no highlight of a paper kept away from AI goes to one that isn't, nor the other way
    let by_doi: BTreeMap<((bool, bool), String), &String> = cur
        .papers
        .iter()
        .map(|(id, p)| ((p.protection(), crate::metadata::normalize_doi(&p.meta.doi)), id))
        .filter(|((_, d), _)| !d.is_empty())
        .collect();
    let by_title: BTreeMap<((bool, bool), String), &String> =
        cur.papers.iter().filter_map(|(id, p)| Some(((p.protection(), title_key(&p.meta)?), id))).collect();

    let file_missing_here = |id: &str, name: &str| !g.store.paper_files(id).contains_key(name);
    let same_annotation = |a: &Annotation, b: &Annotation| a.kind == b.kind && a.quote == b.quote && a.note == b.note && a.location == b.location;

    for (sid, sp) in &src.papers {
        if sp.adding.is_some() {
            continue; // a paper still being added there
        }
        let anns: Vec<&Annotation> = src.annotations.get(sid).map(|m| m.values().collect()).unwrap_or_default();
        if cur.papers.contains_key(sid) {
            // in both: what it no longer has
            let have = cur.annotations.get(sid);
            for a in &anns {
                if !have.is_some_and(|h| h.contains_key(&a.id)) {
                    plan.annotations.push((*a).clone());
                }
            }
            for t in sp.tags.iter().filter(|t| gone_tags.contains(*t)) {
                plan.tags.push((sid.clone(), t.clone()));
            }
            for c in sp.collections.iter().filter(|c| folders.contains_key(*c)) {
                plan.members.push((c.clone(), sid.clone()));
            }
            for name in paper_folder_files(src_root, sid) {
                if file_missing_here(sid, &name) {
                    plan.files.push((src_root.join("papers").join(sid).join(&name), format!("papers/{sid}/{name}")));
                }
            }
            continue;
        }
        if cur.trashed.contains_key(sid) {
            plan.put_back.push(sid.clone());
            plan.preview.papers.push(RestorePaperInfo { title: sp.meta.title.clone(), reason: RestoreReason::RecentlyDeleted, highlights: anns.len() as u32 });
            continue;
        }
        let deleted = cur.deleted.contains(sid);
        // deleted, but the same paper is in the library again: only its highlights and notes
        let doi = crate::metadata::normalize_doi(&sp.meta.doi);
        let prot = sp.protection();
        let again = by_doi.get(&(prot, doi.clone())).filter(|_| !doi.is_empty()).or_else(|| {
            title_key(&sp.meta).and_then(|k| by_title.get(&(prot, k))).filter(|id| {
                let other = crate::metadata::normalize_doi(&cur.papers[**id].meta.doi);
                doi.is_empty() || other.is_empty() || other == doi
            })
        });
        if let Some(&here) = again {
            let have: Vec<&Annotation> = cur.annotations.get(here).map(|m| m.values().collect()).unwrap_or_default();
            for a in &anns {
                if !have.iter().any(|h| same_annotation(h, a)) {
                    plan.annotations.push(Annotation { id: uuid::Uuid::new_v4().to_string(), paper_id: here.clone(), ..(*a).clone() });
                }
            }
            for c in sp.collections.iter().filter(|c| folders.contains_key(*c)) {
                plan.members.push((c.clone(), here.clone()));
            }
            continue;
        }
        // or in Recently Deleted (a restored copy of an undone restore): put that one back
        let key = title_key(&sp.meta);
        let trashed_twin = cur.trashed.iter().find(|(_, t)| {
            let other = crate::metadata::normalize_doi(&t.paper.meta.doi);
            t.paper.protection() == prot
                && ((!doi.is_empty() && other == doi) || (key.is_some() && title_key(&t.paper.meta) == key && (doi.is_empty() || other.is_empty())))
        });
        if let Some((twin, _)) = trashed_twin {
            if !plan.put_back.contains(twin) {
                plan.put_back.push(twin.clone());
                plan.preview.papers.push(RestorePaperInfo { title: sp.meta.title.clone(), reason: RestoreReason::RecentlyDeleted, highlights: anns.len() as u32 });
            }
            continue;
        }
        let id = if deleted { uuid::Uuid::new_v4().to_string() } else { sid.clone() };
        for name in paper_folder_files(src_root, sid) {
            if deleted || file_missing_here(&id, &name) {
                plan.files.push((src_root.join("papers").join(sid).join(&name), format!("papers/{id}/{name}")));
            }
        }
        plan.preview.papers.push(RestorePaperInfo {
            title: sp.meta.title.clone(),
            reason: if deleted { RestoreReason::DeletedForGood } else { RestoreReason::Missing },
            highlights: anns.len() as u32,
        });
        plan.readd.push(ReAdd { src: sid.clone(), id });
    }
    plan.preview.highlights = plan.annotations.len() as u32;

    // root files missing or damaged here
    for name in state_files(src_root).into_iter().filter(|n| !n.contains('/')) {
        let here = g.store.root.join(&name);
        let fine = std::fs::read(&here).ok().is_some_and(|b| serde_json::from_slice::<serde_json::Value>(&b).is_ok());
        if !fine {
            plan.files.push((src_root.join(&name), name));
        }
    }
    plan.preview.files = plan.files.len() as u32;
    plan
}

fn read_source(src: &Path) -> Result<(PathBuf, State)> {
    let root = source_root(src)?;
    let mut store = Store::open(&root, "restore-reader")?;
    let state = store.replay()?;
    Ok((root, state))
}

#[uniffi::export]
impl Library {
    /// Makes today's snapshot of the library's sync state in `dir` (a folder on this device,
    /// never in the synced library) if the newest one is about a day old or more and something
    /// changed since, then removes those older than `KEEP_DAYS` days. Call it when the library
    /// has opened, off the main thread (it reads every change log).
    pub fn daily_snapshot(&self, dir: String) -> Result<SnapshotResult> {
        self.snapshot_at(Path::new(&dir), now_ms(), true)
    }

    /// Makes a snapshot now, unless nothing changed since the newest one.
    pub fn make_snapshot(&self, dir: String) -> Result<SnapshotResult> {
        self.snapshot_at(Path::new(&dir), now_ms(), false)
    }

    /// What `restore_from` would bring back from `source` (a snapshot's path, or a library
    /// folder such as an Export Library's), without writing anything.
    pub fn restore_preview(&self, source: String) -> Result<RestorePreview> {
        let (root, src) = read_source(Path::new(&source))?;
        let g = self.inner.lock().unwrap();
        Ok(make_plan(&g, &root, &src).preview)
    }

    /// Merges `source` into the library (see the module's notes): what is gone comes back, what
    /// is here stays as it is. Everything is written in this device's own log, so it syncs like
    /// any change. Returns what was done, for `undo_restore`.
    pub fn restore_from(&self, source: String) -> Result<RestoreReport> {
        if self.inner.lock().unwrap().store.hide_from_ai {
            return Err(CoreError::Invalid("Restore isn't available here.".into()));
        }
        let (root, src) = read_source(Path::new(&source))?;
        self.refresh()?;
        let plan = {
            let g = self.inner.lock().unwrap();
            make_plan(&g, &root, &src)
        };
        let mut report = RestoreReport { preview: plan.preview.clone(), ..Default::default() };
        if plan.preview.is_empty() {
            return Ok(report);
        }
        for id in &plan.put_back {
            if self.restore_paper(id.clone()).is_ok() {
                report.put_back.push(id.clone());
            }
        }
        {
            let mut g = self.inner.lock().unwrap();
            for (id, name, parent) in &plan.folders {
                g.write(OpKind::CollectionUpsert { id: id.clone(), name: name.clone(), parent: parent.clone() })?;
                report.folders.push(id.clone());
            }
            for r in &plan.readd {
                readd(&mut g, &src, r)?;
                report.papers.push(r.id.clone());
            }
            for a in &plan.annotations {
                g.write(OpKind::AnnotationUpsert { annotation: a.clone() })?;
                report.annotations.push(RestoredAnnotation { paper: a.paper_id.clone(), id: a.id.clone() });
            }
            for (paper, tag) in &plan.tags {
                g.write(OpKind::Tag { paper: paper.clone(), tag: tag.clone(), present: true })?;
                report.tags.push(RestoredTag { paper: paper.clone(), tag: tag.clone() });
            }
            for (c, paper) in &plan.members {
                g.write(OpKind::Member { collection: c.clone(), paper: paper.clone(), present: true })?;
            }
            let lib_root = g.store.root.clone();
            let new_papers: HashSet<&str> = plan.readd.iter().map(|r| r.id.as_str()).collect();
            for (from, rel) in &plan.files {
                let to = lib_root.join(rel);
                let mut aside = String::new();
                if !rel.contains('/') && to.exists() {
                    // a damaged root file: kept beside it, under a name the library doesn't read
                    aside = format!("{rel}.damaged-{}", now_ms());
                    if std::fs::rename(&to, lib_root.join(&aside)).is_err() {
                        report.failed.push(rel.clone());
                        continue;
                    }
                }
                match copy_file(from, &to) {
                    Ok(_) => {
                        let paper = rel.split('/').nth(1).unwrap_or("");
                        if !new_papers.contains(paper) {
                            report.files.push(RestoredFile { path: rel.clone(), aside });
                        }
                    }
                    Err(_) => {
                        if !aside.is_empty() {
                            let _ = std::fs::rename(lib_root.join(&aside), &to);
                        }
                        report.failed.push(rel.clone());
                    }
                }
            }
        }
        self.reindex()?;
        Ok(report)
    }

    /// Takes back a restore: the papers it added or put back go to Recently Deleted, and the
    /// highlights, notes, folders, tags and files it added go. Changes made since to what it
    /// brought back go with them.
    pub fn undo_restore(&self, report: RestoreReport) -> Result<()> {
        for id in report.papers.iter().chain(&report.put_back) {
            self.delete_paper(id.clone())?;
        }
        {
            let mut g = self.inner.lock().unwrap();
            for a in &report.annotations {
                if g.state.annotations.get(&a.paper).is_some_and(|m| m.contains_key(&a.id)) {
                    g.write(OpKind::AnnotationDelete { paper: a.paper.clone(), id: a.id.clone() })?;
                }
            }
            for f in &report.folders {
                if g.state.collections.contains_key(f) {
                    g.write(OpKind::CollectionDelete { id: f.clone() })?;
                }
            }
            for t in &report.tags {
                if g.state.papers.get(&t.paper).is_some_and(|p| p.tags.contains(&t.tag)) {
                    g.write(OpKind::Tag { paper: t.paper.clone(), tag: t.tag.clone(), present: false })?;
                }
            }
            let root = g.store.root.clone();
            for f in &report.files {
                if !(store::is_paper_file_path(&f.path) || (!f.path.contains('/') && f.path.ends_with(".json"))) {
                    continue;
                }
                let _ = std::fs::remove_file(root.join(&f.path));
                if !f.aside.is_empty() && !f.aside.contains('/') {
                    let _ = std::fs::rename(root.join(&f.aside), root.join(&f.path));
                }
            }
        }
        self.reindex()?;
        Ok(())
    }
}

/// Writes a paper of the source into the library again as `r.id`, with what it had.
fn readd(g: &mut Inner, src: &State, r: &ReAdd) -> Result<()> {
    let sp = &src.papers[&r.src];
    let id = r.id.clone();
    if sp.protected() {
        g.write(OpKind::AddProtectedPaper { paper: id.clone(), meta: sp.meta.clone(), keep_from_ai: sp.keep_from_ai, no_lookups: sp.no_lookups })?;
    } else {
        g.write(OpKind::AddPaper { paper: id.clone(), meta: sp.meta.clone() })?;
    }
    g.write(OpKind::SetAdded { paper: id.clone(), added: sp.date_added() })?;
    if sp.read {
        g.write(OpKind::SetRead { paper: id.clone(), read: true })?;
    }
    if sp.starred {
        g.write(OpKind::SetStarred { paper: id.clone(), starred: true })?;
    }
    if sp.must_read {
        g.write(OpKind::SetMustRead { paper: id.clone(), must_read: true })?;
    }
    for t in &sp.tags {
        g.write(OpKind::Tag { paper: id.clone(), tag: t.clone(), present: true })?;
    }
    for c in &sp.collections {
        if g.state.collections.contains_key(c) {
            g.write(OpKind::Member { collection: c.clone(), paper: id.clone(), present: true })?;
        }
    }
    let same = id == r.src;
    for a in src.annotations.get(&r.src).map(|m| m.values().cloned().collect::<Vec<_>>()).unwrap_or_default() {
        let a = if same { a } else { Annotation { id: uuid::Uuid::new_v4().to_string(), paper_id: id.clone(), ..a } };
        g.write(OpKind::AnnotationUpsert { annotation: a })?;
    }
    if let Some(fields) = src.bib_fields.get(&r.src).filter(|f| !f.is_empty()) {
        g.write(OpKind::SetBibFields { paper: id.clone(), fields: fields.clone() })?;
    }
    if let Some(text) = src.contributions.get(&r.src).filter(|t| !t.is_empty()) {
        g.write(OpKind::SetContribution { paper: id.clone(), text: text.clone() })?;
    }
    // its citation key, if it was its own and no other paper has it now
    if let Some(key) = src.cite_keys.get(&r.src).filter(|_| src.fixed_keys.contains(&r.src)) {
        let lower = key.to_lowercase();
        let taken = g.state.cite_keys.iter().any(|(other, k)| *other != id && k.to_lowercase() == lower);
        if !taken && g.state.cite_keys.get(&id) != Some(key) {
            g.write(OpKind::SetCiteKey { paper: id.clone(), key: key.clone() })?;
        }
    }
    Ok(())
}

impl Library {
    /// `daily_snapshot` / `make_snapshot` at `now` (Unix ms); `daily`: only if the newest is
    /// `DAILY_MS` old.
    pub(crate) fn snapshot_at(&self, dir: &Path, now: i64, daily: bool) -> Result<SnapshotResult> {
        std::fs::create_dir_all(dir)?;
        let list = library_snapshots(dir.to_string_lossy().into_owned());
        let newest = list.first();
        let done = |reason| Ok(SnapshotResult { reason, made: None, pruned: prune(dir, now) });
        if daily && newest.is_some_and(|s| now - s.created < DAILY_MS && s.created <= now) {
            return done(SnapshotReason::Recent);
        }
        let (root, papers, highlights) = {
            let g = self.inner.lock().unwrap();
            let highlights: usize = g.state.annotations.values().map(|m| m.len()).sum();
            (g.store.root.clone(), g.state.papers.len() as u32, highlights as u32)
        };
        let files = state_files(&root);
        if !files.iter().any(|f| f.starts_with("ops/")) {
            return done(SnapshotReason::Empty);
        }
        let print = fingerprint(&root, &files);
        if newest.and_then(|s| read_manifest(Path::new(&s.path))).is_some_and(|m| m.fingerprint == print) {
            return done(SnapshotReason::Unchanged);
        }
        let id = format!("snapshot-{now}");
        let tmp = dir.join(format!(".partial-{now}-{}", uuid::Uuid::new_v4().simple()));
        let made = (|| -> Result<LibrarySnapshot> {
            std::fs::create_dir_all(tmp.join("ops"))?;
            std::fs::create_dir_all(tmp.join("papers"))?;
            let mut bytes = 0;
            let mut n = 0;
            for rel in &files {
                let from = root.join(rel);
                let to = tmp.join(rel);
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(d)?;
                }
                match std::fs::copy(&from, &to) {
                    Ok(b) => {
                        bytes += b;
                        n += 1;
                    }
                    // gone meanwhile (a sync, a delete): the rest still goes
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
            let m = Manifest { version: 1, created: now, papers, highlights, files: n, bytes, fingerprint: print.clone(), library: root.to_string_lossy().into_owned() };
            std::fs::write(tmp.join(MANIFEST), serde_json::to_vec_pretty(&m).unwrap_or_default())?;
            let to = dir.join(&id);
            if to.exists() {
                std::fs::remove_dir_all(&to)?;
            }
            std::fs::rename(&tmp, &to)?;
            Ok(LibrarySnapshot { id: id.clone(), path: to.to_string_lossy().into_owned(), created: now, papers, highlights, bytes })
        })();
        match made {
            Ok(s) => Ok(SnapshotResult { reason: SnapshotReason::Made, made: Some(s), pruned: prune(dir, now) }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp);
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn lib(d: &Path, device: &str) -> Arc<Library> {
        Library::open(d.join("lib").to_string_lossy().into(), d.join(format!("cache-{device}")).to_string_lossy().into(), device.into()).unwrap()
    }

    fn meta(title: &str, doi: &str) -> PaperMeta {
        PaperMeta { title: title.into(), authors: vec!["Anna Smith".into()], date: "2021".into(), doi: doi.into(), ..Default::default() }
    }

    fn highlight(paper: &str, quote: &str, note: &str) -> Annotation {
        Annotation {
            id: String::new(),
            paper_id: paper.into(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: "epub".into(),
            position: String::new(),
            quote: quote.into(),
            prefix: String::new(),
            suffix: String::new(),
            note: note.into(),
            created: 0,
            modified: 0,
            spans: String::new(),
        }
    }

    #[test]
    fn snapshots_are_made_skipped_and_pruned() {
        let d = tempfile::tempdir().unwrap();
        let snaps = d.path().join("Snapshots");
        let l = lib(d.path(), "mac");
        // nothing yet
        assert_eq!(l.snapshot_at(&snaps, 1_000, true).unwrap().reason, SnapshotReason::Empty);
        let p = l.add_paper(meta("Iron rims in chronic lesions", "10.1000/a"), None, None, None).unwrap();
        l.save_annotation(highlight(&p.id, "iron rims", "")).unwrap();
        std::fs::create_dir_all(d.path().join("lib/papers").join(&p.id)).unwrap();
        std::fs::write(d.path().join("lib/papers").join(&p.id).join("ink-page-1.drawing"), b"ink").unwrap();
        std::fs::write(d.path().join("lib/papers").join(&p.id).join("paper.pdf"), b"%PDF").unwrap();
        std::fs::write(d.path().join("lib/smart-folders.json"), b"[]").unwrap();
        let t0 = 10 * DAY_MS;
        let r = l.snapshot_at(&snaps, t0, true).unwrap();
        assert_eq!(r.reason, SnapshotReason::Made);
        let s = r.made.unwrap();
        assert_eq!((s.papers, s.highlights), (1, 1));
        let dir = Path::new(&s.path);
        assert!(dir.join("ops/mac.jsonl").exists());
        assert!(dir.join("smart-folders.json").exists());
        assert!(dir.join("papers").join(&p.id).join("ink-page-1.drawing").exists(), "Pencil drawings are kept");
        assert!(!dir.join("papers").join(&p.id).join("paper.pdf").exists(), "PDFs are not copied");
        // a day isn't over yet; then nothing changed
        assert_eq!(l.snapshot_at(&snaps, t0 + 3_600_000, true).unwrap().reason, SnapshotReason::Recent);
        assert_eq!(l.snapshot_at(&snaps, t0 + DAY_MS, true).unwrap().reason, SnapshotReason::Unchanged);
        assert_eq!(l.snapshot_at(&snaps, t0 + DAY_MS, false).unwrap().reason, SnapshotReason::Unchanged);
        // a change a day for 16 days: 14 days are kept
        for day in 1..=16 {
            l.set_tag(p.id.clone(), format!("day{day}"), true).unwrap();
            let r = l.snapshot_at(&snaps, t0 + day * DAY_MS, true).unwrap();
            assert_eq!(r.reason, SnapshotReason::Made, "day {day}");
        }
        let list = library_snapshots(snaps.to_string_lossy().into());
        assert_eq!(list.len(), 15, "today and the 14 days before it");
        assert_eq!(list[0].created, t0 + 16 * DAY_MS);
        assert_eq!(list.last().unwrap().created, t0 + 2 * DAY_MS);
        // the newest stays however old it is
        let r = l.snapshot_at(&snaps, t0 + 100 * DAY_MS, true).unwrap();
        assert_eq!(r.reason, SnapshotReason::Unchanged);
        assert_eq!(library_snapshots(snaps.to_string_lossy().into()).len(), 1);
        // a snapshot can be opened as a library
        let o = Library::open(list[0].path.clone(), d.path().join("cache-o").to_string_lossy().into(), "reader".into()).unwrap();
        assert_eq!(o.paper(p.id.clone()).unwrap().meta.title, "Iron rims in chronic lesions");
    }

    #[test]
    fn restore_brings_back_what_was_deleted_and_keeps_newer_work() {
        let d = tempfile::tempdir().unwrap();
        let snaps = d.path().join("Snapshots");
        let l = lib(d.path(), "mac");
        let folder = l.create_collection("Lesions".into(), None).unwrap();
        let a = l.add_paper(meta("Iron rims in chronic lesions", "10.1000/a"), None, None, None).unwrap();
        let b = l.add_paper(meta("Paramagnetic rim lesions", "10.1000/b"), None, None, None).unwrap();
        let c = l.add_paper(meta("Slowly expanding lesions", "10.1000/c"), None, None, None).unwrap();
        let k = l.add_protected_paper(meta("A manuscript under review", ""), None, None, None, true, true).unwrap();
        l.set_tag(a.id.clone(), "rims".into(), true).unwrap();
        l.set_tag(b.id.clone(), "keep".into(), true).unwrap();
        l.set_starred(a.id.clone(), true).unwrap();
        l.set_membership(folder.id.clone(), a.id.clone(), true).unwrap();
        l.set_membership(folder.id.clone(), b.id.clone(), true).unwrap();
        l.save_annotation(highlight(&a.id, "iron rims", "important")).unwrap();
        let hb = l.save_annotation(highlight(&b.id, "paramagnetic", "")).unwrap();
        let key_a = l.cite_keys(vec![a.id.clone()])[0].clone();
        let pd = d.path().join("lib/papers").join(&b.id);
        std::fs::create_dir_all(&pd).unwrap();
        std::fs::write(pd.join("ink-page-2.drawing"), b"ink").unwrap();
        let snap = l.snapshot_at(&snaps, now_ms(), false).unwrap().made.unwrap();

        // later: a deleted for good, k deleted for good, c to Recently Deleted, b's highlight and
        // drawing gone, the folder deleted, b's title edited (newer work), a new paper
        l.delete_paper_now(a.id.clone()).unwrap();
        l.delete_paper_now(k.id.clone()).unwrap();
        l.delete_paper(c.id.clone()).unwrap();
        l.delete_annotation(b.id.clone(), hb.id.clone()).unwrap();
        std::fs::remove_file(pd.join("ink-page-2.drawing")).unwrap();
        l.delete_collection(folder.id.clone()).unwrap();
        let mut m = b.meta.clone();
        m.title = "Paramagnetic rim lesions (edited)".into();
        l.update_meta(b.id.clone(), m).unwrap();
        l.set_tag(b.id.clone(), "keep".into(), false).unwrap();
        let n = l.add_paper(meta("A newer paper", "10.1000/n"), None, None, None).unwrap();

        let pv = l.restore_preview(snap.path.clone()).unwrap();
        assert_eq!(pv.papers.len(), 3, "{pv:?}");
        assert!(pv.papers.iter().any(|p| p.title == "Iron rims in chronic lesions" && p.reason == RestoreReason::DeletedForGood && p.highlights == 1));
        assert!(pv.papers.iter().any(|p| p.title == "Slowly expanding lesions" && p.reason == RestoreReason::RecentlyDeleted));
        assert_eq!(pv.highlights, 1);
        assert_eq!(pv.folders, vec!["Lesions".to_string()]);
        assert_eq!(pv.tags, vec!["keep".to_string(), "rims".to_string()]);
        assert_eq!(pv.files, 1);
        // nothing written yet
        assert!(l.paper(c.id.clone()).is_none());

        let r = l.restore_from(snap.path.clone()).unwrap();
        assert!(r.failed.is_empty(), "{r:?}");
        let all = l.full_papers(PaperFilter::default(), SortKey::Added);
        let a2 = all.iter().find(|p| p.meta.title == "Iron rims in chronic lesions").expect("a is back");
        assert_ne!(a2.id, a.id, "a restored copy: a deleted id stays deleted");
        assert!(a2.starred && a2.tags == vec!["rims".to_string()]);
        assert_eq!(a2.collections, vec![folder.id.clone()], "in its folder, which is back");
        assert_eq!(a2.cite_key, key_a, "its citation key, free again");
        assert_eq!(a2.added, a.added, "its date added");
        let anns = l.annotations(a2.id.clone());
        assert_eq!((anns.len(), anns[0].note.as_str()), (1, "important"));
        let k2 = all.iter().find(|p| p.meta.title == "A manuscript under review").expect("k is back");
        assert!(k2.keep_from_ai && k2.no_lookups, "still kept away from AI");
        assert!(l.paper(c.id.clone()).is_some(), "put back from Recently Deleted");
        let b2 = l.paper(b.id.clone()).unwrap();
        assert_eq!(b2.meta.title, "Paramagnetic rim lesions (edited)", "newer edits stay");
        assert_eq!(b2.tags, vec!["keep".to_string()], "a tag no paper had any more comes back");
        assert_eq!(l.annotations(b.id.clone()).len(), 1, "its highlight is back");
        assert!(pd.join("ink-page-2.drawing").exists(), "its drawing is back");
        assert!(b2.collections.contains(&folder.id));
        assert!(l.paper(n.id.clone()).is_some(), "newer papers stay");
        // a second restore has nothing left to bring back
        let again = l.restore_preview(snap.path.clone()).unwrap();
        assert!(again.is_empty(), "{again:?}");

        // undo
        l.undo_restore(r).unwrap();
        let titles: Vec<String> = l.full_papers(PaperFilter::default(), SortKey::Added).into_iter().map(|p| p.meta.title).collect();
        assert!(!titles.contains(&"Iron rims in chronic lesions".to_string()) && !titles.contains(&"Slowly expanding lesions".to_string()));
        assert!(l.collections().is_empty());
        assert!(l.annotations(b.id.clone()).is_empty());
        assert!(!pd.join("ink-page-2.drawing").exists());
        assert!(l.trashed_papers().iter().any(|t| t.paper.meta.title == "Iron rims in chronic lesions"), "undone copies wait in Recently Deleted");
        // restoring again after an undo puts those copies back rather than making more
        let before = l.trashed_papers().len();
        l.restore_from(snap.path.clone()).unwrap();
        let titles: Vec<String> = l.full_papers(PaperFilter::default(), SortKey::Added).into_iter().map(|p| p.meta.title).collect();
        assert_eq!(titles.iter().filter(|t| *t == "Iron rims in chronic lesions").count(), 1);
        assert_eq!(titles.iter().filter(|t| *t == "A manuscript under review").count(), 1);
        assert!(l.trashed_papers().len() < before);
        assert_eq!(titles.len(), 5, "{titles:?}");
    }

    #[test]
    fn restore_fills_in_a_lost_log_and_a_paper_added_again() {
        let d = tempfile::tempdir().unwrap();
        let snaps = d.path().join("Snapshots");
        // a paper from another device, whose log is then lost
        let phone = lib(d.path(), "phone");
        let p = phone.add_paper(meta("Remyelination in the cortex", "10.1000/r"), None, None, None).unwrap();
        phone.save_annotation(highlight(&p.id, "remyelination", "")).unwrap();
        drop(phone);
        let l = lib(d.path(), "mac");
        let q = l.add_paper(meta("Microglia at the rim", "10.1000/q"), None, None, None).unwrap();
        l.save_annotation(highlight(&q.id, "microglia", "note")).unwrap();
        let snap = l.snapshot_at(&snaps, now_ms(), false).unwrap().made.unwrap();
        std::fs::remove_file(d.path().join("lib/ops/phone.jsonl")).unwrap();
        // q deleted for good, then added again (without its highlight)
        l.delete_paper_now(q.id.clone()).unwrap();
        let q2 = l.add_paper(meta("Microglia at the rim", "10.1000/Q"), None, None, None).unwrap();
        l.refresh().unwrap();
        assert!(l.paper(p.id.clone()).is_none());

        let pv = l.restore_preview(snap.path.clone()).unwrap();
        assert_eq!(pv.papers.len(), 1);
        assert_eq!(pv.papers[0].reason, RestoreReason::Missing);
        assert_eq!(pv.highlights, 1, "q's highlight goes to the paper added again");
        l.restore_from(snap.path.clone()).unwrap();
        assert!(l.paper(p.id.clone()).is_some(), "the lost log's paper, under its own id");
        assert_eq!(l.annotations(p.id.clone()).len(), 1);
        assert_eq!(l.full_papers(PaperFilter::default(), SortKey::Added).len(), 2, "no duplicate of q");
        assert_eq!(l.annotations(q2.id.clone())[0].note, "note");
        assert!(!d.path().join("lib/ops/phone.jsonl").exists(), "only this device's log is written");
    }

    #[test]
    fn a_paper_with_only_the_same_title_is_not_taken_for_the_deleted_one() {
        let d = tempfile::tempdir().unwrap();
        let snaps = d.path().join("Snapshots");
        let l = lib(d.path(), "mac");
        // no DOIs: recognised by title, first author and year
        let a = l.add_paper(meta("Editorial: the year in glia research", ""), None, None, None).unwrap();
        l.save_annotation(highlight(&a.id, "glia", "mine")).unwrap();
        let b = l.add_paper(meta("Oligodendrocytes in ageing white matter", ""), None, None, None).unwrap();
        l.save_annotation(highlight(&b.id, "white matter", "")).unwrap();
        let snap = l.snapshot_at(&snaps, now_ms(), false).unwrap().made.unwrap();
        l.delete_paper_now(a.id.clone()).unwrap();
        l.delete_paper_now(b.id.clone()).unwrap();
        // a different editorial with the same title (another author), and b added again as it was
        let other = PaperMeta { authors: vec!["Jones, Ben".into()], ..meta("Editorial: the year in glia research", "") };
        let a2 = l.add_paper(other, None, None, None).unwrap();
        let b2 = l.add_paper(PaperMeta { authors: vec!["Smith, Anna".into()], ..meta("Oligodendrocytes in ageing white matter", "") }, None, None, None).unwrap();

        let pv = l.restore_preview(snap.path.clone()).unwrap();
        assert_eq!(pv.papers.len(), 1, "{:?}", pv.papers);
        assert_eq!(pv.papers[0].reason, RestoreReason::DeletedForGood, "the editorial comes back as its own copy");
        l.restore_from(snap.path.clone()).unwrap();
        assert!(l.annotations(a2.id.clone()).is_empty(), "the other editorial gets no highlight");
        assert_eq!(l.annotations(b2.id.clone()).len(), 1, "b added again (\"Smith, Anna\" is Anna Smith) gets its highlight");
        assert_eq!(l.full_papers(PaperFilter::default(), SortKey::Added).len(), 3);
    }

    #[test]
    fn restore_refuses_a_folder_without_logs() {
        let d = tempfile::tempdir().unwrap();
        let l = lib(d.path(), "mac");
        let e = l.restore_preview(d.path().join("nothing").to_string_lossy().into()).unwrap_err();
        assert!(e.to_string().contains("isn't a Lunta library"), "{e}");
        assert!(!d.path().join("nothing").exists(), "nothing made there");
    }
}
