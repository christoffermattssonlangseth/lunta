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
    /// Deletes a paper for good. `trashed_at` (1.4.4 on; Delete Now in Recently Deleted): the
    /// time of the `SetTrashed` that moved it there, as this device saw it; then it is deleted
    /// only if, with every log read, it is still there from that time. A put-back on another
    /// device this one hadn't seen yet wins, whatever order the ops are replayed in (the put-back
    /// may have a later time than the delete). Without it (older versions, and papers deleted
    /// from the library itself), it is deleted. Older versions ignore the field and delete.
    DeletePaper {
        paper: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trashed_at: Option<i64>,
    },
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
    /// An agent asks for a new reading view (Some, empty if no reason was given).
    /// None completes or cancels only this request, even if a newer one has synced since.
    SetReadingViewRemake { paper: String, request: String, reason: Option<String> },
    /// Moves a paper to Recently Deleted (`trashed`) or back from it. Nothing else changes: its
    /// files stay in its folder and its highlights, notes, tags and folders in the logs, so
    /// putting it back is this op again. When it was moved there is the op's time; the latest
    /// wins. Older versions skip this op (they show the paper as before); deleting it for good
    /// is `DeletePaper`, which they know.
    SetTrashed { paper: String, trashed: bool },
    /// Spaced review of a highlight (`review`): when it is shown again, how often it was kept,
    /// or that the reader is done with it. The latest wins; a state with nothing in it (never
    /// kept, not done) puts the highlight back among those never reviewed. Older versions skip
    /// this op.
    SetReview { paper: String, annotation: String, state: crate::review::ReviewState },
    /// Links two highlights (`links::FindingLink`: disagrees with, agrees with, extends, and a
    /// note); the latest for its id wins. Older versions skip this op.
    LinkUpsert { link: crate::links::FindingLink },
    /// Removes a link. Older versions skip this op.
    LinkDelete { id: String },
    /// Agent changes the user undid (`agent_changes`): the ids ("<device>@<at>.<n>") of changes in
    /// an agent's log that the ops written just before this one put back. Changes nothing itself;
    /// it is how every device lists those changes as undone. Older versions skip this op.
    AgentUndone { changes: Vec<String> },
    /// The software versions kept with a paper (`software::SoftwareVersion`: name, version, DOI,
    /// the day it was used…), each citable next to it. Empty: none. The latest wins; older
    /// versions skip this op.
    SetSoftware { paper: String, entries: Vec<crate::software::SoftwareVersion> },
    /// The researcher's contribution to a paper of theirs, for selected-publications lists
    /// ("I designed the study and wrote the first draft"; `selected`). Empty: none. The latest
    /// wins; older versions skip this op.
    SetContribution { paper: String, text: String },
    /// Marks of the paper's PDF (other apps' highlights and notes) imported as highlights
    /// (`pdfmarks`): each mark's key, the highlight it became and who made it. Added to those
    /// imported before; never offered again. Older versions skip this op.
    PdfMarksImported { paper: String, marks: Vec<crate::pdfmarks::ImportedMark> },
    /// Keep Away from AI (`keep`): a confidential paper, such as a manuscript under review. Agents
    /// (lunta-mcp, which opens the library with `Store::hide_from_ai`) never see it, and no AI
    /// model is given any of it. The latest wins. Older versions skip this op (they show
    /// the paper as before), which is why the agent server enforces it itself.
    SetKeepFromAi { paper: String, keep: bool },
    /// A paper added protected (Add Without Online Lookups): `AddPaper` with Keep Away from AI
    /// (`keep_from_ai`) and no online lookups (`no_lookups`: no update checks, recommendations,
    /// PDF searches, Connected Papers or detail lookups for it) in the same record, so no log,
    /// however much of it is written or synced, ever has the paper without its protection.
    /// Older versions skip the whole record (an unknown op), so they never show the paper, nor
    /// look anything up for it. A paper created so stays out of automatic citation keys
    /// (`State::assign_cite_keys`), so every other paper keeps the key it has on older devices.
    AddProtectedPaper { paper: String, meta: PaperMeta, keep_from_ai: bool, no_lookups: bool },
    /// The weekly check for retractions and published versions (`checks::updates`), which sends
    /// the library's DOIs to Crossref and others: on (`automatic`) or only when asked (Check Now).
    /// For the whole library, so every device agrees; never set: on. The latest wins. Older
    /// versions skip this op (they go on checking every week).
    SetUpdateChecks { automatic: bool },
    /// Highlights and notes merged into `paper` (`merge_papers`) under new ids: each (the
    /// other paper's highlight, its copy). Changes nothing itself; it is how the copy keeps who
    /// wrote the highlight (`annotation_authors`): one the user wrote stays the user's though
    /// an agent did the merge. Older versions skip this op.
    AnnotationsMerged { paper: String, copies: Vec<(String, String)> },
    /// When the paper was added, as the user sees and sorts it (Unix ms): the date added in the
    /// reference manager it was imported from (BibTeX `date-added`), or set by hand or an agent.
    /// The latest wins. Citation keys still go by the first `AddPaper` (`PaperState::added`), so
    /// they stay as older versions make them. Older versions skip this op (they show the day the
    /// paper came into Lunta).
    SetAdded { paper: String, added: i64 },
    /// A PDF an agent gave the paper (lunta-mcp's attach_pdf, `agent_pdf`), so that Agent Changes
    /// lists it and Undo can take it back, files not being in the logs: the file went in as
    /// papers/<id>/paper.pdf, `size` bytes with this `fingerprint` (`agent_pdf::fingerprint`),
    /// from a file called `name` (its name only, for showing). `replaced`: the PDF the paper had
    /// before, kept beside it in the paper's folder under a name of its own (it syncs like any
    /// paper file) until Undo puts it back. Changes nothing in the library's state itself.
    /// Older versions skip this op (they show the new PDF; the kept one is an extra file there).
    PdfAttached {
        paper: String,
        name: String,
        size: u64,
        fingerprint: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaced: Option<crate::agent_pdf::KeptPdf>,
    },
}

impl OpKind {
    /// The paper ids the op names (each one a folder name in papers/ somewhere).
    pub fn paper_ids(&self) -> Vec<&str> {
        use OpKind::*;
        match self {
            AddPaper { paper, .. }
            | SetMeta { paper, .. }
            | DeletePaper { paper, .. }
            | SetRead { paper, .. }
            | SetStarred { paper, .. }
            | SetMustRead { paper, .. }
            | SetCiteKey { paper, .. }
            | Tag { paper, .. }
            | Member { paper, .. }
            | AnnotationDelete { paper, .. }
            | SetUpdates { paper, .. }
            | SetBibFields { paper, .. }
            | SetAdding { paper, .. }
            | SetReadingViewRemake { paper, .. }
            | SetTrashed { paper, .. }
            | SetReview { paper, .. }
            | SetSoftware { paper, .. }
            | SetContribution { paper, .. }
            | PdfMarksImported { paper, .. }
            | SetKeepFromAi { paper, .. }
            | AddProtectedPaper { paper, .. }
            | AnnotationsMerged { paper, .. }
            | SetAdded { paper, .. }
            | PdfAttached { paper, .. } => vec![paper.as_str()],
            AnnotationUpsert { annotation } => vec![annotation.paper_id.as_str()],
            LinkUpsert { link } => vec![link.from_paper.as_str(), link.to_paper.as_str()],
            CollectionUpsert { .. } | CollectionDelete { .. } | CollectionBib { .. } | SetBibtexOptions { .. } | LinkDelete { .. } | AgentUndone { .. } | SetUpdateChecks { .. } => vec![],
        }
    }
}

