//! Sync-safe library storage.
//!
//! Layout (the root can live in iCloud Drive):
//!
//! ```text
//! <root>/papers/<paper-id>/paper.pdf | book.epub | fulltext.txt   write-once blobs
//! <root>/ops/<device-id>.jsonl                                      append-only change log, one per device
//! ```
//!
//! Every mutable fact is an `Op` in the writing device's own log, so two devices never write the
//! same file and iCloud never has to resolve a conflict. State is rebuilt by replaying all logs in
//! timestamp order; the last write wins per field.

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OpKind {
    AddPaper { paper: String, meta: PaperMeta },
    SetMeta { paper: String, meta: PaperMeta },
    DeletePaper { paper: String },
    SetRead { paper: String, read: bool },
    SetStarred { paper: String, starred: bool },
    /// On the Must Read list (older versions skip this op).
    SetMustRead { paper: String, must_read: bool },
    /// Fixes the paper's citation key (older versions skip this op; see `State::assign_cite_keys`).
    SetCiteKey { paper: String, key: String },
    Tag { paper: String, tag: String, present: bool },
    CollectionUpsert { id: String, name: String, parent: Option<String> },
    CollectionDelete { id: String },
    /// BibTeX entries that aren't papers (software, web pages), kept with a folder from an
    /// imported .bib and written into its kept .bib file as they are; the latest wins (older
    /// versions skip this op).
    CollectionBib { collection: String, bib: String },
    Member { collection: String, paper: String, present: bool },
    AnnotationUpsert { annotation: Annotation },
    AnnotationDelete { paper: String, id: String },
    /// What the checks found for a paper: retractions, corrections, a published version, and the
    /// researcher's choices about it (`checks::PaperUpdates`; the latest wins; older versions skip
    /// this op).
    SetUpdates { paper: String, updates: crate::checks::PaperUpdates },
    /// BibTeX fields the researcher wrote for a paper in an imported .bib (keep-keys import:
    /// an author list as "{Qwen Team}" or "… and others", their booktitle, `type`, `note`…), as
    /// written; each replaces Lunta's field of that name in BibTeX outputs, or is added. Empty:
    /// none. The latest wins; older versions skip this op.
    SetBibFields { paper: String, fields: Vec<(String, String)> },
    /// How BibTeX outputs shorten long author lists, for the whole library so every device writes
    /// the same .bib (`export::BibtexOptions`; the latest wins; older versions skip this op).
    SetBibtexOptions { max_authors: u32, shown_authors: u32 },
    /// A paper being added, or whose details couldn't be found (`PendingAdd`; the op's device
    /// and time say who adds it and since when); None: done. The latest wins; older versions
    /// skip this op.
    SetAdding { paper: String, adding: Option<crate::model::PendingAdd> },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Op {
    pub at: i64,
    pub device: String,
    #[serde(flatten)]
    pub kind: OpKind,
}

#[derive(Clone, Debug, Default)]
pub struct PaperState {
    pub meta: PaperMeta,
    pub added: i64,
    pub modified: i64,
    pub read: bool,
    pub starred: bool,
    pub must_read: bool,
    pub tags: BTreeSet<String>,
    pub collections: BTreeSet<String>,
    /// The latest `SetCiteKey` for the paper: (key, at, device).
    pub key_claim: Option<(String, i64, String)>,
    /// Being added, or its details not found (`SetAdding`).
    pub adding: Option<crate::model::PendingAdd>,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub papers: BTreeMap<String, PaperState>,
    pub collections: BTreeMap<String, (String, Option<String>)>,
    pub annotations: BTreeMap<String, BTreeMap<String, Annotation>>, // paper -> id -> annotation
    pub deleted: BTreeSet<String>,
    /// Every paper's citation key (unique, compared without case).
    pub cite_keys: BTreeMap<String, String>,
    /// Papers whose key is fixed: their own `SetCiteKey`. The others have a key worked out from
    /// their details until one is written (see `assign_cite_keys`).
    pub fixed_keys: BTreeSet<String>,
    /// Folder id -> its extra BibTeX entries (`CollectionBib`).
    pub collection_bib: BTreeMap<String, String>,
    /// Paper id -> what the checks found (`SetUpdates`).
    pub updates: BTreeMap<String, crate::checks::PaperUpdates>,
    /// Paper id -> its own BibTeX fields (`SetBibFields`).
    pub bib_fields: BTreeMap<String, Vec<(String, String)>>,
    /// The latest `SetBibtexOptions`, if any.
    pub bibtex_options: Option<crate::export::BibtexOptions>,
}

impl State {
    fn apply(&mut self, op: &Op) {
        match &op.kind {
            OpKind::AddPaper { paper, meta } => {
                if self.deleted.contains(paper) {
                    return;
                }
                let p = self.papers.entry(paper.clone()).or_default();
                if p.added == 0 {
                    p.added = op.at;
                    p.meta = meta.clone();
                }
                p.modified = p.modified.max(op.at);
            }
            OpKind::SetMeta { paper, meta } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.meta = meta.clone();
                    p.modified = op.at;
                }
            }
            OpKind::DeletePaper { paper } => {
                self.papers.remove(paper);
                self.annotations.remove(paper);
                self.updates.remove(paper);
                self.bib_fields.remove(paper);
                self.deleted.insert(paper.clone());
            }
            OpKind::SetRead { paper, read } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.read = *read;
                }
            }
            OpKind::SetStarred { paper, starred } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.starred = *starred;
                }
            }
            OpKind::SetMustRead { paper, must_read } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.must_read = *must_read;
                }
            }
            OpKind::SetCiteKey { paper, key } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.key_claim = Some((key.clone(), op.at, op.device.clone()));
                }
            }
            OpKind::Tag { paper, tag, present } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    if *present {
                        p.tags.insert(tag.clone());
                    } else {
                        p.tags.remove(tag);
                    }
                }
            }
            OpKind::CollectionUpsert { id, name, parent } => {
                self.collections.insert(id.clone(), (name.clone(), parent.clone()));
            }
            OpKind::CollectionBib { collection, bib } => {
                if bib.trim().is_empty() {
                    self.collection_bib.remove(collection);
                } else {
                    self.collection_bib.insert(collection.clone(), bib.clone());
                }
            }
            OpKind::CollectionDelete { id } => {
                self.collections.remove(id);
                self.collection_bib.remove(id);
                for p in self.papers.values_mut() {
                    p.collections.remove(id);
                }
            }
            OpKind::Member { collection, paper, present } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    if *present {
                        p.collections.insert(collection.clone());
                    } else {
                        p.collections.remove(collection);
                    }
                }
            }
            OpKind::AnnotationUpsert { annotation } => {
                if self.papers.contains_key(&annotation.paper_id) {
                    self.annotations
                        .entry(annotation.paper_id.clone())
                        .or_default()
                        .insert(annotation.id.clone(), annotation.clone());
                }
            }
            OpKind::AnnotationDelete { paper, id } => {
                if let Some(m) = self.annotations.get_mut(paper) {
                    m.remove(id);
                }
            }
            OpKind::SetUpdates { paper, updates } => {
                if !self.papers.contains_key(paper) {
                    return;
                }
                if updates.is_empty() {
                    self.updates.remove(paper);
                } else {
                    self.updates.insert(paper.clone(), updates.clone());
                }
            }
            OpKind::SetBibFields { paper, fields } => {
                if !self.papers.contains_key(paper) {
                    return;
                }
                if fields.is_empty() {
                    self.bib_fields.remove(paper);
                } else {
                    self.bib_fields.insert(paper.clone(), fields.clone());
                }
            }
            OpKind::SetAdding { paper, adding } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.adding = adding.clone().map(|a| crate::model::PendingAdd { device: op.device.clone(), since: op.at, ..a });
                }
            }
            OpKind::SetBibtexOptions { max_authors, shown_authors } => {
                self.bibtex_options = Some(crate::export::BibtexOptions { max_authors: *max_authors, shown_authors: *shown_authors });
            }
        }
    }

    /// Drops memberships pointing at collections that no longer exist.
    fn finish(&mut self) {
        let ids: BTreeSet<String> = self.collections.keys().cloned().collect();
        for p in self.papers.values_mut() {
            p.collections.retain(|c| ids.contains(c));
        }
        self.assign_cite_keys();
    }

    /// Works out every paper's citation key from the logs alone, so every device that has the
    /// same logs gets the same keys, without writing anything:
    ///
    /// 1. A paper's own key is its latest `SetCiteKey` (written when it was added, when a key
    ///    was first exported or copied, before an edit would change it, or by the user).
    /// 2. Two devices may give the same key to different papers before they have seen each
    ///    other's logs: the earliest claim (time, device, paper id) keeps it.
    /// 3. Every other paper (added by an older version, or that lost in 2) gets its base key
    ///    (the claim it lost, or `export::cite_key` of its details) with the first free suffix,
    ///    in the order the papers were added (then by id). New claims never take these keys,
    ///    because a device only writes a key that is free in its own state.
    fn assign_cite_keys(&mut self) {
        let mut taken = std::collections::HashSet::new();
        let mut keys = BTreeMap::new();
        let mut fixed = BTreeSet::new();
        let mut claims: Vec<(i64, &str, &str, &str)> = self
            .papers
            .iter()
            .filter_map(|(id, p)| p.key_claim.as_ref().map(|(k, at, dev)| (*at, dev.as_str(), id.as_str(), k.as_str())))
            .collect();
        claims.sort();
        for (_, _, id, key) in claims {
            if !key.is_empty() && taken.insert(key.to_lowercase()) {
                keys.insert(id.to_string(), key.to_string());
                fixed.insert(id.to_string());
            }
        }
        let mut rest: Vec<(i64, &str)> =
            self.papers.iter().filter(|(id, _)| !fixed.contains(*id)).map(|(id, p)| (p.added, id.as_str())).collect();
        rest.sort();
        for (_, id) in rest {
            let p = &self.papers[id];
            let base = match &p.key_claim {
                Some((k, _, _)) if !k.is_empty() => k.clone(),
                _ => crate::export::cite_key(&p.meta),
            };
            let key = crate::export::unique_key(&base, &taken);
            taken.insert(key.to_lowercase());
            keys.insert(id.to_string(), key);
        }
        self.cite_keys = keys;
        self.fixed_keys = fixed;
    }
}

