//! The Syncer: mirrors a library between a local working folder and a `RemoteStore`.
//!
//! # Rules
//!
//! Every path is classified by where it sits in the library layout (`store.rs`):
//!
//! | path                          | owner        | rule                                              |
//! |-------------------------------|--------------|---------------------------------------------------|
//! | `ops/<this device>.jsonl`     | this device  | uploaded whole when it grew; never overwritten by a download that would lose lines |
//! | `ops/<other>.jsonl`           | other device | download only; **never uploaded or modified here** |
//! | `positions/<this device>.json`| this device  | uploaded; merged per paper by newest `at` if the remote differs |
//! | `positions/<other>.json`      | other device | download only                                     |
//! | `papers/<id>/<file>`          | nobody       | three-way sync, deletes propagate (see below)     |
//! | `<name>.json` at the root     | nobody       | three-way sync, last writer wins by modified time |
//!
//! Anything else (dot files, other folders) is ignored on both sides.
//!
//! **Three-way**: the state file remembers, per path, the remote version (md5/size/time) and the local
//! (size, mtime) as of the last time they were identical. Only-local-changed uploads, only-remote-changed
//! downloads, both-changed is a conflict resolved by newest modification time (the loser's local copy is
//! saved under `.lunta-sync/conflicts/`; Drive keeps its own revisions). A file that was synced and is now
//! missing on one side was deleted there, so the deletion is applied to the other side unless that side has
//! changed it since (an edit beats a delete). A mass-deletion guard refuses to apply more than half of the
//! tracked files (or >10) at once, which protects against a wiped working folder or a bad listing.
//!
//! **Order**: paper files, then positions, then shared JSON, and op logs last, both ways, so a remote
//! reader never sees an op that refers to a paper file that has not arrived yet.
//!
//! **Incremental**: `RemoteStore::list(cursor)` returns only what changed (Drive `changes` API); the
//! remote file table lives in the state file. Local files are compared by (size, mtime) and hashed
//! only when that differs. State is written every few transfers, so an interrupted sync resumes with
//! at most a few files redone (which are recognised as identical by md5 and cost no transfer).
//!
//! **Lazy**: with `SyncOptions::lazy`, big paper files (PDF, EPUB, narration) are not downloaded by a
//! sync; `fetch_paper` / `fetch_file` get them on demand (e.g. when the Android app or an iPhone opens
//! a paper). A big file that is only on the remote is never a deletion, whether it was never
//! downloaded or its download was removed with `remove_download` (which records it as not here).
//! Deleting a downloaded file any other way is still a deletion, passed on to the remote.