/// Whether `id` can be a paper's id: a name Lunta could have made for a paper (a UUID; tests use
/// shorter ones), so one plain name for its folder in papers/: ASCII letters, digits, '-' and '_',
/// at most 128 of them, and not a name Windows keeps for a device ("CON", "NUL"…). Every id from
/// the logs (written by any device, synced from anywhere) and from the apps or an agent is checked
/// with this before it becomes a path: an op naming "../x" or "/Users/x" is skipped on replay
/// (and reported as a damaged record), never written, and no file is read, written or deleted for it.
pub fn is_paper_id(id: &str) -> bool {
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    let lower = id.to_ascii_lowercase();
    let device = DEVICES.contains(&lower.as_str())
        || (lower.len() == 4 && (lower.starts_with("com") || lower.starts_with("lpt")) && lower.as_bytes()[3].is_ascii_digit());
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && !device
}

/// Whether `name` is a plain file name in a paper's folder: not empty, not hidden (".…", which
/// also leaves out "." and ".."), no separators of any platform and no drive letter or NUL.
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':', '\0'])
}

/// Whether `rel` is a library-relative path into a paper's folder ("papers/<id>/paper.pdf",
/// "papers/<id>/figures/f1.png"): a valid id and plain names all the way.
pub fn is_paper_file_path(rel: &str) -> bool {
    let mut parts = rel.split('/');
    parts.next() == Some("papers") && parts.next().is_some_and(is_paper_id) && {
        let rest: Vec<&str> = parts.collect();
        !rest.is_empty() && rest.iter().all(|p| is_plain_name(p))
    }
}

/// Where `paper_dir` points for an id that is no paper's (or a paper folder that is a link to
/// somewhere else): a hidden name in papers/ that is never made, so nothing is found there and
/// nothing outside the library is touched.
const NO_PAPER: &str = ".no-such-paper";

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
    /// When it came into Lunta: the time of its first `AddPaper` (citation keys go by it).
    pub added: i64,
    /// The date added as set (`SetAdded`), shown and sorted by instead of `added`.
    pub added_set: Option<i64>,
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
    /// Id of the outstanding reading view request. Its reason stays in Agent Changes.
    pub reading_view_remake: Option<String>,
    /// In Recently Deleted since then (Unix ms): the time of its latest `SetTrashed`, if that
    /// one moved it there.
    pub trashed: Option<i64>,
    /// Keep Away from AI (`SetKeepFromAi`, `AddProtectedPaper`).
    pub keep_from_ai: bool,
    /// No online lookups for it (`AddProtectedPaper`).
    pub no_lookups: bool,
    /// Added protected (`AddProtectedPaper`): no automatic citation key (see `assign_cite_keys`).
    pub created_protected: bool,
}

impl PaperState {
    /// Kept away from AI or added without online lookups: never merged automatically with
    /// another paper, nor with one protected differently (`protection`).
    pub fn protected(&self) -> bool {
        self.keep_from_ai || self.no_lookups
    }

    /// (Keep Away from AI, no online lookups).
    pub fn protection(&self) -> (bool, bool) {
        (self.keep_from_ai, self.no_lookups)
    }

    /// The date added the user sees (Unix ms): as set (`SetAdded`), else when it came into Lunta.
    pub fn date_added(&self) -> i64 {
        self.added_set.unwrap_or(self.added)
    }
}

/// A paper in Recently Deleted (`State::trashed`), with what it had.
#[derive(Clone, Debug, Default)]
pub struct TrashedState {
    pub paper: PaperState,
    /// When it was moved there (Unix ms).
    pub at: i64,
    /// Its highlights and notes (id -> annotation).
    pub annotations: BTreeMap<String, Annotation>,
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
    /// The latest `SetUpdateChecks`, if any (None: the weekly check is on).
    pub update_checks: Option<bool>,
    /// Papers in Recently Deleted (`SetTrashed`), id -> what they had. They are not in `papers`
    /// (nor their annotations in `annotations`, nor their checks, BibTeX fields or citation
    /// keys), so every list, count, search, folder, export and lookup leaves them out.
    pub trashed: BTreeMap<String, TrashedState>,
    /// Annotation id -> (its paper, its spaced review state) (`SetReview`).
    pub reviews: BTreeMap<String, (String, crate::review::ReviewState)>,
    /// Links between highlights (`LinkUpsert`), id -> link; shown only while both highlights are
    /// in `annotations` (see `links`).
    pub links: BTreeMap<String, crate::links::FindingLink>,
    /// Paper id -> its software versions (`SetSoftware`).
    pub software: BTreeMap<String, Vec<crate::software::SoftwareVersion>>,
    /// Paper id -> the researcher's contribution statement (`SetContribution`).
    pub contributions: BTreeMap<String, String>,
    /// `DeletePaper`s of a paper in Recently Deleted from a time (paper, that time), decided once
    /// every op is applied (`finish`).
    delete_if_still_trashed: Vec<(String, i64)>,
    /// Paper id -> the marks of its PDF imported (`PdfMarksImported`), by their keys.
    pub pdf_marks: BTreeMap<String, BTreeMap<String, crate::pdfmarks::ImportedMark>>,
    /// Papers kept away from AI that this state leaves out (`Store::hide_from_ai`, the agent's
    /// view): not in `papers`, `trashed` or anything else but their citation keys. Id -> its
    /// details, kept only so an agent can't add the paper again (`Library::kept_from_ai_has`).
    pub hidden_from_ai: BTreeMap<String, PaperMeta>,
    /// Which reading of the logs this state is (`Store::catch_up`): 0 for one not made by a
    /// store, so it is never brought up to date by applying only the new ops to it.
    pub(crate) generation: u64,
}

impl State {
    /// A move (including Undo) must leave a path back to the top. Concurrent moves
    /// on different devices may already have left a cycle elsewhere in the tree.
    pub(crate) fn check_parent(&self, id: &str, parent: Option<&str>) -> Result<()> {
        let mut cur = parent;
        let mut seen = BTreeSet::new();
        while let Some(c) = cur {
            if c == id || !seen.insert(c) {
                return Err(CoreError::Invalid("a folder can't go inside itself or one of its subfolders".into()));
            }
            cur = self.collections.get(c).ok_or_else(|| CoreError::NotFound(c.into()))?.1.as_deref();
        }
        Ok(())
    }