pub struct Store {
    pub root: PathBuf,
    pub device: String,
    /// (size, mtime) of every log at the last replay; used to detect changes from other devices.
    seen: HashMap<PathBuf, (u64, i64)>,
    /// Paper files in the library's cloud folder that are not on this device ("papers/<id>/paper.pdf"):
    /// a Google Drive library synced on demand (`Library::set_remote_files`). Count as present.
    pub remote: BTreeSet<String>,
    /// Damaged records found by the last replay: (log file name, line number from 1). Skipped,
    /// never deleted or rewritten. A partly written last line (an append cut short, a file still
    /// syncing) is not counted.
    pub problems: Vec<(String, u32)>,
}

impl Store {
    pub fn open(root: &Path, device: &str) -> Result<Store> {
        if device.is_empty() || device.contains('/') || device.starts_with('.') {
            return Err(CoreError::Invalid("invalid device id".into()));
        }
        fs::create_dir_all(root.join("papers"))?;
        fs::create_dir_all(root.join("ops"))?;
        Ok(Store { root: root.to_path_buf(), device: device.to_string(), seen: HashMap::new(), remote: BTreeSet::new(), problems: Vec::new() })
    }

    pub fn paper_dir(&self, id: &str) -> PathBuf {
        self.root.join("papers").join(id)
    }