use super::remote::*;
use super::util::*;
use crate::model::{now_ms, CoreError, FileKind, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub type ProgressFn = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct SyncOptions {
    /// Where the sync bookkeeping lives (JSON). Keep it on the device, next to the working folder.
    pub state_path: PathBuf,
    /// Do not download PDFs/EPUBs/narration during a sync; fetch them on demand.
    pub lazy: bool,
    /// Called with a short line per transfer ("upload ops/x.jsonl"), e.g. for a progress display.
    pub progress: Option<ProgressFn>,
    /// The working folder is itself shared with other devices (a Mac's iCloud library, which the
    /// iPhone writes to): every device's op log and positions are passed on both ways (logs merged
    /// line by line, positions per paper), not only this device's. Makes the Mac a bridge between
    /// iCloud and Drive.
    pub bridge: bool,
    /// Other device ids whose op logs this device publishes as its own: the AI agent (lunta-mcp)
    /// on a Mac whose library is synced through the API writes `ops/agent-….jsonl` into the same
    /// working folder, and only this device can upload it. Merged like the device's own log.
    pub also_own: Vec<String>,
}

impl SyncOptions {
    pub fn new(state_path: impl Into<PathBuf>) -> SyncOptions {
        SyncOptions { state_path: state_path.into(), lazy: false, progress: None, bridge: false, also_own: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub uploaded: u32,
    pub downloaded: u32,
    pub deleted_local: u32,
    pub deleted_remote: u32,
    /// Paths where both sides changed (resolved, see module docs).
    pub conflicts: Vec<String>,
    pub errors: Vec<String>,
    /// Messages for the user that are not errors (see `Listing::notices`).
    pub notices: Vec<String>,
    /// Big files left on the remote because of `lazy`.
    pub skipped_lazy: u32,
    /// Something in the working folder changed: the caller should `Library::refresh()`.
    pub changed: bool,
    pub started_ms: i64,
    pub finished_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncStatus {
    pub remote: String,
    pub last_sync_ms: i64,
    pub tracked_files: u32,
    pub pending_uploads: u32,
    pub pending_downloads: u32,
    /// Remote files that exist only on the remote (lazy mode).
    pub not_downloaded: u32,
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Synced {
    remote: RemoteFile,
    local_size: u64,
    local_mtime: i64,
    /// False for files deliberately not downloaded (lazy).
    local: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct SyncState {
    version: u32,
    cursor: Option<String>,
    last_sync_ms: i64,
    remote: BTreeMap<String, RemoteFile>,
    synced: BTreeMap<String, Synced>,
    /// The remote folder `synced` describes (`Listing::root`). Missing in state files from older
    /// versions: the folder of their next sync is taken as the one they synced with.
    #[serde(default)]
    remote_root: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    OwnLog,
    OwnPositions,
    ForeignLog,
    ForeignPositions,
    /// On a bridge: the positions file of a device on the bridge's own side (a Mac or iPhone on
    /// iCloud), written only by that device. Published to the remote, never written here.
    PublishPositions,
    Paper,
    Shared,
}

impl Kind {
    fn order(self) -> u8 {
        match self {
            Kind::Paper => 0,
            Kind::OwnPositions | Kind::ForeignPositions | Kind::PublishPositions => 1,
            Kind::Shared => 2,
            Kind::OwnLog | Kind::ForeignLog => 3,
        }
    }
    fn foreign(self) -> bool {
        matches!(self, Kind::ForeignLog | Kind::ForeignPositions)
    }
}

pub struct Syncer {
    root: PathBuf,
    device: String,
    remote: Box<dyn RemoteStore>,
    opts: SyncOptions,
    state: Mutex<SyncState>,
    /// (done, total) of the current sync's transfers, put in front of progress lines.
    step: Mutex<(usize, usize)>,
    /// A first sync's line, "Getting your library (412 papers)…", said instead of each transfer
    /// (with how far it is, in percent): the papers are what the user knows, not the files.
    heading: Mutex<Option<String>>,
}

fn heavy(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or("");
    [FileKind::Pdf, FileKind::Epub, FileKind::Audio].iter().any(|k| k.file_name() == name)
}

/// What a first sync says while it works: getting the library (mostly downloads) or putting it
/// into the remote (mostly uploads), with the number of papers it touches.
/// `papers`: how many paper folders the library has, here or on the remote (those left on the
/// remote by a lazy sync included).
fn first_sync_heading(plan: &[(String, Decision)], papers: usize) -> Option<String> {
    let down = plan.iter().filter(|(_, d)| matches!(d, Decision::Download)).count();
    let up = plan.iter().filter(|(_, d)| matches!(d, Decision::Upload)).count();
    if plan.len() < 2 {
        return None;
    }
    let n = match papers {
        0 => String::new(),
        1 => " (1 paper)".to_string(),
        n => format!(" ({n} papers)"),
    };
    Some(if up > down { format!("Uploading your library{n}…") } else { format!("Getting your library{n}…") })
}

#[derive(Default)]
struct LocalScan {
    /// path -> (size, mtime)
    files: BTreeMap<String, (u64, i64)>,
    /// Paths that are here only as iCloud placeholders: present, contents unknown.
    placeholders: BTreeSet<String>,
}

enum Decision {
    Nothing,
    Upload,
    Download,
    DeleteLocal,
    DeleteRemote,
    /// Both sides already identical: just remember it.
    Adopt,
    Conflict { remote_wins: bool },
    MergeLog,
    MergePositions,
    Forget,
}

impl Syncer {
    /// `root`: the working folder (what `Library::open` gets). `device`: this device's id, the same
    /// one the Library uses, which decides which `ops/` and `positions/` files are ours.
    pub fn new(root: impl Into<PathBuf>, device: impl Into<String>, remote: Box<dyn RemoteStore>, opts: SyncOptions) -> Result<Syncer> {
        let device = device.into();
        if device.is_empty() || device.contains('/') || device.starts_with('.') {
            return Err(CoreError::Invalid("invalid device id".into()));
        }
        let state = match fs::read_to_string(&opts.state_path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => SyncState::default(),
        };
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Syncer { root, device, remote, opts, state: Mutex::new(state), step: Mutex::new((0, 0)), heading: Mutex::new(None) })
    }

    fn classify(&self, path: &str) -> Option<Kind> {
        let parts: Vec<&str> = path.split('/').collect();
        // (a name from the remote with another platform's separator or a drive letter, "..\\x",
        // "C:x", would climb out of the library on Windows)
        if parts.iter().any(|p| !crate::store::is_plain_name(p)) {
            return None;
        }
        match parts.as_slice() {
            // a bridge treats every device's log and positions as its own: merged and passed on both ways
            ["ops", n] => n.strip_suffix(".jsonl").map(|d| {
                if d == self.device || self.opts.bridge || self.opts.also_own.iter().any(|o| o == d) { Kind::OwnLog } else { Kind::ForeignLog }
            }),
            // (not iCloud's conflict copies, "ios-1234 2.json")
            ["positions", n] if n.contains(' ') => None,
            ["positions", n] => n.strip_suffix(".json").map(|d| {
                if self.opts.bridge {
                    // the Mac's and iPhone's files are theirs alone: passed on to the remote, never
                    // rewritten in iCloud (where a stale copy would clobber the device's newer one);
                    // the remote devices' files (Android, desktop) are mirrored into iCloud
                    if d == self.device || d.starts_with("mac-") || d.starts_with("ios-") { Kind::PublishPositions } else { Kind::ForeignPositions }
                } else if d == self.device {
                    Kind::OwnPositions
                } else {
                    Kind::ForeignPositions
                }
            }),
            ["papers", id, _] if crate::store::is_paper_id(id) => Some(Kind::Paper),
            [n] if n.ends_with(".json") => Some(Kind::Shared),
            _ => None,
        }
    }

    fn abs(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.root.clone(), |p, c| p.join(c))
    }

    /// Whether a folder on the way to `rel` here is a link to somewhere else (a paper's folder
    /// made a link): nothing is written or deleted through it.
    fn through_link(&self, rel: &str) -> bool {
        let parts: Vec<&str> = rel.split('/').collect();
        let mut p = self.root.clone();
        parts[..parts.len().saturating_sub(1)].iter().any(|c| {
            p.push(c);
            fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink())
        })
    }

    /// A progress line, "312 of 2676 · upload papers/…" while a sync works through its plan; a
    /// first sync's "Getting your library (412 papers)… 12%".
    fn say(&self, s: &str) {
        if let Some(f) = &self.opts.progress {
            let (done, total) = *self.step.lock().unwrap();
            if let (Some(h), true) = (self.heading.lock().unwrap().as_ref(), total > 1) {
                f(&format!("{h} {}%", done * 100 / total))
            } else if total > 1 {
                f(&format!("{} of {total} · {s}", (done + 1).min(total)))
            } else {
                f(s)
            }
        }
    }

    fn save_state(&self, st: &SyncState) -> Result<()> {
        let json = serde_json::to_vec(st).map_err(|e| CoreError::Invalid(e.to_string()))?;
        write_atomic(&self.opts.state_path, &json)
    }

    /// The library's files here. Any folder, entry or file that can't be read (other than one
    /// that is gone) is an error: a file left out would be taken for one deleted here.
    fn scan_local(&self) -> Result<LocalScan> {
        let mut out = LocalScan::default();
        let fail = |p: &Path, e: std::io::Error| CoreError::Io(format!("can't read {}: {e}", p.display()));
        let read_dir = |dir: &Path| match fs::read_dir(dir) {
            Ok(rd) => Ok(Some(rd)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(fail(dir, e)),
        };
        let mut visit = |dir: PathBuf, prefix: String| -> Result<()> {
            let Some(rd) = read_dir(&dir)? else { return Ok(()) };
            for e in rd {
                let e = e.map_err(|e| fail(&dir, e))?;
                let name = e.file_name().to_string_lossy().to_string();
                let rel = |n: &str| if prefix.is_empty() { n.to_string() } else { format!("{prefix}/{n}") };
                // iCloud's stand-in for a file not downloaded to this Mac (".paper.pdf.icloud")
                if let Some(real) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) {
                    if self.classify(&rel(real)).is_some() {
                        out.placeholders.insert(rel(real));
                    }
                    continue;
                }
                let rel = rel(&name);
                if self.classify(&rel).is_some() {
                    if let Some(sig) = file_sig_checked(&e.path()).map_err(|err| fail(&e.path(), err))? {
                        out.files.insert(rel, sig);
                    }
                }
            }
            Ok(())
        };
        visit(self.root.clone(), String::new())?;
        visit(self.root.join("ops"), "ops".into())?;
        visit(self.root.join("positions"), "positions".into())?;
        let papers = self.root.join("papers");
        if let Some(rd) = read_dir(&papers)? {
            for e in rd {
                let e = e.map_err(|e| fail(&papers, e))?;
                // a paper's folder that is a link to somewhere else: neither its files (not the
                // library's) are uploaded nor, by leaving it out, deleted from the remote
                let is_dir = match fs::symlink_metadata(e.path()) {
                    Ok(m) if m.file_type().is_symlink() => {
                        return Err(fail(&e.path(), std::io::Error::other("a link to somewhere else, not a paper's folder (move it out of the library)")))
                    }
                    Ok(m) => m.is_dir(),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                    Err(err) => return Err(fail(&e.path(), err)),
                };
                if is_dir {
                    let id = e.file_name().to_string_lossy().to_string();
                    visit(e.path(), format!("papers/{id}"))?;
                }
            }
        }
        Ok(out)
    }

    /// Offline summary (no network): what the next sync would transfer.
    pub fn status(&self) -> SyncStatus {
        let st = self.state.lock().unwrap();
        let local = self.scan_local().map(|l| l.files).unwrap_or_default();
        let mut s = SyncStatus { remote: self.remote.describe(), last_sync_ms: st.last_sync_ms, tracked_files: st.synced.len() as u32, ..Default::default() };
        for (p, sig) in &local {
            let k = self.classify(p).unwrap();
            if k.foreign() {
                continue;
            }
            match st.synced.get(p) {
                Some(e) if (e.local_size, e.local_mtime) == *sig => {}
                _ => s.pending_uploads += 1,
            }
        }
        for (p, r) in &st.remote {
            match st.synced.get(p) {
                Some(e) if !e.local => s.not_downloaded += 1,
                Some(e) if !e.remote.differs_from(r) => {}
                None if self.opts.lazy && heavy(p) && !local.contains_key(p) => s.not_downloaded += 1,
                _ => s.pending_downloads += 1,
            }
        }
        s
    }

    /// Runs one sync. Errors on single files go into the report and do not stop the run; the
    /// result is `Err` only if the remote cannot be listed or the state cannot be saved.
    pub fn sync_now(&self) -> Result<SyncReport> {
        let mut st = self.state.lock().unwrap();
        let mut rep = SyncReport { started_ms: now_ms(), ..Default::default() };

        // 0. what is here (an unreadable folder fails the sync: its files would look deleted)
        let LocalScan { files: local, placeholders } = self.scan_local()?;

        // 1. what is on the remote now
        let mut listing = self.remote.list(st.cursor.as_deref())?;
        let other_folder = match (st.remote_root.as_deref(), listing.root.as_deref()) {
            (Some(old), Some(new)) => old != new && listing.replaces_root.as_deref() != Some(old),
            _ => false,
        };
        if other_folder {
            // another folder (picked in Drive, another account): what was synced with the old one
            // says nothing about this one, so this run is a first sync (nothing deleted either way,
            // files changed on both sides kept as conflict copies)
            st.synced.clear();
            st.remote.clear();
            st.cursor = None;
            if !listing.full {
                listing = self.remote.list(None)?;
            }
        }
        if listing.root.is_some() {
            st.remote_root = listing.root.clone();
        }
        let mut dup_notes = Vec::new();
        if listing.full {
            if listing.files.is_empty() && !st.synced.is_empty() {
                return Err(CoreError::Invalid("the remote folder looks empty although files were synced before; refusing to continue (wrong folder or account? Lunta sees only the files it put into Google Drive itself: files added by other apps, such as Google Drive for desktop, are not visible to it)".into()));
            }
            st.remote.clear();
        } else {
            // removed ids, plus files that came back under a new path (renamed on the remote)
            let mut gone: BTreeSet<&str> = listing.removed_ids.iter().map(|s| s.as_str()).collect();
            let moved: BTreeMap<&str, &str> = listing.files.iter().map(|f| (f.id.as_str(), f.path.as_str())).collect();
            gone.extend(moved.keys().copied());
            st.remote.retain(|path, f| !gone.contains(f.id.as_str()) || moved.get(f.id.as_str()) == Some(&path.as_str()));
        }
        for f in listing.files {
            if self.classify(&f.path).is_none() {
                continue;
            }
            if let Some(old) = st.remote.get(&f.path) {
                if old.id != f.id {
                    dup_notes.push(format!("{}: two files with this name on the remote; using the newer", f.path));
                    if old.modified_ms >= f.modified_ms {
                        continue;
                    }
                }
            }
            st.remote.insert(f.path.clone(), f);
        }
        st.cursor = listing.cursor;
        rep.errors.extend(dup_notes);
        rep.notices.extend(listing.notices);

        // 2. decide per path
        let first = st.synced.is_empty();
        let mut paths: BTreeSet<String> = local.keys().cloned().collect();
        paths.extend(st.remote.keys().cloned());
        paths.extend(st.synced.keys().filter(|p| self.classify(p).is_some()).cloned());
        // a bridge sends the big paper files (PDF, EPUB, narration) last, after the op logs: the other
        // side then sees the whole library within minutes and fetches those files when they are opened
        // (a lazy reader, like the Android app, shows a not-yet-uploaded file as not available)
        let mut order: Vec<(u8, String)> = paths
            .into_iter()
            .map(|p| {
                let k = self.classify(&p).unwrap();
                (if self.opts.bridge && k == Kind::Paper && heavy(&p) { 4 } else { k.order() }, p)
            })
            .collect();
        order.sort();
        let papers = order.iter().filter_map(|(_, p)| p.strip_prefix("papers/").and_then(|r| r.split('/').next())).collect::<BTreeSet<_>>().len();

        let mut plan: Vec<(String, Decision)> = Vec::new();
        for (_, p) in order {
            if !local.contains_key(&p) && placeholders.contains(&p) {
                continue; // in iCloud but not downloaded to this Mac: neither deleted nor to be replaced
            }
            match self.decide(&mut st, &p, local.get(&p).copied(), &mut rep) {
                Ok(Decision::Nothing) => {}
                Ok(d) => plan.push((p, d)),
                Err(e) => rep.errors.push(format!("{p}: {e}")),
            }
        }

        // mass-deletion guard
        let dels = plan.iter().filter(|(_, d)| matches!(d, Decision::DeleteLocal | Decision::DeleteRemote)).count();
        let limit = (st.synced.len() / 2).max(10);
        if dels > limit {
            rep.errors.push(format!("{dels} deletions would be applied at once; skipped as a precaution (working folder or remote wiped?)"));
            plan.retain(|(_, d)| !matches!(d, Decision::DeleteLocal | Decision::DeleteRemote));
        }

        // 3. act
        *self.heading.lock().unwrap() = if first { first_sync_heading(&plan, papers) } else { None };
        let mut since_save = 0;
        let total = plan.len();
        for (i, (p, d)) in plan.into_iter().enumerate() {
            *self.step.lock().unwrap() = (i, total);
            if let Err(e) = self.act(&mut st, &p, d, &mut rep) {
                rep.errors.push(format!("{p}: {e}"));
            }
            since_save += 1;
            if since_save >= 25 {
                self.save_state(&st)?;
                since_save = 0;
            }
        }
        if rep.errors.iter().all(|e| !e.contains("looks empty")) {
            st.last_sync_ms = now_ms();
        }
        rep.finished_ms = now_ms();
        self.save_state(&st)?;
        *self.step.lock().unwrap() = (0, 0);
        *self.heading.lock().unwrap() = None;
        Ok(rep)
    }

    fn local_changed(&self, p: &str, s: &mut Synced, l: (u64, i64)) -> bool {
        if (s.local_size, s.local_mtime) == l {
            return false;
        }
        // touched or edited? compare content with the version we last synced
        if let Some(md5) = &s.remote.md5 {
            if l.0 == s.remote.size && md5_file(&self.abs(p)).ok().as_ref() == Some(md5) {
                s.local_size = l.0;
                s.local_mtime = l.1;
                return false;
            }
        }
        true
    }

    fn decide(&self, st: &mut SyncState, p: &str, l: Option<(u64, i64)>, rep: &mut SyncReport) -> Result<Decision> {
        let kind = self.classify(p).unwrap();
        let r = st.remote.get(p).cloned();
        let mut s = st.synced.get(p).cloned();
        let d = self.decide_inner(kind, p, l, r.as_ref(), s.as_mut(), rep)?;
        if let Some(s) = s {
            st.synced.insert(p.to_string(), s); // may carry a refreshed local signature
        }
        Ok(d)
    }

    fn decide_inner(&self, kind: Kind, p: &str, l: Option<(u64, i64)>, r: Option<&RemoteFile>, s: Option<&mut Synced>, rep: &mut SyncReport) -> Result<Decision> {
        let lazy_skip = self.opts.lazy && kind == Kind::Paper && heavy(p);
        if kind == Kind::PublishPositions {
            return Ok(match (l, r, s) {
                // not here (or only an iCloud placeholder): leave it, and the remote copy, alone
                (None, _, _) => Decision::Nothing,
                (Some(_), None, _) => Decision::Upload,
                (Some(l), Some(r), None) => {
                    let same = r.md5.is_some() && l.0 == r.size && md5_file(&self.abs(p)).ok() == r.md5;
                    if same { Decision::Adopt } else { Decision::Upload }
                }
                (Some(l), Some(r), Some(s)) => {
                    if self.local_changed(p, s, l) || r.differs_from(&s.remote) { Decision::Upload } else { Decision::Nothing }
                }
            });
        }
        Ok(match (l, r, s) {
            (None, None, None) => Decision::Nothing,
            (None, None, Some(_)) => Decision::Forget,
            // ---- only here
            (Some(_), None, None) => {
                if kind.foreign() {
                    Decision::Nothing // never publish another device's log
                } else {
                    Decision::Upload
                }
            }
            (Some(l), None, Some(s)) => {
                if kind.foreign() {
                    Decision::Forget
                } else if matches!(kind, Kind::OwnLog | Kind::OwnPositions) || self.local_changed(p, s, l) {
                    Decision::Upload // our own files are restored; an edit beats a remote delete
                } else {
                    Decision::DeleteLocal
                }
            }
            // ---- only on the remote
            (None, Some(_), None) => {
                if lazy_skip {
                    rep.skipped_lazy += 1;
                    Decision::Nothing
                } else {
                    Decision::Download
                }
            }
            (None, Some(r), Some(s)) => {
                if !s.local {
                    if lazy_skip {
                        Decision::Nothing
                    } else {
                        Decision::Download
                    }
                } else if kind.foreign() || matches!(kind, Kind::OwnLog | Kind::OwnPositions) || r.differs_from(&s.remote) {
                    Decision::Download // restore, or the remote changed after we last saw it
                } else {
                    Decision::DeleteRemote // deleted here
                }
            }
            // ---- on both
            (Some(l), Some(r), None) => {
                let same = r.md5.is_some() && l.0 == r.size && md5_file(&self.abs(p)).ok() == r.md5;
                if same {
                    Decision::Adopt
                } else {
                    match kind {
                        Kind::ForeignLog | Kind::ForeignPositions => Decision::Download,
                        Kind::OwnLog => Decision::MergeLog,
                        Kind::OwnPositions => Decision::MergePositions,
                        _ => Decision::Conflict { remote_wins: r.modified_ms >= l.1 },
                    }
                }
            }
            (Some(l), Some(r), Some(s)) => {
                let rchg = r.differs_from(&s.remote);
                match kind {
                    Kind::ForeignLog | Kind::ForeignPositions => {
                        // the local copy of another device's file only ever mirrors the remote
                        if rchg || !s.local || self.local_changed(p, s, l) {
                            Decision::Download
                        } else {
                            Decision::Nothing
                        }
                    }
                    Kind::OwnLog | Kind::OwnPositions => {
                        let lchg = self.local_changed(p, s, l);
                        match (lchg, rchg) {
                            (false, false) => Decision::Nothing,
                            (true, false) => Decision::Upload,
                            _ => {
                                if kind == Kind::OwnLog {
                                    Decision::MergeLog
                                } else {
                                    Decision::MergePositions
                                }
                            }
                        }
                    }
                    _ => {
                        let lchg = self.local_changed(p, s, l);
                        match (lchg, rchg) {
                            (false, false) => Decision::Nothing,
                            (true, false) => Decision::Upload,
                            (false, true) => Decision::Download,
                            (true, true) => {
                                if r.md5.is_some() && md5_file(&self.abs(p)).ok() == r.md5 {
                                    Decision::Adopt
                                } else {
                                    Decision::Conflict { remote_wins: r.modified_ms >= l.1 }
                                }
                            }
                        }
                    }
                }
            }
        })
    }

    fn act(&self, st: &mut SyncState, p: &str, d: Decision, rep: &mut SyncReport) -> Result<()> {
        match d {
            Decision::Nothing => {}
            Decision::Forget => {
                st.synced.remove(p);
            }
            Decision::Adopt => {
                let r = st.remote[p].clone();
                self.record(st, p, r, true);
            }
            Decision::Upload => self.upload(st, p, rep)?,
            Decision::Download => self.download(st, p, rep)?,
            Decision::DeleteLocal => {
                self.say(&format!("delete local {p}"));
                if self.through_link(p) {
                    return Err(CoreError::Invalid(format!("{p}: its folder here is a link to somewhere else; not deleted")));
                }
                let _ = fs::remove_file(self.abs(p));
                if let Some(dir) = self.abs(p).parent() {
                    let _ = fs::remove_dir(dir); // only if now empty
                }
                st.synced.remove(p);
                rep.deleted_local += 1;
                rep.changed = true;
            }
            Decision::DeleteRemote => {
                self.say(&format!("delete remote {p}"));
                if let Some(r) = st.remote.get(p).cloned() {
                    self.remote.delete(&r)?;
                }
                st.remote.remove(p);
                st.synced.remove(p);
                rep.deleted_remote += 1;
            }
            Decision::Conflict { remote_wins } => {
                rep.conflicts.push(p.to_string());
                if remote_wins {
                    // no copy kept, no download: this device's version is not replaced
                    self.keep_conflict_copy(p)?;
                    self.download(st, p, rep)?;
                } else {
                    self.upload(st, p, rep)?;
                }
            }
            Decision::MergeLog => self.merge_log(st, p, rep)?,
            Decision::MergePositions => self.merge_positions(st, p, rep)?,
        }
        Ok(())
    }

    fn keep_conflict_copy(&self, p: &str) -> Result<()> {
        let dir = self.root.join(".lunta-sync").join("conflicts");
        let res = fs::create_dir_all(&dir).and_then(|_| fs::copy(self.abs(p), dir.join(format!("{}-{}", now_ms(), p.replace('/', "_")))));
        res.map(|_| ()).map_err(|e| CoreError::Io(format!("couldn't keep this device's version aside, so the newer one from the remote was not put in its place: {e}")))
    }

    /// Remembers that local and `r` are the same now.
    fn record(&self, st: &mut SyncState, p: &str, r: RemoteFile, local_present: bool) {
        let (size, mtime) = if local_present { file_sig(&self.abs(p)).unwrap_or((0, 0)) } else { (0, 0) };
        st.remote.insert(p.to_string(), r.clone());
        st.synced.insert(p.to_string(), Synced { remote: r, local_size: size, local_mtime: mtime, local: local_present });
    }

    fn upload(&self, st: &mut SyncState, p: &str, rep: &mut SyncReport) -> Result<()> {
        let abs = self.abs(p);
        let sig = file_sig(&abs).ok_or_else(|| CoreError::NotFound(p.into()))?;
        self.say(&format!("upload {p}"));
        let existing = st.remote.get(p).cloned();
        let up = self.remote.upload(p, &abs, sig.1, existing.as_ref())?;
        // signature taken *before* the upload: a log appended meanwhile is picked up next time
        st.remote.insert(p.to_string(), up.clone());
        st.synced.insert(p.to_string(), Synced { remote: up, local_size: sig.0, local_mtime: sig.1, local: true });
        rep.uploaded += 1;
        Ok(())
    }

    /// Downloads `p` next to its destination and renames it into place.
    fn fetch_to(&self, r: &RemoteFile, tmp_name: &str) -> Result<PathBuf> {
        if self.through_link(&r.path) {
            return Err(CoreError::Invalid(format!("{}: its folder here is a link to somewhere else; not written", r.path)));
        }
        let dest = self.abs(&r.path);
        let tmp = dest.with_file_name(format!(".{tmp_name}.part-{}", self.device));
        if let Some(d) = dest.parent() {
            fs::create_dir_all(d)?;
        }
        let res = (|| {
            self.remote.download(r, &tmp)?;
            let got = fs::metadata(&tmp)?.len();
            if got != r.size {
                return Err(CoreError::Network(format!("{}: got {got} bytes, expected {}", r.path, r.size)));
            }
            if let Some(m) = &r.md5 {
                if &md5_file(&tmp)? != m {
                    return Err(CoreError::Network(format!("{}: checksum mismatch", r.path)));
                }
            }
            Ok(())
        })();
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(tmp)
    }

    fn download(&self, st: &mut SyncState, p: &str, rep: &mut SyncReport) -> Result<()> {
        let r = st.remote.get(p).cloned().ok_or_else(|| CoreError::NotFound(p.into()))?;
        self.say(&format!("download {p}"));
        let name = p.rsplit('/').next().unwrap_or(p);
        let tmp = self.fetch_to(&r, name)?;
        set_mtime(&tmp, r.modified_ms);
        fs::rename(&tmp, self.abs(p))?;
        self.record(st, p, r, true);
        rep.downloaded += 1;
        rep.changed = true;
        Ok(())
    }

    fn merge_log(&self, st: &mut SyncState, p: &str, rep: &mut SyncReport) -> Result<()> {
        let r = st.remote.get(p).cloned().ok_or_else(|| CoreError::NotFound(p.into()))?;
        let name = p.rsplit('/').next().unwrap_or(p);
        let tmp = self.fetch_to(&r, name)?;
        let remote_text = fs::read_to_string(&tmp);
        let _ = fs::remove_file(&tmp);
        let remote_text = remote_text?;
        let abs = self.abs(p);
        let local_text = fs::read_to_string(&abs)?;
        let have: BTreeSet<&str> = local_text.lines().collect();
        let missing: Vec<&str> = remote_text.lines().filter(|l| !l.trim().is_empty() && !have.contains(l)).collect();
        if !missing.is_empty() {
            // the remote has lines this install lost (reinstalled with the same device id, restored
            // backup): add them back, never drop anything. Appended in one write, as the Library
            // appends, not by rewriting the file: a line the Library appends meanwhile is kept.
            let mut add = String::new();
            if !local_text.is_empty() && !local_text.ends_with('\n') {
                add.push('\n');
            }
            for l in &missing {
                add.push_str(l);
                add.push('\n');
            }
            fs::OpenOptions::new().append(true).open(&abs)?.write_all(add.as_bytes())?;
            rep.changed = true;
            if !self.opts.bridge {
                rep.conflicts.push(format!("{p} (merged)")); // for a bridge, new remote lines are the normal case
            }
        }
        if md5_file(&abs)?.as_str() == r.md5.as_deref().unwrap_or("") {
            self.record(st, p, r, true);
            Ok(())
        } else {
            self.upload(st, p, rep)
        }
    }

    fn merge_positions(&self, st: &mut SyncState, p: &str, rep: &mut SyncReport) -> Result<()> {
        let r = st.remote.get(p).cloned().ok_or_else(|| CoreError::NotFound(p.into()))?;
        let tmp = self.fetch_to(&r, "positions")?;
        let remote_text = fs::read_to_string(&tmp);
        let _ = fs::remove_file(&tmp);
        let abs = self.abs(p);
        let parse = |t: &str| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(t).ok();
        let at = |v: &serde_json::Value| v.get("at").and_then(|a| a.as_f64()).unwrap_or(0.0);
        let mut merged = parse(&fs::read_to_string(&abs)?).unwrap_or_default();
        if let Some(remote) = parse(&remote_text?) {
            for (k, v) in remote {
                if merged.get(&k).is_none_or(|m| at(&v) > at(m)) {
                    merged.insert(k, v);
                }
            }
        }
        let out = serde_json::to_vec(&merged).unwrap();
        if fs::read(&abs)? != out {
            write_atomic(&abs, &out)?;
            rep.changed = true;
            rep.conflicts.push(format!("{p} (merged)"));
        }
        self.upload(st, p, rep)
    }

    // ---- on-demand access (lazy mode, Android opening a paper) ----

    /// Remote files of one paper, as of the last sync: (file name, size, present locally).
    pub fn paper_files(&self, paper_id: &str) -> Vec<(String, u64, bool)> {
        let st = self.state.lock().unwrap();
        let prefix = format!("papers/{paper_id}/");
        st.remote
            .iter()
            .filter(|(p, _)| p.starts_with(&prefix))
            .map(|(p, r)| (p[prefix.len()..].to_string(), r.size, self.abs(p).exists()))
            .collect()
    }

    /// Every paper file on the remote as of the last sync, for a library synced on demand:
    /// (library-relative path, size, present locally). Offline; give the paths that are not here
    /// to `Library::set_remote_files`.
    pub fn remote_paper_files(&self) -> Vec<(String, u64, bool)> {
        let st = self.state.lock().unwrap();
        st.remote
            .iter()
            .filter(|(p, _)| self.classify(p) == Some(Kind::Paper))
            .map(|(p, r)| (p.clone(), r.size, self.abs(p).exists()))
            .collect()
    }

    /// "Remove Download": frees space by deleting this device's copies of a paper's big files
    /// (PDF, EPUB, narration) that are safely on the remote, remembering them as not downloaded
    /// (lazy mode), so later syncs leave them alone: not a deletion to pass on, not something to
    /// download again until fetched. A copy with changes the remote doesn't have yet is kept.
    /// Only in lazy mode (otherwise the next sync would download them again).
    /// Returns (removed, kept, bytes freed).
    pub fn remove_download(&self, paper_id: &str) -> Result<(u32, u32, u64)> {
        if !crate::store::is_paper_id(paper_id) {
            return Err(CoreError::Invalid("bad paper id".into()));
        }
        if !self.opts.lazy {
            return Err(CoreError::Invalid("this library downloads every file; removing a download is only for a library synced on demand".into()));
        }
        let mut st = self.state.lock().unwrap();
        let prefix = format!("papers/{paper_id}/");
        let here: Vec<String> = st.remote.keys().filter(|p| p.starts_with(&prefix) && heavy(p)).cloned().collect();
        let (mut removed, mut kept, mut bytes) = (0, 0, 0);
        for p in here {
            let abs = self.abs(&p);
            let Some(l) = file_sig(&abs) else { continue };
            let r = st.remote[&p].clone();
            let safe = match st.synced.get(&p).cloned() {
                // synced before and not changed here since (a newer remote version is fine: it wins anyway)
                Some(mut s) if s.local => !self.local_changed(&p, &mut s, l),
                // never recorded as here (or recorded as not downloaded): only if it is the remote's copy
                _ => r.md5.is_some() && l.0 == r.size && md5_file(&abs).ok() == r.md5,
            };
            if !safe {
                kept += 1;
                continue;
            }
            fs::remove_file(&abs)?;
            st.synced.insert(p.clone(), Synced { remote: r, local_size: 0, local_mtime: 0, local: false });
            removed += 1;
            bytes += l.0;
        }
        if removed > 0 {
            self.save_state(&st)?;
        }
        Ok((removed, kept, bytes))
    }

    /// Downloads one file by its library-relative path (`papers/<id>/paper.pdf`) if it is not
    /// here yet (or is older than the remote). Returns the local path.
    pub fn fetch_file(&self, rel: &str) -> Result<PathBuf> {
        if self.classify(rel) != Some(Kind::Paper) {
            return Err(CoreError::Invalid(format!("not a paper file: {rel}")));
        }
        let mut st = self.state.lock().unwrap();
        let r = st.remote.get(rel).cloned().ok_or_else(|| CoreError::NotFound(format!("{rel} is not on the remote (sync first?)")))?;
        let abs = self.abs(rel);
        let up_to_date = abs.exists() && st.synced.get(rel).is_some_and(|s| s.local && !s.remote.differs_from(&r));
        // a copy here that isn't the one last synced (Replace PDF on a file that was only in the
        // remote, or an edit not uploaded yet): never overwritten here, the next sync decides
        // (upload, or a conflict where the newer copy wins)
        if !up_to_date && abs.exists() {
            if let Some(l) = file_sig(&abs) {
                let changed_here = match st.synced.get(rel).cloned() {
                    Some(mut s) if s.local => self.local_changed(rel, &mut s, l),
                    // never recorded as here (or recorded as not downloaded): unless it is the remote's copy
                    _ => !(r.md5.is_some() && l.0 == r.size && md5_file(&abs).ok() == r.md5),
                };
                if changed_here {
                    return Ok(abs);
                }
            }
        }
        if !up_to_date {
            let mut rep = SyncReport::default();
            self.download(&mut st, rel, &mut rep)?;
            self.save_state(&st)?;
        }
        Ok(abs)
    }

    /// Makes sure the given kinds of a paper are on this device (all remote files if `kinds` is
    /// empty). Returns how many files were downloaded.
    pub fn fetch_paper(&self, paper_id: &str, kinds: &[FileKind]) -> Result<u32> {
        if !crate::store::is_paper_id(paper_id) {
            return Err(CoreError::Invalid("bad paper id".into()));
        }
        let want: Vec<String> = self
            .paper_files(paper_id)
            .into_iter()
            .filter(|(name, _, _)| kinds.is_empty() || kinds.iter().any(|k| k.file_name() == name))
            .map(|(name, _, _)| format!("papers/{paper_id}/{name}"))
            .collect();
        let mut n = 0;
        for rel in want {
            let had = self.abs(&rel).exists();
            let before = self.state.lock().unwrap().synced.get(&rel).map(|s| s.remote.clone());
            self.fetch_file(&rel)?;
            let after = self.state.lock().unwrap().synced.get(&rel).map(|s| s.remote.clone());
            if !had || before != after {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Forgets the sync bookkeeping (next sync re-compares everything; nothing is deleted).
    pub fn reset_state(&self) -> Result<()> {
        let mut st = self.state.lock().unwrap();
        *st = SyncState::default();
        self.save_state(&st)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}