    pub(crate) fn apply(&mut self, op: &Op) {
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
            OpKind::AddProtectedPaper { paper, meta, keep_from_ai, no_lookups } => {
                if self.deleted.contains(paper) {
                    return;
                }
                let p = self.papers.entry(paper.clone()).or_default();
                if p.added == 0 {
                    p.added = op.at;
                    p.meta = meta.clone();
                }
                p.modified = p.modified.max(op.at);
                // whatever else the logs say about the id: the paper is protected from this record on
                p.keep_from_ai |= *keep_from_ai;
                p.no_lookups |= *no_lookups;
                p.created_protected = true;
            }
            OpKind::SetMeta { paper, meta } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.meta = meta.clone();
                    p.modified = op.at;
                }
            }
            OpKind::DeletePaper { paper, trashed_at: None } => self.forget(paper),
            OpKind::DeletePaper { paper, trashed_at: Some(at) } => self.delete_if_still_trashed.push((paper.clone(), *at)),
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
            OpKind::SetReadingViewRemake { paper, request, reason } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    if reason.is_some() {
                        p.reading_view_remake = Some(request.clone());
                    } else if p.reading_view_remake.as_ref() == Some(request) {
                        p.reading_view_remake = None;
                    }
                }
            }
            OpKind::SetBibtexOptions { max_authors, shown_authors } => {
                self.bibtex_options = Some(crate::export::BibtexOptions { max_authors: *max_authors, shown_authors: *shown_authors });
            }
            OpKind::SetUpdateChecks { automatic } => {
                self.update_checks = Some(*automatic);
            }
            OpKind::SetSoftware { paper, entries } => {
                if !self.papers.contains_key(paper) {
                    return;
                }
                if entries.is_empty() {
                    self.software.remove(paper);
                } else {
                    self.software.insert(paper.clone(), entries.clone());
                }
            }
            OpKind::SetTrashed { paper, trashed } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.trashed = if *trashed { Some(op.at) } else { None };
                }
            }
            OpKind::SetReview { paper, annotation, state } => {
                if state.is_empty() {
                    self.reviews.remove(annotation);
                } else {
                    self.reviews.insert(annotation.clone(), (paper.clone(), state.clone()));
                }
            }
            OpKind::LinkUpsert { link } => {
                self.links.insert(link.id.clone(), link.clone());
            }
            OpKind::LinkDelete { id } => {
                self.links.remove(id);
            }
            // a PDF attached by an agent: the file is in the paper's folder; the op is for Agent Changes
            OpKind::AgentUndone { .. } | OpKind::AnnotationsMerged { .. } | OpKind::PdfAttached { .. } => {}
            OpKind::PdfMarksImported { paper, marks } => {
                let m = self.pdf_marks.entry(paper.clone()).or_default();
                for x in marks {
                    m.insert(x.key.clone(), x.clone());
                }
            }
            OpKind::SetAdded { paper, added } => {
                if let Some(p) = self.papers.get_mut(paper).or_else(|| self.trashed.get_mut(paper).map(|t| &mut t.paper)) {
                    p.added_set = Some(*added);
                }
            }
            OpKind::SetKeepFromAi { paper, keep } => {
                if let Some(p) = self.papers.get_mut(paper) {
                    p.keep_from_ai = *keep;
                }
            }
            OpKind::SetContribution { paper, text } => {
                if !self.papers.contains_key(paper) {
                    return;
                }
                if text.trim().is_empty() {
                    self.contributions.remove(paper);
                } else {
                    self.contributions.insert(paper.clone(), text.clone());
                }
            }
        }
    }

    /// Brings this finished state (`finish` of `raw` before some ops were applied to `raw`) up to
    /// date with `raw` for what those ops touched (`Touched`), as `finish` would make it of
    /// `raw` now. Not for the agent's view (`hide_kept_from_ai`), which is finished anew.
    fn sync_from(&mut self, raw: &State, t: &Touched) {
        if t.collections {
            self.collections = raw.collections.clone();
            self.collection_bib = raw.collection_bib.clone();
        }
        if t.bibtex_options {
            self.bibtex_options = raw.bibtex_options;
        }
        if t.update_checks {
            self.update_checks = raw.update_checks;
        }
        for a in &t.reviews {
            copy_entry(&mut self.reviews, &raw.reviews, a);
        }
        for l in &t.links {
            copy_entry(&mut self.links, &raw.links, l);
        }
        if t.collections || !t.papers.is_empty() {
            let ids: BTreeSet<String> = self.collections.keys().cloned().collect();
            if t.collections {
                // a folder made, renamed or deleted: every paper's folders as `finish` keeps them
                let retained = |id: &str| raw.papers.get(id).map(|p| p.collections.iter().filter(|c| ids.contains(*c)).cloned().collect());
                for (id, p) in self.papers.iter_mut() {
                    p.collections = retained(id).unwrap_or_default();
                }
                for (id, t) in self.trashed.iter_mut() {
                    t.paper.collections = retained(id).unwrap_or_default();
                }
            }
            for id in &t.papers {
                self.place_paper(raw, id, &ids);
            }
        }
        if t.keys {
            self.assign_cite_keys();
        }
    }

    /// What `finish` makes of one paper of `raw`, put in place of what this state had of it:
    /// deleted for good (a `DeletePaper` from a time it is still in Recently Deleted from), in
    /// Recently Deleted, or in the library, with its folders that exist (`ids`).
    fn place_paper(&mut self, raw: &State, id: &str, ids: &BTreeSet<String>) {
        let paper = raw.papers.get(id);
        let forgotten = paper.is_some_and(|p| raw.delete_if_still_trashed.iter().any(|(q, at)| q == id && p.trashed == Some(*at)));
        self.papers.remove(id);
        self.trashed.remove(id);
        copy_entry(&mut self.annotations, &raw.annotations, id);
        copy_entry(&mut self.updates, &raw.updates, id);
        copy_entry(&mut self.bib_fields, &raw.bib_fields, id);
        copy_entry(&mut self.software, &raw.software, id);
        copy_entry(&mut self.contributions, &raw.contributions, id);
        copy_entry(&mut self.pdf_marks, &raw.pdf_marks, id);
        if forgotten || raw.deleted.contains(id) {
            self.deleted.insert(id.to_string());
        } else {
            self.deleted.remove(id);
        }
        if forgotten {
            self.forget(id);
            return;
        }
        let Some(p) = paper else { return };
        let mut p = p.clone();
        p.collections.retain(|c| ids.contains(c));
        match p.trashed {
            Some(at) => {
                let annotations = self.annotations.remove(id).unwrap_or_default();
                self.updates.remove(id);
                self.bib_fields.remove(id);
                self.software.remove(id);
                self.contributions.remove(id);
                self.trashed.insert(id.to_string(), TrashedState { paper: p, at, annotations });
            }
            None => {
                self.papers.insert(id.to_string(), p);
            }
        }
    }

    /// Drops memberships pointing at collections that no longer exist, and moves the papers in
    /// Recently Deleted out of `papers` into `trashed` (before the citation keys are worked
    /// out: theirs are free while they are there; `Library::restore_paper` sees to a key taken
    /// meanwhile). `hide_from_ai`: then leaves out the papers kept away from AI, after the keys
    /// are worked out, so every other paper keeps the key it has on the devices.
    fn finish(&mut self, hide_from_ai: bool) {
        for (id, at) in std::mem::take(&mut self.delete_if_still_trashed) {
            if self.papers.get(&id).is_some_and(|p| p.trashed == Some(at)) {
                self.forget(&id);
            }
        }
        let ids: BTreeSet<String> = self.collections.keys().cloned().collect();
        for p in self.papers.values_mut() {
            p.collections.retain(|c| ids.contains(c));
        }
        let gone: Vec<String> = self.papers.iter().filter(|(_, p)| p.trashed.is_some()).map(|(id, _)| id.clone()).collect();
        for id in gone {
            let Some(paper) = self.papers.remove(&id) else { continue };
            let at = paper.trashed.unwrap_or(0);
            let annotations = self.annotations.remove(&id).unwrap_or_default();
            self.updates.remove(&id);
            self.bib_fields.remove(&id);
            self.software.remove(&id);
            self.contributions.remove(&id);
            self.trashed.insert(id, TrashedState { paper, at, annotations });
        }
        self.assign_cite_keys();
        if hide_from_ai {
            self.hide_kept_from_ai();
        }
    }

    /// Takes the papers kept away from AI out of everything an agent can reach: the library,
    /// Recently Deleted, their highlights and notes (and so the links between them), their spaced
    /// reviews, checks, BibTeX fields, software versions and contribution statements. Only their
    /// citation keys stay, so no other paper's key changes and no new key takes theirs.
    fn hide_kept_from_ai(&mut self) {
        let mut hidden: Vec<String> = self.papers.iter().filter(|(_, p)| p.keep_from_ai).map(|(id, _)| id.clone()).collect();
        hidden.extend(self.trashed.iter().filter(|(_, t)| t.paper.keep_from_ai).map(|(id, _)| id.clone()));
        let mut kept = BTreeMap::new();
        for id in &hidden {
            if let Some(m) = self.papers.get(id).map(|p| &p.meta).or_else(|| self.trashed.get(id).map(|t| &t.paper.meta)) {
                kept.insert(id.clone(), m.clone());
            }
            self.papers.remove(id);
            self.trashed.remove(id);
            self.annotations.remove(id);
            self.updates.remove(id);
            self.bib_fields.remove(id);
            self.software.remove(id);
            self.contributions.remove(id);
            self.pdf_marks.remove(id);
        }
        let set: BTreeSet<String> = hidden.into_iter().collect();
        // and what the logs keep for papers that aren't there at all (a paper whose record was
        // cut short or damaged: an `AddProtectedPaper` only partly synced)
        let there = |id: &String| self.papers.contains_key(id) || self.trashed.contains_key(id);
        let marks: Vec<String> = self.pdf_marks.keys().filter(|id| !there(id)).cloned().collect();
        for id in marks {
            self.pdf_marks.remove(&id);
        }
        let reviews: Vec<String> = self.reviews.iter().filter(|(_, (paper, _))| !there(paper)).map(|(id, _)| id.clone()).collect();
        for id in reviews {
            self.reviews.remove(&id);
        }
        self.reviews.retain(|_, (paper, _)| !set.contains(paper));
        self.links.retain(|_, l| !set.contains(&l.from_paper) && !set.contains(&l.to_paper));
        self.hidden_from_ai = kept;
    }

    /// A paper deleted for good (`DeletePaper`).
    fn forget(&mut self, paper: &str) {
        self.papers.remove(paper);
        self.annotations.remove(paper);
        self.updates.remove(paper);
        self.bib_fields.remove(paper);
        self.software.remove(paper);
        self.contributions.remove(paper);
        self.pdf_marks.remove(paper);
        self.deleted.insert(paper.to_string());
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
    /// 4. A paper added protected (`AddProtectedPaper`) without a key of its own takes no part
    ///    in 3: older versions don't have it, so giving it a key there would move other papers'
    ///    keys on the devices that do. It gets `protected_key` (from its id, after every other
    ///    key), never written as its own, until the user gives it one. (A paper locked later,
    ///    `SetKeepFromAi`, keeps the key it had.)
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
            self.papers.iter().filter(|(id, p)| !fixed.contains(*id) && !p.created_protected).map(|(id, p)| (p.added, id.as_str())).collect();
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
        let protected: Vec<&str> =
            self.papers.iter().filter(|(id, p)| !fixed.contains(*id) && p.created_protected).map(|(id, _)| id.as_str()).collect();
        for id in protected {
            let key = crate::export::unique_key(&protected_key(id), &taken);
            taken.insert(key.to_lowercase());
            keys.insert(id.to_string(), key);
        }
        self.cite_keys = keys;
        self.fixed_keys = fixed;
    }
}