    pub fn file_path(&self, id: &str, kind: FileKind) -> PathBuf {
        self.paper_dir(id).join(kind.file_name())
    }

    /// True if the file exists on this device, as an iCloud placeholder (".name.icloud"), or in
    /// the Google Drive folder of a library synced on demand (`remote`).
    pub fn has_file(&self, id: &str, kind: FileKind) -> bool {
        let dir = self.paper_dir(id);
        dir.join(kind.file_name()).exists()
            || dir.join(format!(".{}.icloud", kind.file_name())).exists()
            || (!self.remote.is_empty() && self.remote.contains(&format!("papers/{id}/{}", kind.file_name())))
    }

    /// Writes a blob atomically (temp file + rename) so a half-written file never syncs.
    pub fn write_file(&self, id: &str, kind: FileKind, data: &[u8]) -> Result<()> {
        let dir = self.paper_dir(id);
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{}.tmp-{}", kind.file_name(), self.device));
        fs::write(&tmp, data)?;
        fs::rename(&tmp, dir.join(kind.file_name()))?;
        Ok(())
    }

    pub fn append(&mut self, kind: OpKind) -> Result<Op> {
        let op = Op { at: now_ms(), device: self.device.clone(), kind };
        let line = serde_json::to_string(&op).map_err(|e| CoreError::Invalid(e.to_string()))?;
        let path = self.log_path();
        let mut f = fs::OpenOptions::new().create(true).append(true).open(&path)?;
        writeln!(f, "{line}")?;
        drop(f);
        // our own write is not a "change from elsewhere"
        if let Some(sig) = file_sig(&path) {
            self.seen.insert(path, sig);
        }
        Ok(op)
    }