/// The citation key of a paper added protected that has none of its own: "lunta-" and the start
/// of its id ("lunta-3f2a9c1e"). Made from the id alone, so it is the same on every device, moves
/// no other paper's key, and says nothing about the paper (its authors, its year).
pub fn protected_key(id: &str) -> String {
    let short: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    format!("lunta-{}", short.to_lowercase())
}

/// `dst[id]` made what `src[id]` is (there or not).
fn copy_entry<V: Clone>(dst: &mut BTreeMap<String, V>, src: &BTreeMap<String, V>, id: &str) {
    match src.get(id) {
        Some(v) => {
            dst.insert(id.to_string(), v.clone());
        }
        None => {
            dst.remove(id);
        }
    }
}

/// A part of the state that ops read or change (`slots`). Two ops with no slot in common give
/// the same state whichever is applied first, so an op from another device that is older than
/// ops already applied can be applied after them if none of those has a slot of its.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum SlotKind {
    /// Everything of one paper: its details and flags, tags, folders it is in, highlights and
    /// notes, checks, BibTeX fields, software, contribution, PDF marks, Recently Deleted, deleted.
    Paper,
    /// A folder: its name and parent, and its BibTeX entries.
    Collection,
    /// Which papers are in a folder. `Member` ops of different papers commute (each also holds
    /// its paper), so they share it; deleting the folder takes it whole.
    Members,
    /// A highlight's spaced review state (by the highlight's id).
    Review,
    /// A link between highlights (by its id).
    Link,
    BibtexOptions,
    UpdateChecks,
}

/// The slots an op reads or changes in `State::apply`, and whether it shares one with other
/// ops of its kind (`Members`). Every op kind is named, so a new one can't be left out.
fn slots(kind: &OpKind) -> Vec<(SlotKind, &str, bool)> {
    use OpKind::*;
    use SlotKind as S;
    fn only(slot: SlotKind, id: &str) -> (SlotKind, &str, bool) {
        (slot, id, false)
    }
    match kind {
        AddPaper { paper, .. }
        | AddProtectedPaper { paper, .. }
        | SetMeta { paper, .. }
        | DeletePaper { paper, .. }
        | SetRead { paper, .. }
        | SetStarred { paper, .. }
        | SetMustRead { paper, .. }
        | SetCiteKey { paper, .. }
        | Tag { paper, .. }
        | AnnotationDelete { paper, .. }
        | SetUpdates { paper, .. }
        | SetBibFields { paper, .. }
        | SetAdding { paper, .. }
        | SetReadingViewRemake { paper, .. }
        | SetTrashed { paper, .. }
        | SetSoftware { paper, .. }
        | SetContribution { paper, .. }
        | PdfMarksImported { paper, .. }
        | SetKeepFromAi { paper, .. }
        | SetAdded { paper, .. } => vec![only(S::Paper, paper)],
        AnnotationUpsert { annotation } => vec![only(S::Paper, &annotation.paper_id)],
        // deleting a folder takes it out of every paper; only `Member` puts papers in one
        Member { collection, paper, .. } => vec![only(S::Paper, paper), (S::Members, collection.as_str(), true)],
        CollectionUpsert { id, .. } => vec![only(S::Collection, id)],
        CollectionDelete { id } => vec![only(S::Collection, id), only(S::Members, id)],
        CollectionBib { collection, .. } => vec![only(S::Collection, collection)],
        SetReview { annotation, .. } => vec![only(S::Review, annotation)],
        LinkUpsert { link } => vec![only(S::Link, &link.id)],
        LinkDelete { id } => vec![only(S::Link, id)],
        SetBibtexOptions { .. } => vec![only(S::BibtexOptions, "")],
        SetUpdateChecks { .. } => vec![only(S::UpdateChecks, "")],
        // change nothing in the state (they are for Agent Changes)
        AgentUndone { .. } | AnnotationsMerged { .. } | PdfAttached { .. } => vec![],
    }
}

/// Whether the op can change a citation key (`State::assign_cite_keys`: which papers are in
/// the library, their details, when they were added, their own keys, added protected).
fn may_change_keys(kind: &OpKind) -> bool {
    use OpKind::*;
    matches!(kind, AddPaper { .. } | AddProtectedPaper { .. } | SetMeta { .. } | DeletePaper { .. } | SetCiteKey { .. } | SetTrashed { .. })
}

/// What ops applied to the raw state touched, for `State::sync_from`.
#[derive(Default)]
struct Touched {
    papers: BTreeSet<String>,
    collections: bool,
    reviews: BTreeSet<String>,
    links: BTreeSet<String>,
    bibtex_options: bool,
    update_checks: bool,
    keys: bool,
}

impl Touched {
    fn add(&mut self, kind: &OpKind) {
        for (slot, id, _) in slots(kind) {
            match slot {
                SlotKind::Paper => {
                    self.papers.insert(id.to_string());
                }
                SlotKind::Collection => self.collections = true,
                // the paper's own slot finishes it again
                SlotKind::Members => {}
                SlotKind::Review => {
                    self.reviews.insert(id.to_string());
                }
                SlotKind::Link => {
                    self.links.insert(id.to_string());
                }
                SlotKind::BibtexOptions => self.bibtex_options = true,
                SlotKind::UpdateChecks => self.update_checks = true,
            }
        }
        self.keys |= may_change_keys(kind);
    }
}

/// Where an op is in a full replay's order: by time, then device, then log, then line (the
/// logs are read in the order of their paths and replay sorts stably by time and device).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Place {
    at: i64,
    device: std::sync::Arc<str>,
    log: std::sync::Arc<Path>,
    line: u32,
}

/// Where the last ops that used a slot are.
#[derive(Clone, Debug)]
struct LastUse {
    /// The last op that used it.
    any: Place,
    /// The last op that used it without sharing it.
    whole: Option<Place>,
}

impl LastUse {
    /// Whether an op at `place` using the slot (`shared` or not) must come before an op
    /// already applied that used it, so can't be applied after it.
    fn after(&self, place: &Place, shared: bool) -> bool {
        if shared {
            self.whole.as_ref().is_some_and(|w| w >= place)
        } else {
            self.any >= *place
        }
    }
}

/// Notes an op at `place` (the latest so far, or one that may come after those using its
/// slots, `LastUse::after`) as having used them.
fn note_use(last: &mut HashMap<(SlotKind, String), LastUse>, kind: &OpKind, place: &Place) {
    for (slot, id, shared) in slots(kind) {
        let whole = (!shared).then(|| place.clone());
        match last.get_mut(&(slot, id.to_string())) {
            Some(l) => {
                if l.any < *place {
                    l.any = place.clone();
                }
                if whole.is_some() && l.whole.as_ref().is_none_or(|w| w < place) {
                    l.whole = whole;
                }
            }
            None => {
                last.insert((slot, id.to_string()), LastUse { any: place.clone(), whole });
            }
        }
    }
}

/// How far a log has been read (`Store::catch_up`).
#[derive(Clone, Debug)]
struct Cursor {
    /// Bytes read: whole lines, unless `unfinished`.
    len: u64,
    /// Lines in them (the next line's number from 0).
    lines: u32,
    /// Their first and last bytes (up to `EDGE` each), to tell a log appended to from one
    /// replaced by another.
    head: Vec<u8>,
    tail: Vec<u8>,
    /// Its last line has no line break (written or synced partly, or cut short): read anew
    /// with every other log once it changes.
    unfinished: bool,
}

const EDGE: usize = 256;

impl Cursor {
    fn of(text: &[u8]) -> Cursor {
        let lines = text.iter().filter(|&&b| b == b'\n').count() as u32 + u32::from(!text.is_empty() && !text.ends_with(b"\n"));
        Cursor {
            len: text.len() as u64,
            lines,
            head: text[..text.len().min(EDGE)].to_vec(),
            tail: text[text.len().saturating_sub(EDGE)..].to_vec(),
            unfinished: !text.is_empty() && !text.ends_with(b"\n"),
        }
    }
}

/// The replay that the state of `Store::catch_up` comes from, kept so that new ops are applied
/// to it instead of replaying every log again.
struct Applied {
    /// Every op applied in order, before `State::finish`.
    raw: State,
    /// The last op applied for each slot (`slots`).
    last: HashMap<(SlotKind, String), LastUse>,
    cursors: BTreeMap<PathBuf, Cursor>,
    /// The `State::generation` of the finished state made from `raw`.
    generation: u64,
    hide_from_ai: bool,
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
    /// syncing) is not counted. An op naming a paper by something that is no paper id
    /// (`is_paper_id`: "../x", a path) is skipped and counted here too.
    pub problems: Vec<(String, u32)>,
    /// Replays leave out the papers kept away from AI (`State::hide_kept_from_ai`): the agent's
    /// view of the library (lunta-mcp, `Library::open_for_agent`).
    pub hide_from_ai: bool,
    /// In the agent's view, the last replay's damaged or cut-short records that are a protection
    /// op (`SetKeepFromAi`, `AddProtectedPaper`): the paper ids they name, or as much of the
    /// start of one as is there. Every paper with such an id is left out too.
    pub protection_damage: Vec<String>,
    /// In the agent's view: the last replay found a damaged or cut-short protection op that
    /// names no paper it can read, so any paper could be one kept away from AI
    /// (`Library::agent_unavailable`).
    pub protection_unreadable: bool,
    /// The last replay, kept to bring its state up to date (`catch_up`).
    applied: Option<Applied>,
    /// The last `State::generation` given out.
    generation: u64,
    /// Ops not written by this device were read in (`replay`, `catch_up`) since the library's
    /// search index was last brought up to date (`Library::reindex_quick`, which clears it).
    pub(crate) synced: bool,
    /// Papers whose search-index rows and file flags may be out of date since the index was last
    /// brought up to date (`Library::reindex_quick`, `Library::reindex`): the papers of every op
    /// applied since. None: any paper's may be (nothing indexed yet, or the state was replayed).
    pub(crate) unindexed: Option<BTreeSet<String>>,
    /// Full replays so far, and why `catch_up` last replayed (for tests).
    pub(crate) replays: u64,
    pub(crate) replayed_because: &'static str,
}

impl Store {
    pub fn open(root: &Path, device: &str) -> Result<Store> {
        if device.is_empty() || device.contains('/') || device.starts_with('.') {
            return Err(CoreError::Invalid("invalid device id".into()));
        }
        fs::create_dir_all(root.join("papers"))?;
        fs::create_dir_all(root.join("ops"))?;
        Ok(Store { root: root.to_path_buf(), device: device.to_string(), seen: HashMap::new(), remote: BTreeSet::new(), problems: Vec::new(), hide_from_ai: false, protection_damage: Vec::new(), protection_unreadable: false, applied: None, generation: 0, synced: false, unindexed: None, replays: 0, replayed_because: "" })
    }

    /// The paper's folder, papers/<id>. For an id that isn't one (`is_paper_id`) or a folder that
    /// is a link to somewhere else, a name in papers/ that doesn't exist (`NO_PAPER`): reading
    /// finds nothing there, and `write_named` refuses.
    pub fn paper_dir(&self, id: &str) -> PathBuf {
        self.checked_dir(id).unwrap_or_else(|_| self.root.join("papers").join(NO_PAPER))
    }