    fn log_path(&self) -> PathBuf {
        self.root.join("ops").join(format!("{}.jsonl", self.device))
    }

    /// Log files (excluding iCloud placeholders), plus whether any changed since the last call.
    fn logs(&self) -> Result<(Vec<PathBuf>, bool)> {
        let mut out = Vec::new();
        let mut changed = false;
        for e in fs::read_dir(self.root.join("ops"))? {
            let p = e?.path();
            if p.extension().map(|x| x == "jsonl").unwrap_or(false)
                && !p.file_name().unwrap().to_string_lossy().starts_with('.')
            {
                let sig = file_sig(&p);
                if sig.is_none() || self.seen.get(&p).copied() != sig {
                    changed = true;
                }
                out.push(p);
            }
        }
        if out.len() != self.seen.len() {
            changed = true;
        }
        out.sort();
        Ok((out, changed))
    }

    pub fn needs_replay(&self) -> Result<bool> {
        Ok(self.logs()?.1)
    }

    /// Replays every device log into a fresh state.
    pub fn replay(&mut self) -> Result<State> {
        let (logs, _) = self.logs()?;
        let mut ops: Vec<Op> = Vec::new();
        self.seen.clear();
        self.problems.clear();
        for p in logs {
            let text = fs::read_to_string(&p)?;
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<Op>(line) {
                    Ok(op) => ops.push(op),
                    // a partially synced or written last line is skipped and picked up on the next refresh
                    Err(_) if i + 1 == lines.len() && !text.ends_with('\n') => {}
                    // an op a newer version wrote (one this version doesn't know) isn't damage: skipped
                    // quietly, as every version skips what was added after it
                    Err(e) if written_by_newer(&e) => {}
                    Err(_) => {
                        let name = p.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
                        self.problems.push((name, i as u32 + 1));
                    }
                }
            }
            if let Some(sig) = file_sig(&p) {
                self.seen.insert(p, sig);
            }
        }
        ops.sort_by(|a, b| (a.at, &a.device).cmp(&(b.at, &b.device)));
        let mut st = State::default();
        for op in &ops {
            st.apply(op);
        }
        st.finish();
        Ok(st)
    }

    /// iCloud placeholders (".name.icloud") for files that have not been downloaded yet.
    pub fn placeholders(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut dirs = vec![self.root.join("ops")];
        if let Ok(rd) = fs::read_dir(self.root.join("papers")) {
            dirs.extend(rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()));
        }
        for d in dirs {
            if let Ok(rd) = fs::read_dir(&d) {
                for e in rd.filter_map(|e| e.ok()) {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n.starts_with('.') && n.ends_with(".icloud") {
                        out.push(e.path().to_string_lossy().to_string());
                    }
                }
            }
        }
        out
    }
}

/// A record that is sound JSON but names an op (or a kind of something) this version doesn't
/// know: a newer version's, not a damaged one.
fn written_by_newer(e: &serde_json::Error) -> bool {
    e.is_data() && e.to_string().contains("unknown variant")
}

fn file_sig(p: &Path) -> Option<(u64, i64)> {
    let m = fs::metadata(p).ok()?;
    let mt = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as i64;
    Some((m.len(), mt))
}