    /// papers/<id> if `id` is a paper id and the folder isn't a link (it may not exist yet).
    pub fn checked_dir(&self, id: &str) -> Result<PathBuf> {
        if !is_paper_id(id) {
            return Err(CoreError::Invalid(format!("not a paper id: {id:?}")));
        }
        let dir = self.root.join("papers").join(id);
        if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(CoreError::Invalid(format!("the paper's folder is a link to somewhere else: {}", dir.display())));
        }
        Ok(dir)
    }

    /// The file, if it is on this device as a plain file (not a link to somewhere else).
    pub fn local_file(&self, id: &str, kind: FileKind) -> Option<PathBuf> {
        let p = self.checked_dir(id).ok()?.join(kind.file_name());
        fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()).then_some(p)
    }

    pub fn file_path(&self, id: &str, kind: FileKind) -> PathBuf {
        self.paper_dir(id).join(kind.file_name())
    }

    /// True if the file exists on this device, as an iCloud placeholder (".name.icloud"), or in
    /// the Google Drive folder of a library synced on demand (`remote`).
    /// (has PDF, has reading view, has narration) as `has_file` says for each, from one listing
    /// of the paper's folder instead of up to nine checks (opening a library of thousands of
    /// papers does this for every one of them, issue #7).
    pub fn files_of(&self, id: &str) -> (bool, bool, bool) {
        let Ok(dir) = self.checked_dir(id) else { return (false, false, false) };
        let kinds = [FileKind::Pdf, FileKind::Epub, FileKind::AudioIndex];
        let mut have = [false; 3];
        if let Ok(entries) = fs::read_dir(&dir) {
            for e in entries.flatten() {
                let name = e.file_name();
                let Some(name) = name.to_str() else { continue };
                for (i, k) in kinds.iter().enumerate() {
                    let f = k.file_name();
                    // the file, or iCloud's placeholder for it (".paper.pdf.icloud")
                    if name == f || name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) == Some(f) {
                        have[i] = true;
                    }
                }
            }
        }
        if !self.remote.is_empty() {
            for (i, k) in kinds.iter().enumerate() {
                have[i] |= self.remote.contains(&format!("papers/{id}/{}", k.file_name()));
            }
        }
        (have[0], have[1], have[2])
    }

    pub fn has_file(&self, id: &str, kind: FileKind) -> bool {
        let Ok(dir) = self.checked_dir(id) else { return false };
        dir.join(kind.file_name()).exists()
            || dir.join(format!(".{}.icloud", kind.file_name())).exists()
            || (!self.remote.is_empty() && self.remote.contains(&format!("papers/{id}/{}", kind.file_name())))
    }

    /// True if the paper's file is on this device and holds exactly these bytes (one only in the
    /// cloud, or an iCloud placeholder, can't be compared and isn't).
    pub fn same_file(&self, id: &str, kind: FileKind, data: &[u8]) -> bool {
        let Some(p) = self.local_file(id, kind) else { return false };
        fs::metadata(&p).is_ok_and(|m| m.len() == data.len() as u64) && fs::read(&p).is_ok_and(|d| d == data)
    }

    /// Writes a blob atomically (temp file + rename) so a half-written file never syncs.
    pub fn write_file(&self, id: &str, kind: FileKind, data: &[u8]) -> Result<()> {
        self.write_named(id, kind.file_name(), data)
    }

    /// `write_file` for any file in the paper's folder ("ink-page-3.drawing").
    pub fn write_named(&self, id: &str, name: &str, data: &[u8]) -> Result<()> {
        if !is_plain_name(name) {
            return Err(CoreError::Invalid(format!("not a paper file's name: {name}")));
        }
        let dir = self.checked_dir(id)?;
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{name}.tmp-{}", self.device));
        fs::write(&tmp, data)?;
        fs::rename(&tmp, dir.join(name))?;
        Ok(())
    }

    /// Everything in a paper's folder, wherever it is: file (or folder) name -> on this device.
    /// An iCloud placeholder (".paper.pdf.icloud") and a file only in the Google Drive folder of
    /// a library synced on demand (`remote`) count under the file's own name, as not on this
    /// device. Hidden and temporary files (".name.tmp-…") are left out.
    pub fn paper_files(&self, id: &str) -> BTreeMap<String, bool> {
        let mut out = BTreeMap::new();
        let Ok(dir) = self.checked_dir(id) else { return out };
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.filter_map(|e| e.ok()) {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(name) = n.strip_prefix('.').and_then(|s| s.strip_suffix(".icloud")) {
                    if !name.is_empty() {
                        out.entry(name.to_string()).or_insert(false);
                    }
                } else if !n.starts_with('.') {
                    out.insert(n.clone(), true);
                }
            }
        }
        let prefix = format!("papers/{id}/");
        for r in &self.remote {
            if let Some(rest) = r.strip_prefix(&prefix) {
                let top = rest.split('/').next().unwrap_or(rest);
                if !top.is_empty() && !top.starts_with('.') {
                    out.entry(top.to_string()).or_insert(false);
                }
            }
        }
        out
    }

    /// Adds an op to this device's log, as one line written at once. If the log's last record
    /// was cut short (the app quit or the disk filled mid-append), it is first copied aside
    /// (ops/.<device>.jsonl.cut-short-<ms>, for recovery) and ended with a line break, so the new
    /// record starts a line of its own instead of joining it (and both being lost); replay reports
    /// the cut-short record as a damaged one. A whole last record that only lacks its line break
    /// is completed by it.
    pub fn append(&mut self, kind: OpKind) -> Result<Op> {
        let device = self.device.clone();
        self.append_as(kind, &device)
    }

    /// `append`, the op written as `device`'s (still into this device's own log): a change an
    /// agent proposed and the user approved here, so it is listed and undone as the agent's
    /// (`crate::proposals`). Only an agent's device id ("agent-…") or this device's own.
    pub(crate) fn append_as(&mut self, kind: OpKind, device: &str) -> Result<Op> {
        if device != self.device && !(device.starts_with("agent-") && is_plain_name(device)) {
            return Err(CoreError::Invalid(format!("not an agent's device id: {device:?}")));
        }
        if let Some(bad) = kind.paper_ids().into_iter().find(|id| !is_paper_id(id)) {
            return Err(CoreError::Invalid(format!("not a paper id: {bad:?}")));
        }
        let op = Op { at: now_ms(), device: device.to_string(), kind };
        let line = serde_json::to_string(&op).map_err(|e| CoreError::Invalid(e.to_string()))?;
        let path = self.log_path();
        let mut f = fs::OpenOptions::new().create(true).read(true).append(true).open(&path)?;
        let mut buf = String::with_capacity(line.len() + 2);
        if let Some(tail) = unfinished_tail(&mut f)? {
            if serde_json::from_slice::<Op>(&tail).is_err() {
                let aside = self.root.join("ops").join(format!(".{}.jsonl.cut-short-{}", self.device, op.at));
                fs::write(&aside, &tail)?;
            }
            buf.push('\n');
        }
        buf.push_str(&line);
        buf.push('\n');
        f.write_all(buf.as_bytes())?;
        // not noted as seen: `catch_up` (or a replay) reads it in, as it reads other devices' ops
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

    /// Replays every device log into a fresh state, and keeps what it read (the state before
    /// `State::finish`, how far each log was read) so that `catch_up` can apply only what is
    /// written after it.
    pub fn replay(&mut self) -> Result<State> {
        // if this fails, the next `catch_up` replays again
        self.applied = None;
        self.replays += 1;
        self.synced = true;
        self.unindexed = None;
        let (logs, _) = self.logs()?;
        self.seen.clear();
        self.problems.clear();
        self.protection_damage.clear();
        self.protection_unreadable = false;
        let mut damage = Damage::default();
        let mut ops: Vec<(Op, usize, u32)> = Vec::new();
        let mut cursors = BTreeMap::new();
        for (k, p) in logs.iter().enumerate() {
            let (bytes, sig) = read_log(p)?;
            let text = String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            parse_lines(&log_name(p), &text, 0, &mut |op, line| ops.push((op, k, line)), &mut self.problems, self.hide_from_ai.then_some(&mut damage));
            cursors.insert(p.clone(), Cursor::of(text.as_bytes()));
            if let Some(sig) = sig {
                self.seen.insert(p.clone(), sig);
            }
        }
        self.problems.sort();
        damage.into_store(self);
        // stable: ops of the same time and device stay in the order of the logs and their lines
        ops.sort_by(|a, b| (a.0.at, &a.0.device).cmp(&(b.0.at, &b.0.device)));
        let mut raw = State::default();
        let mut last = HashMap::new();
        let log_paths: Vec<std::sync::Arc<Path>> = logs.iter().map(|p| std::sync::Arc::from(p.as_path())).collect();
        let mut devices: HashMap<String, std::sync::Arc<str>> = HashMap::new();
        for (op, k, line) in &ops {
            raw.apply(op);
            let device = match devices.get(&op.device) {
                Some(d) => d.clone(),
                None => devices.entry(op.device.clone()).or_insert_with(|| std::sync::Arc::from(op.device.as_str())).clone(),
            };
            let place = Place { at: op.at, device, log: log_paths[*k].clone(), line: *line };
            note_use(&mut last, &op.kind, &place);
        }
        let st = self.finished(&raw);
        self.applied = Some(Applied { raw, last, cursors, generation: st.generation, hide_from_ai: self.hide_from_ai });
        Ok(st)
    }

    /// The finished state of `raw` (`State::finish`), as the next generation.
    fn finished(&mut self, raw: &State) -> State {
        let mut st = raw.clone();
        if self.hide_from_ai {
            // a lock in a record that can't be read: the papers it may name are kept away too
            for (id, p) in st.papers.iter_mut() {
                if self.protection_damage.iter().any(|d| id.starts_with(d.as_str())) {
                    p.keep_from_ai = true;
                }
            }
        }
        st.finish(self.hide_from_ai);
        self.generation += 1;
        st.generation = self.generation;
        st
    }

    /// Brings `st`, a state this store made (`replay`, `catch_up`), up to date with the logs:
    /// reads only what was written to each log since (by this device or synced from others) and
    /// applies those ops to the state the last replay kept, then finishes again only the papers
    /// they touched, and works out the citation keys again only if they could change. The result
    /// is what `replay` would give. Replays every log instead when that can't be made sure of:
    /// `st` is not the state this store made last, a log is gone, shorter than was read or no
    /// longer begins and ends as it did (replaced), a log's last line was or is without its line
    /// break (being written or synced), or a new op belongs before ops already applied that
    /// touch what it touches (`slots`; an older op from another device is applied after newer
    /// ones only when no newer one touches the same paper, folder, review or link). The agent's
    /// view (`hide_from_ai`) is finished anew from the kept state after each change. Returns
    /// whether anything changed.
    pub fn catch_up(&mut self, st: &mut State) -> Result<bool> {
        let usable = st.generation != 0
            && self.applied.as_ref().is_some_and(|a| a.generation == st.generation && a.hide_from_ai == self.hide_from_ai);
        if !usable {
            self.replayed_because = "not the state made last";
            *st = self.replay()?;
            return Ok(true);
        }
        let mut new = match self.read_new()? {
            Ok(new) => new,
            Err(why) => {
                self.replayed_because = why;
                *st = self.replay()?;
                return Ok(true);
            }
        };
        let mut a = self.applied.take().expect("checked above");
        new.ops.sort_by(|x, y| x.0.cmp(&y.0));
        let mut touched = Touched::default();
        for (place, op) in &new.ops {
            if slots(&op.kind).iter().any(|(k, id, shared)| a.last.get(&(*k, id.to_string())).is_some_and(|l| l.after(place, *shared))) {
                self.replayed_because = "an older op touching what newer ones touched";
                *st = self.replay()?;
                return Ok(true);
            }
            note_use(&mut a.last, &op.kind, place);
            a.raw.apply(op);
            touched.add(&op.kind);
            if let Some(u) = &mut self.unindexed {
                u.extend(op.kind.paper_ids().into_iter().map(str::to_string));
            }
        }
        for (p, c) in new.cursors {
            a.cursors.insert(p, c);
        }
        for (p, sig) in new.seen {
            self.seen.insert(p, sig);
        }
        let problems = !new.problems.is_empty();
        if problems {
            self.problems.extend(new.problems);
            self.problems.sort();
        }
        let damaged = !new.damage.ids.is_empty() || new.damage.unreadable;
        new.damage.into_store(self);
        let own = self.log_path();
        if new.ops.iter().any(|(p, _)| *p.log != *own) {
            self.synced = true;
        }
        let changed = !new.ops.is_empty() || problems;
        if self.hide_from_ai {
            if !new.ops.is_empty() || damaged {
                // papers can come into or go out of the agent's view: index them all
                self.unindexed = None;
                *st = self.finished(&a.raw);
            }
        } else if !new.ops.is_empty() {
            st.sync_from(&a.raw, &touched);
            self.generation += 1;
            st.generation = self.generation;
        }
        a.generation = st.generation;
        self.applied = Some(a);
        Ok(changed)
    }

    /// What was written to the logs since the last `replay` or `catch_up`, or why they must be
    /// read anew (see `catch_up`).
    fn read_new(&self) -> Result<std::result::Result<NewOps, &'static str>> {
        let a = self.applied.as_ref().expect("read_new needs a replay");
        let (logs, _) = self.logs()?;
        if a.cursors.keys().any(|p| logs.binary_search(p).is_err()) {
            return Ok(Err("a log is gone"));
        }
        let mut new = NewOps::default();
        for p in &logs {
            let cur = a.cursors.get(p);
            let sig = file_sig(p);
            if cur.is_some() && sig.is_some() && self.seen.get(p) == sig.as_ref() {
                continue;
            }
            let mut f = fs::File::open(p)?;
            let m = f.metadata()?;
            let len = m.len();
            if let Some(c) = cur {
                if len < c.len || (c.unfinished && len != c.len) {
                    return Ok(Err(if len < c.len { "a log is shorter" } else { "a log's last line was unfinished" }));
                }
                if read_at(&mut f, 0, c.head.len())? != c.head || read_at(&mut f, c.len - c.tail.len() as u64, c.tail.len())? != c.tail {
                    return Ok(Err("a log was replaced"));
                }
            }
            let from = cur.map_or(0, |c| c.len);
            let bytes = read_at(&mut f, from, (len - from) as usize)?;
            if let Some(sig) = sig_of(&m) {
                new.seen.push((p.clone(), sig));
            }
            if bytes.is_empty() {
                continue;
            }
            if !bytes.ends_with(b"\n") {
                return Ok(Err("a log's last line is unfinished"));
            }
            let Ok(text) = std::str::from_utf8(&bytes) else {
                return Ok(Err("not UTF-8"));
            };
            let first = cur.map_or(0, |c| c.lines);
            let log: std::sync::Arc<Path> = std::sync::Arc::from(p.as_path());
            let ops = &mut new.ops;
            parse_lines(
                &log_name(p),
                text,
                first,
                &mut |op, line| ops.push((Place { at: op.at, device: std::sync::Arc::from(op.device.as_str()), log: log.clone(), line }, op)),
                &mut new.problems,
                self.hide_from_ai.then_some(&mut new.damage),
            );
            let cursor = match cur {
                None => Cursor::of(&bytes),
                Some(c) => {
                    let mut head = c.head.clone();
                    if head.len() < EDGE {
                        head.extend_from_slice(&bytes[..bytes.len().min(EDGE - head.len())]);
                    }
                    let mut tail = c.tail.clone();
                    tail.extend_from_slice(&bytes[bytes.len().saturating_sub(EDGE)..]);
                    let tail = tail[tail.len().saturating_sub(EDGE)..].to_vec();
                    Cursor { len, lines: first + text.lines().count() as u32, head, tail, unfinished: false }
                }
            };
            new.cursors.push((p.clone(), cursor));
        }
        Ok(Ok(new))
    }

    /// Every op in every log, in the order of the logs (not of time). `remember`: note the logs
    /// as seen and their damaged records (as `replay` does).
    pub(crate) fn read_ops(&mut self, remember: bool) -> Result<Vec<Op>> {
        if remember {
            self.replay()?;
        }
        let (logs, _) = self.logs()?;
        let mut ops = Vec::new();
        let mut problems = Vec::new();
        for p in logs {
            let text = fs::read_to_string(&p)?;
            parse_lines(&log_name(&p), &text, 0, &mut |op, _| ops.push(op), &mut problems, None);
        }
        Ok(ops)
    }

    /// Change logs not on this device yet (iCloud placeholders in ops/): a replay leaves out
    /// what they hold, a lock among it.
    pub fn unread_logs(&self) -> bool {
        let ops = self.root.join("ops");
        self.placeholders().iter().any(|p| Path::new(p).parent() == Some(ops.as_path()))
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

/// The log's last line if it doesn't end with a line break (an append cut short), else None.
fn unfinished_tail(f: &mut fs::File) -> Result<Option<Vec<u8>>> {
    use std::io::{Read, Seek, SeekFrom};
    let len = f.metadata()?.len();
    if len == 0 {
        return Ok(None);
    }
    let mut last = [0u8; 1];
    f.seek(SeekFrom::Start(len - 1))?;
    f.read_exact(&mut last)?;
    if last[0] == b'\n' {
        return Ok(None);
    }
    // back to the last line break (a record is at most a few hundred KB: a long note)
    let mut start = len;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let from = start.saturating_sub(chunk.len() as u64);
        let n = (start - from) as usize;
        f.seek(SeekFrom::Start(from))?;
        f.read_exact(&mut chunk[..n])?;
        if let Some(i) = chunk[..n].iter().rposition(|&b| b == b'\n') {
            start = from + i as u64 + 1;
            break;
        }
        start = from;
        if from == 0 {
            break;
        }
    }
    let mut tail = vec![0u8; (len - start) as usize];
    f.seek(SeekFrom::Start(start))?;
    f.read_exact(&mut tail)?;
    Ok(Some(tail))
}

/// What a record that couldn't be read says about protection: None when it is not a protection
/// op (`SetKeepFromAi`, `AddProtectedPaper`), or its op can't be read whole (it was cut short
/// before the op's name ended, so nothing more of it is there); Some(Some(id)) the paper id it
/// names, or as much of its start as is there; Some(None) a protection op cut short before its
/// paper's id. Records are written as `{"at":…,"device":"…","op":"…","paper":"…",…}`; a `"`
/// inside a string is written `\"`, so these patterns are found only as the record's own fields.
fn damaged_protection(line: &str) -> Option<Option<String>> {
    let after = |field: &str| line.find(&format!("\"{field}\":\"")).map(|i| &line[i + field.len() + 4..]);
    let rest = after("op")?;
    let end = rest.find('"')?;
    if !matches!(&rest[..end], "set_keep_from_ai" | "add_protected_paper") {
        return None;
    }
    let id: String = after("paper").map(|r| r.chars().take_while(|c| *c != '"' && *c != '\\').collect()).unwrap_or_default();
    Some(if id.is_empty() { None } else { Some(id) })
}

/// A record that is sound JSON but names an op (or a kind of something) this version doesn't
/// know: a newer version's, not a damaged one.
fn written_by_newer(e: &serde_json::Error) -> bool {
    e.is_data() && e.to_string().contains("unknown variant")
}

fn file_sig(p: &Path) -> Option<(u64, i64)> {
    sig_of(&fs::metadata(p).ok()?)
}

/// (size, mtime in ms) of a file.
fn sig_of(m: &fs::Metadata) -> Option<(u64, i64)> {
    let mt = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
    Some((m.len(), mt))
}

/// A log's file name, as damaged records are reported with it.
fn log_name(p: &Path) -> String {
    p.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string())
}

/// A whole log as it is now, and its (size, mtime) from when it was opened: only bytes that
/// were there then are read, so what is appended meanwhile is read the next time.
fn read_log(p: &Path) -> Result<(Vec<u8>, Option<(u64, i64)>)> {
    let mut f = fs::File::open(p)?;
    let m = f.metadata()?;
    let bytes = read_at(&mut f, 0, m.len() as usize)?;
    Ok((bytes, sig_of(&m)))
}

/// `n` bytes of the file from `from` (fewer if it ends before).
fn read_at(f: &mut fs::File, from: u64, n: usize) -> Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(from))?;
    let mut buf = Vec::with_capacity(n);
    f.take(n as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Protection ops among a log's damaged and cut-short records, in the agent's view
/// (`damaged_protection`): the paper ids they name, and whether one names none that can be read.
#[derive(Default)]
struct Damage {
    ids: Vec<String>,
    unreadable: bool,
}

impl Damage {
    fn note(&mut self, line: &str) {
        match damaged_protection(line) {
            None => {}
            Some(Some(id)) => self.ids.push(id),
            Some(None) => self.unreadable = true,
        }
    }

    fn into_store(self, s: &mut Store) {
        s.protection_damage.extend(self.ids);
        s.protection_damage.sort();
        s.protection_unreadable |= self.unreadable;
    }
}

/// What `Store::read_new` found written since the last reading of the logs.
#[derive(Default)]
struct NewOps {
    ops: Vec<(Place, Op)>,
    cursors: Vec<(PathBuf, Cursor)>,
    seen: Vec<(PathBuf, (u64, i64))>,
    problems: Vec<(String, u32)>,
    damage: Damage,
}

/// The records of a log's `text`, its lines numbered from `first`: each op to `op` with its
/// line's number, each damaged record to `problems` (the log's `name`, its line from 1; an op
/// naming a paper by something that is no paper id, "../x", counts as one, so it never becomes
/// a path). A last line without its line break isn't one: it is still being written or synced,
/// and is read the next time. A record of an op (or a kind of something) this version doesn't
/// know is a newer version's, skipped quietly as every version skips what was added after it.
/// `damage`: in the agent's view, protection ops among the damaged and cut-short records.
fn parse_lines(name: &str, text: &str, first: u32, op: &mut dyn FnMut(Op, u32), problems: &mut Vec<(String, u32)>, mut damage: Option<&mut Damage>) {
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let n = first + i as u32;
        match serde_json::from_str::<Op>(line) {
            Ok(o) if o.kind.paper_ids().iter().all(|id| is_paper_id(id)) => op(o, n),
            Ok(_) => {
                if let Some(d) = damage.as_deref_mut() {
                    d.note(line);
                }
                problems.push((name.to_string(), n + 1));
            }
            Err(_) if i + 1 == lines.len() && !text.ends_with('\n') => {
                if let Some(d) = damage.as_deref_mut() {
                    d.note(line);
                }
            }
            Err(e) if written_by_newer(&e) => {}
            Err(_) => {
                if let Some(d) = damage.as_deref_mut() {
                    d.note(line);
                }
                problems.push((name.to_string(), n + 1));
            }
        }
    }
}
