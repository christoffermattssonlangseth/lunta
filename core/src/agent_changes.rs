//! **Agent Changes**: what an AI agent changed in the library, and undoing it.
//!
//! An agent (lunta-mcp: Claude, Codex, …) writes through its own change log, `ops/agent-….jsonl`,
//! as another device would. `Library::agent_changes` reads those logs back as a list: each change
//! with the paper it was on and what it was before and after, grouped into runs (an agent's
//! changes with less than `RUN_GAP_MS` between them, one session of work as the user sees it).
//!
//! Undoing never rewrites a log: `Library::undo_agent_changes` writes new ops as the user (this
//! device) that put back what was there before, newest change first, then an `AgentUndone` op
//! naming the changes, so every device lists them as undone (versions before it skip that op and
//! simply see the put-back ops). A change is only undone while what it wrote is still there: a
//! tag the user took off again, details the user edited since (the same fields), a note the user
//! changed, are left as they are and reported as skipped. Each check is made against the library
//! as it is after the newer changes were undone, so undoing a whole run in which the agent changed
//! one thing twice puts back what was there before the run.
//!
//! A PDF an agent attached (`OpKind::PdfAttached`, `agent_pdf`) is a change to files, not to the
//! logs: its Undo takes the attached file away, or puts back the PDF it replaced (kept in the
//! paper's folder), only while the paper's PDF is still the attached one and no highlight, note
//! or Pencil drawing was made in it since; the files then sync as any change to a paper's files.

use crate::links::{link_relation_label, FindingLink};
use crate::model::*;
use crate::store::{Op, OpKind, State, Store};
use crate::Library;
use std::collections::{BTreeMap, BTreeSet};

/// Changes by one agent this close together (ms) are one run.
pub const RUN_GAP_MS: i64 = 20 * 60 * 1000;

/// Where an agent change stands now.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentChangeState {
    /// What it wrote is still there: Undo puts back what was before.
    CanUndo,
    /// Undone already (here or on another device).
    Undone,
    /// Changed again since (by the user, or by the agent later): Undo leaves it as it is.
    ChangedSince,
    /// Can't be undone (a paper deleted for good).
    CantUndo,
}

/// One change an agent made.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct AgentChange {
    /// "<agent>@<at>.<n>": the n-th change the agent made in that millisecond.
    pub id: String,
    /// When it was made, Unix ms.
    pub at: i64,
    /// The agent's log ("agent-1a2b3c4d").
    pub agent: String,
    /// The paper it was on ("" for a folder).
    pub paper_id: String,
    pub paper_title: String,
    /// What kind of change: "added" (a paper), "details", "tag", "folder" (a paper put in one or
    /// taken out), "mark" (read, starred, Must Read), "note" (highlights and notes), "deleted"
    /// (Recently Deleted, put back, deleted for good), "folders" (a folder made, renamed, moved,
    /// deleted), "link" (a link between two findings made, changed or deleted), "remake" (a
    /// request for a new reading view), "pdf" (a PDF attached, or the paper's PDF replaced).
    pub kind: String,
    /// What it did, in a sentence: "Added the tag “review” to “…”".
    pub summary: String,
    /// What was there before, and after ("Unread" → "Read"; "Title: …"); either can be "".
    pub before: String,
    pub after: String,
    pub state: AgentChangeState,
}

/// An agent's changes close together in time: one session of work.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct AgentRun {
    /// The id of its first change.
    pub id: String,
    pub agent: String,
    pub start: i64,
    pub end: i64,
    /// "Added 2 papers, tagged 5"
    pub summary: String,
    /// In the order they were made.
    pub changes: Vec<AgentChange>,
    /// Some change in it can be undone.
    pub can_undo: bool,
}

/// A change Undo left as it is, and why.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct AgentUndoSkip {
    pub id: String,
    pub summary: String,
    pub reason: String,
}

/// What `undo_agent_changes` did.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Default)]
pub struct AgentUndoResult {
    pub undone: Vec<String>,
    pub skipped: Vec<AgentUndoSkip>,
}

/// What was there before an agent's op, taken from the logs replayed up to it.
#[derive(Clone, Debug)]
enum Before {
    Meta(PaperMeta),
    /// A yes or no (read, a tag, in a folder): before is the opposite of after.
    Flag,
    Ann(Option<Annotation>),
    Folder(Option<(String, Option<String>)>),
    /// A deleted folder and the papers that were in it.
    DeletedFolder(String, Option<String>, Vec<String>),
    /// The link that was there before (the whole of it), or none.
    Link(Option<FindingLink>),
    /// The date added before (Unix ms).
    Added(i64),
    Nothing,
}

#[derive(Clone, Debug)]
struct Entry {
    id: String,
    op: Op,
    before: Before,
}

pub(crate) fn is_agent(device: &str) -> bool {
    device.starts_with("agent-")
}

/// The agents' changes worth listing (their bookkeeping, as citation keys, left out), each with
/// what was before; and the changes undone (`AgentUndone`).
fn gather(ops: Vec<Op>) -> (Vec<Entry>, BTreeSet<String>) {
    let mut ops = ops;
    // as `Store::replay` does: by time, then device; a device's ops of one millisecond as in its log
    ops.sort_by(|a, b| (a.at, &a.device).cmp(&(b.at, &b.device)));
    let mut st = State::default();
    let mut out = Vec::new();
    let mut undone = BTreeSet::new();
    let mut same_ms: (i64, String, u32) = (i64::MIN, String::new(), 0);
    for op in ops {
        // "<device>@<at>.<n>": the n-th op of that device in that millisecond, which stays the same
        // when a log is copied or merged into another library (Library Storage)
        if same_ms.0 == op.at && same_ms.1 == op.device {
            same_ms.2 += 1;
        } else {
            same_ms = (op.at, op.device.clone(), 0);
        }
        let id = format!("{}@{}.{}", op.device, op.at, same_ms.2);
        if let OpKind::AgentUndone { changes } = &op.kind {
            undone.extend(changes.iter().cloned());
        }
        if is_agent(&op.device) {
            if let Some(before) = before_of(&st, &op) {
                out.push(Entry { id, op: op.clone(), before });
            }
        }
        st.apply(&op);
    }
    (out, undone)
}

/// What `op` changes from, or None when it isn't listed (bookkeeping, or it changed nothing).
fn before_of(st: &State, op: &Op) -> Option<Before> {
    let paper = |id: &str| st.papers.get(id);
    Some(match &op.kind {
        OpKind::AddPaper { paper: id, .. } => {
            if paper(id).is_some() || st.deleted.contains(id) {
                return None;
            }
            Before::Nothing
        }
        OpKind::SetMeta { paper: id, meta } => {
            let old = paper(id)?.meta.clone();
            if meta_diff(&old, meta).is_empty() {
                return None;
            }
            Before::Meta(old)
        }
        OpKind::SetRead { paper: id, read } => flag(paper(id)?.read, *read)?,
        OpKind::SetReadingViewRemake { paper: id, reason: Some(_), .. } => {
            paper(id)?;
            Before::Nothing
        }
        OpKind::SetStarred { paper: id, starred } => flag(paper(id)?.starred, *starred)?,
        OpKind::SetMustRead { paper: id, must_read } => flag(paper(id)?.must_read, *must_read)?,
        OpKind::Tag { paper: id, tag, present } => flag(paper(id)?.tags.contains(tag), *present)?,
        OpKind::Member { collection, paper: id, present } => flag(paper(id)?.collections.contains(collection), *present)?,
        OpKind::SetTrashed { paper: id, trashed } => flag(paper(id)?.trashed.is_some(), *trashed)?,
        OpKind::CollectionUpsert { id, name, parent } => {
            let old = st.collections.get(id).cloned();
            if old.as_ref() == Some(&(name.clone(), parent.clone())) {
                return None;
            }
            Before::Folder(old)
        }
        OpKind::CollectionDelete { id } => {
            let (name, parent) = st.collections.get(id)?.clone();
            let papers = st.papers.iter().filter(|(_, p)| p.collections.contains(id)).map(|(k, _)| k.clone()).collect();
            Before::DeletedFolder(name, parent, papers)
        }
        OpKind::AnnotationUpsert { annotation } => {
            paper(&annotation.paper_id)?;
            let old = st.annotations.get(&annotation.paper_id).and_then(|m| m.get(&annotation.id)).cloned();
            if old.as_ref().is_some_and(|o| same_annotation(o, annotation)) {
                return None;
            }
            Before::Ann(old)
        }
        OpKind::AnnotationDelete { paper: p, id } => Before::Ann(Some(st.annotations.get(p)?.get(id)?.clone())),
        OpKind::DeletePaper { paper: id, .. } => {
            paper(id)?;
            Before::Nothing
        }
        OpKind::LinkUpsert { link } => {
            let old = st.links.get(&link.id).cloned();
            if old.as_ref().is_some_and(|o| same_link(o, link)) {
                return None;
            }
            Before::Link(old)
        }
        OpKind::LinkDelete { id } => Before::Link(Some(st.links.get(id)?.clone())),
        OpKind::SetAdded { paper: id, added } => {
            let was = paper(id)?.date_added();
            if was == *added {
                return None;
            }
            Before::Added(was)
        }
        // what it replaced is in the op itself (the kept PDF)
        OpKind::PdfAttached { paper: id, .. } => {
            paper(id)?;
            Before::Nothing
        }
        _ => return None,
    })
}

/// The same link, whenever it was saved: the same highlights, in the same papers and direction,
/// relation and note.
fn same_link(a: &FindingLink, b: &FindingLink) -> bool {
    FindingLink { modified: 0, created: 0, ..a.clone() } == FindingLink { modified: 0, created: 0, ..b.clone() }
}

/// "“lactate rose threefold” (Smith 2021) disagrees with “no change in lactate” (Lee 2021) — different assays"
fn link_text(l: &FindingLink, st: &State) -> String {
    let quote = |p: &str, h: &str| {
        now_ann(st, p, h).map(|a| format!("“{}”", short(if a.quote.trim().is_empty() { &a.note } else { &a.quote }, 60))).unwrap_or_else(|| "a highlight".into())
    };
    let paper = |p: &str| now_paper(st, p).map(|x| format!(" ({})", crate::outline::author_year(&x.meta))).unwrap_or_default();
    let mut s = format!(
        "{}{} {} {}{}",
        quote(&l.from_paper, &l.from_highlight),
        paper(&l.from_paper),
        link_relation_label(l.relation, true).to_lowercase(),
        quote(&l.to_paper, &l.to_highlight),
        paper(&l.to_paper)
    );
    if !l.note.trim().is_empty() {
        s.push_str(&format!(" — {}", short(&l.note, 120)));
    }
    s
}

fn flag(before: bool, after: bool) -> Option<Before> {
    (before != after).then_some(Before::Flag)
}

/// The same highlight or note, whenever it was saved.
pub(crate) fn same_annotation(a: &Annotation, b: &Annotation) -> bool {
    Annotation { modified: 0, ..a.clone() } == Annotation { modified: 0, ..b.clone() }
}

/// The details that differ: (field name as in the logs, before, after).
fn meta_diff(a: &PaperMeta, b: &PaperMeta) -> Vec<(String, serde_json::Value, serde_json::Value)> {
    let (serde_json::Value::Object(x), serde_json::Value::Object(y)) =
        (serde_json::to_value(a).unwrap_or_default(), serde_json::to_value(b).unwrap_or_default())
    else {
        return vec![];
    };
    // in the order the details are shown, then any others
    let mut keys: Vec<&String> = FIELDS.iter().filter_map(|f| x.keys().find(|k| k.as_str() == *f)).collect();
    keys.extend(x.keys().filter(|k| !FIELDS.contains(&k.as_str())));
    let mut out = vec![];
    for k in keys {
        let v = &x[k];
        let w = y.get(k).cloned().unwrap_or(serde_json::Value::Null);
        if *v != w {
            out.push((k.clone(), v.clone(), w));
        }
    }
    out
}

const FIELDS: [&str; 19] = [
    "title", "authors", "date", "journal", "volume", "issue", "pages", "publisher", "doi", "pmid", "pmcid", "arxiv", "url",
    "abstract_text", "keywords", "license", "work_type", "series", "accessed",
];

pub(crate) fn field_label(k: &str) -> &str {
    match k {
        "title" => "Title",
        "authors" => "Authors",
        "date" => "Date",
        "journal" => "Journal",
        "volume" => "Volume",
        "issue" => "Issue",
        "pages" => "Pages",
        "publisher" => "Publisher",
        "doi" => "DOI",
        "pmid" => "PMID",
        "pmcid" => "PMCID",
        "arxiv" => "arXiv",
        "url" => "Link",
        "abstract_text" => "Abstract",
        "keywords" => "Keywords",
        "license" => "License",
        "work_type" => "Type",
        "series" => "Series",
        "accessed" => "Accessed",
        k => k,
    }
}

pub(crate) fn short(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        s
    } else {
        format!("{}…", s.chars().take(n).collect::<String>().trim_end())
    }
}

pub(crate) fn value_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => short(s, 120),
        serde_json::Value::Array(a) => short(&a.iter().map(value_text).collect::<Vec<_>>().join("; "), 120),
        serde_json::Value::Null => String::new(),
        v => v.to_string(),
    }
}

fn ann_kind(a: &Annotation) -> &'static str {
    match a.kind {
        AnnotationKind::Highlight => "highlight",
        AnnotationKind::Underline => "underline",
        AnnotationKind::Note => "note",
        AnnotationKind::FigureMark => "figure mark",
        AnnotationKind::Explanation => "explanation",
    }
}

fn ann_text(a: &Annotation) -> String {
    match (a.note.trim().is_empty(), a.quote.trim().is_empty()) {
        (false, false) => format!("“{}” — {}", short(&a.quote, 80), short(&a.note, 120)),
        (false, true) => short(&a.note, 160),
        (true, false) => format!("“{}”", short(&a.quote, 120)),
        (true, true) => String::new(),
    }
}

/// The paper's state now, in the library or in Recently Deleted.
fn now_paper<'a>(st: &'a State, id: &str) -> Option<&'a crate::store::PaperState> {
    st.papers.get(id).or_else(|| st.trashed.get(id).map(|t| &t.paper))
}

fn now_ann<'a>(st: &'a State, paper: &str, id: &str) -> Option<&'a Annotation> {
    st.annotations.get(paper).or_else(|| st.trashed.get(paper).map(|t| &t.annotations)).and_then(|m| m.get(id))
}

fn folder_name(st: &State, id: &str, fallback: &BTreeMap<String, String>) -> String {
    st.collections.get(id).map(|c| c.0.clone()).or_else(|| fallback.get(id).cloned()).unwrap_or_else(|| "a folder".into())
}

/// The paper an op is on.
fn paper_of_op(op: &Op) -> Option<&str> {
    Some(match &op.kind {
        OpKind::AddPaper { paper, .. }
        | OpKind::SetMeta { paper, .. }
        | OpKind::SetRead { paper, .. }
        | OpKind::SetReadingViewRemake { paper, .. }
        | OpKind::SetStarred { paper, .. }
        | OpKind::SetMustRead { paper, .. }
        | OpKind::Tag { paper, .. }
        | OpKind::Member { paper, .. }
        | OpKind::SetTrashed { paper, .. }
        | OpKind::AnnotationDelete { paper, .. }
        | OpKind::SetAdded { paper, .. }
        | OpKind::PdfAttached { paper, .. }
        | OpKind::DeletePaper { paper, .. } => paper,
        OpKind::AnnotationUpsert { annotation } => &annotation.paper_id,
        OpKind::LinkUpsert { link } => &link.from_paper,
        _ => return None,
    })
}

/// The paper a change is on: its op's, or for a link deleted, the paper the link was from.
fn paper_of(e: &Entry) -> Option<&str> {
    paper_of_op(&e.op).or(match &e.before {
        Before::Link(Some(l)) => Some(l.from_paper.as_str()),
        _ => None,
    })
}

/// (summary, before, after) of a change.
fn describe(e: &Entry, st: &State, title: &str, folders: &BTreeMap<String, String>) -> (String, String, String) {
    let t = format!("“{}”", short(title, 80));
    let yes_no = |b: bool, yes: &str, no: &str| if b { yes.to_string() } else { no.to_string() };
    match (&e.op.kind, &e.before) {
        (OpKind::AddPaper { .. }, _) => (format!("Added {t}"), String::new(), "In the library".into()),
        (OpKind::SetReadingViewRemake { reason: Some(reason), .. }, _) =>
            (format!("Asked to remake the reading view of {t}"), String::new(), reason.clone()),
        (OpKind::SetMeta { meta, .. }, Before::Meta(old)) => {
            let d = meta_diff(old, meta);
            let b = d.iter().map(|(k, v, _)| format!("{}: {}", field_label(k), value_text(v))).collect::<Vec<_>>().join("\n");
            let a = d.iter().map(|(k, _, w)| format!("{}: {}", field_label(k), value_text(w))).collect::<Vec<_>>().join("\n");
            (format!("Changed the details of {t}"), b, a)
        }
        (OpKind::SetRead { read, .. }, _) => (format!("Marked {t} {}", yes_no(*read, "read", "unread")), yes_no(!read, "Read", "Unread"), yes_no(*read, "Read", "Unread")),
        (OpKind::SetStarred { starred, .. }, _) => {
            (yes_no(*starred, &format!("Starred {t}"), &format!("Unstarred {t}")), yes_no(!starred, "Starred", "Not starred"), yes_no(*starred, "Starred", "Not starred"))
        }
        (OpKind::SetMustRead { must_read, .. }, _) => (
            yes_no(*must_read, &format!("Put {t} on Must Read"), &format!("Took {t} off Must Read")),
            yes_no(!must_read, "On Must Read", "Not on Must Read"),
            yes_no(*must_read, "On Must Read", "Not on Must Read"),
        ),
        (OpKind::Tag { tag, present, .. }, _) => (
            yes_no(*present, &format!("Added the tag “{tag}” to {t}"), &format!("Took the tag “{tag}” off {t}")),
            yes_no(!present, &format!("Tagged “{tag}”"), "Not tagged"),
            yes_no(*present, &format!("Tagged “{tag}”"), "Not tagged"),
        ),
        (OpKind::Member { collection, present, .. }, _) => {
            let f = folder_name(st, collection, folders);
            (
                yes_no(*present, &format!("Put {t} in the folder “{f}”"), &format!("Took {t} out of the folder “{f}”")),
                yes_no(!present, &format!("In “{f}”"), &format!("Not in “{f}”")),
                yes_no(*present, &format!("In “{f}”"), &format!("Not in “{f}”")),
            )
        }
        (OpKind::SetTrashed { trashed, .. }, _) => (
            yes_no(*trashed, &format!("Moved {t} to Recently Deleted"), &format!("Put back {t}")),
            yes_no(!trashed, "In Recently Deleted", "In the library"),
            yes_no(*trashed, "In Recently Deleted", "In the library"),
        ),
        (OpKind::CollectionUpsert { name, parent, .. }, Before::Folder(old)) => match old {
            None => (format!("Made the folder “{name}”"), String::new(), name.clone()),
            Some((n, _)) if n != name => (format!("Renamed the folder “{n}” to “{name}”"), n.clone(), name.clone()),
            Some((_, p)) => {
                let place = |p: &Option<String>| p.as_ref().map(|p| format!("In “{}”", folder_name(st, p, folders))).unwrap_or_else(|| "At the top".into());
                (format!("Moved the folder “{name}”"), place(p), place(parent))
            }
        },
        (OpKind::CollectionDelete { .. }, Before::DeletedFolder(name, _, papers)) => {
            (format!("Deleted the folder “{name}”"), format!("{name} ({} papers)", papers.len()), String::new())
        }
        (OpKind::AnnotationUpsert { annotation }, Before::Ann(old)) => match old {
            None => (format!("Added a {} to {t}", ann_kind(annotation)), String::new(), ann_text(annotation)),
            Some(o) => (format!("Changed a {} on {t}", ann_kind(annotation)), ann_text(o), ann_text(annotation)),
        },
        (OpKind::AnnotationDelete { .. }, Before::Ann(Some(o))) => (format!("Deleted a {} on {t}", ann_kind(o)), ann_text(o), String::new()),
        (OpKind::DeletePaper { .. }, _) => (format!("Deleted {t} for good"), "In the library".into(), String::new()),
        (OpKind::LinkUpsert { link }, Before::Link(old)) => match old {
            None => (format!("Linked a finding in {t} to another"), String::new(), link_text(link, st)),
            Some(o) => (format!("Changed a link of a finding in {t}"), link_text(o, st), link_text(link, st)),
        },
        (OpKind::LinkDelete { .. }, Before::Link(Some(o))) => (format!("Deleted a link of a finding in {t}"), link_text(o, st), String::new()),
        (OpKind::SetAdded { added, .. }, Before::Added(was)) => {
            let day = |ms: i64| format!("Date added: {}", crate::foryou::time::utc_date(ms));
            (format!("Changed the date added of {t}"), day(*was), day(*added))
        }
        (OpKind::PdfAttached { name, size, replaced, .. }, _) => {
            let after = format!("{name} ({})", crate::agent_pdf::size_text(*size));
            match replaced {
                None => (format!("Attached a PDF to {t}"), "No PDF".into(), after),
                Some(k) => (format!("Replaced the PDF of {t}"), format!("The PDF it had ({}), kept as {}", crate::agent_pdf::size_text(k.size), k.file), after),
            }
        }
        _ => (String::new(), String::new(), String::new()),
    }
}

/// The ops that undo `e` now, or why it can't be undone.
fn undo_ops(e: &Entry, st: &State) -> std::result::Result<Vec<OpKind>, String> {
    const CHANGED: &str = "It has changed since";
    let gone = |id: &str| if st.deleted.contains(id) { "The paper has been deleted".to_string() } else { "The paper isn't in the library".to_string() };
    let paper_now = |id: &str| now_paper(st, id).ok_or_else(|| gone(id));
    match (&e.op.kind, &e.before) {
        (OpKind::AddPaper { paper, .. }, _) => {
            if st.papers.contains_key(paper) {
                Ok(vec![OpKind::SetTrashed { paper: paper.clone(), trashed: true }])
            } else if st.trashed.contains_key(paper) {
                Err("It is in Recently Deleted already".into())
            } else {
                Err(gone(paper))
            }
        }
        (OpKind::SetReadingViewRemake { paper, request, .. }, _) => {
            if paper_now(paper)?.reading_view_remake.as_ref() != Some(request) {
                return Err("The request is no longer pending".into());
            }
            Ok(vec![OpKind::SetReadingViewRemake { paper: paper.clone(), request: request.clone(), reason: None }])
        }
        (OpKind::SetMeta { paper, meta }, Before::Meta(old)) => {
            let cur = &paper_now(paper)?.meta;
            let mut now = serde_json::to_value(cur).map_err(|e| e.to_string())?;
            let after = serde_json::to_value(meta).map_err(|e| e.to_string())?;
            let before = serde_json::to_value(old).map_err(|e| e.to_string())?;
            for (k, _, _) in meta_diff(old, meta) {
                if now.get(&k) != after.get(&k) {
                    return Err(format!("Its {} changed since", field_label(&k).to_lowercase()));
                }
                if let (Some(o), Some(v)) = (now.as_object_mut(), before.get(&k)) {
                    o.insert(k.clone(), v.clone());
                }
            }
            let meta: PaperMeta = serde_json::from_value(now).map_err(|e| e.to_string())?;
            Ok(vec![OpKind::SetMeta { paper: paper.clone(), meta }])
        }
        (OpKind::SetRead { paper, read }, _) => {
            if paper_now(paper)?.read != *read {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::SetRead { paper: paper.clone(), read: !read }])
        }
        (OpKind::SetStarred { paper, starred }, _) => {
            if paper_now(paper)?.starred != *starred {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::SetStarred { paper: paper.clone(), starred: !starred }])
        }
        (OpKind::SetMustRead { paper, must_read }, _) => {
            if paper_now(paper)?.must_read != *must_read {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::SetMustRead { paper: paper.clone(), must_read: !must_read }])
        }
        (OpKind::Tag { paper, tag, present }, _) => {
            if paper_now(paper)?.tags.contains(tag) != *present {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::Tag { paper: paper.clone(), tag: tag.clone(), present: !present }])
        }
        (OpKind::Member { collection, paper, present }, _) => {
            if !st.collections.contains_key(collection) {
                return Err("The folder has been deleted".into());
            }
            if paper_now(paper)?.collections.contains(collection) != *present {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::Member { collection: collection.clone(), paper: paper.clone(), present: !present }])
        }
        (OpKind::SetTrashed { paper, trashed }, _) => {
            let now = st.trashed.contains_key(paper);
            if !now && !st.papers.contains_key(paper) {
                return Err(gone(paper));
            }
            if now != *trashed {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::SetTrashed { paper: paper.clone(), trashed: !trashed }])
        }
        (OpKind::CollectionUpsert { id, name, parent }, Before::Folder(old)) => {
            if st.collections.get(id) != Some(&(name.clone(), parent.clone())) {
                return Err(CHANGED.into());
            }
            match old {
                None => {
                    let n = st.papers.values().filter(|p| p.collections.contains(id)).count();
                    if n > 0 {
                        return Err(format!("The folder has {n} paper{} in it now", if n == 1 { "" } else { "s" }));
                    }
                    if st.collections.values().any(|c| c.1.as_deref() == Some(id.as_str())) {
                        return Err("The folder has folders in it now".into());
                    }
                    Ok(vec![OpKind::CollectionDelete { id: id.clone() }])
                }
                Some((n, p)) => {
                    if p != parent {
                        st.check_parent(id, p.as_deref()).map_err(|e| e.to_string())?;
                    }
                    Ok(vec![OpKind::CollectionUpsert { id: id.clone(), name: n.clone(), parent: p.clone() }])
                }
            }
        }
        (OpKind::CollectionDelete { id }, Before::DeletedFolder(name, parent, papers)) => {
            if st.collections.contains_key(id) {
                return Err(CHANGED.into());
            }
            let mut ops = vec![OpKind::CollectionUpsert { id: id.clone(), name: name.clone(), parent: parent.clone() }];
            for p in papers.iter().filter(|p| st.papers.contains_key(*p) || st.trashed.contains_key(*p)) {
                ops.push(OpKind::Member { collection: id.clone(), paper: p.clone(), present: true });
            }
            Ok(ops)
        }
        (OpKind::AnnotationUpsert { annotation }, Before::Ann(old)) => {
            paper_now(&annotation.paper_id)?;
            match now_ann(st, &annotation.paper_id, &annotation.id) {
                Some(cur) if same_annotation(cur, annotation) => {}
                _ => return Err(CHANGED.into()),
            }
            Ok(vec![match old {
                None => OpKind::AnnotationDelete { paper: annotation.paper_id.clone(), id: annotation.id.clone() },
                Some(o) => OpKind::AnnotationUpsert { annotation: Annotation { modified: now_ms(), ..o.clone() } },
            }])
        }
        (OpKind::AnnotationDelete { paper, id }, Before::Ann(Some(o))) => {
            paper_now(paper)?;
            if now_ann(st, paper, id).is_some() {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::AnnotationUpsert { annotation: Annotation { modified: now_ms(), ..o.clone() } }])
        }
        (OpKind::LinkUpsert { link }, Before::Link(old)) => {
            // only while the link is as the agent left it: a link the user changed since (or that
            // merging duplicates moved to other highlights) is theirs now
            match st.links.get(&link.id) {
                Some(cur) if same_link(cur, link) => {}
                _ => return Err(CHANGED.into()),
            }
            Ok(vec![match old {
                None => OpKind::LinkDelete { id: link.id.clone() },
                Some(o) => {
                    link_ends_there(st, o)?;
                    OpKind::LinkUpsert { link: FindingLink { modified: now_ms(), ..o.clone() } }
                }
            }])
        }
        (OpKind::LinkDelete { id }, Before::Link(Some(o))) => {
            // not when the two have been linked again since, under this id or another
            let pair = |l: &FindingLink| {
                (l.from_highlight == o.from_highlight && l.to_highlight == o.to_highlight) || (l.from_highlight == o.to_highlight && l.to_highlight == o.from_highlight)
            };
            if st.links.contains_key(id) || st.links.values().any(pair) {
                return Err(CHANGED.into());
            }
            link_ends_there(st, o)?;
            Ok(vec![OpKind::LinkUpsert { link: FindingLink { modified: now_ms(), ..o.clone() } }])
        }
        (OpKind::SetAdded { paper, added }, Before::Added(was)) => {
            if paper_now(paper)?.date_added() != *added {
                return Err("Its date added changed since".into());
            }
            Ok(vec![OpKind::SetAdded { paper: paper.clone(), added: *was }])
        }
        (OpKind::DeletePaper { .. }, _) => Err("Deleted for good: it can't be undone".into()),
        // files, not ops: `pdf_undo`
        _ => Err("It can't be undone".into()),
    }
}

/// What undoing an attached PDF does to the paper's files.
#[derive(Debug, PartialEq)]
enum PdfUndo {
    /// The paper had no PDF: the attached one is taken away.
    Remove { pdf: std::path::PathBuf },
    /// The PDF it had is put back in its place (the attached one goes).
    PutBack { kept: std::path::PathBuf, pdf: std::path::PathBuf },
}

/// What undoing a PDF an agent attached (`PdfAttached`) would do now, or why it can't: only while
/// the paper's PDF is the one attached (size and fingerprint), on this device, with no highlight
/// or note made in it and no Pencil drawing changed since, and the PDF it replaced is still kept.
fn pdf_undo(e: &Entry, st: &State, store: &Store) -> std::result::Result<PdfUndo, String> {
    const NOT_HERE: &str = "isn't on this device yet: open the paper in Lunta so it is downloaded, then undo again";
    let OpKind::PdfAttached { paper, size, fingerprint, replaced, .. } = &e.op.kind else {
        return Err("It can't be undone".into());
    };
    if now_paper(st, paper).is_none() {
        return Err(if st.deleted.contains(paper) { "The paper has been deleted".into() } else { "The paper isn't in the library".into() });
    }
    let dir = store.checked_dir(paper).map_err(|_| "The paper's folder is a link to another place, so Lunta doesn't change files in it".to_string())?;
    let pdf = match store.local_file(paper, FileKind::Pdf) {
        Some(p) => p,
        None if store.has_file(paper, FileKind::Pdf) => return Err(format!("The PDF {NOT_HERE}")),
        None => return Err("The PDF has been removed since".into()),
    };
    let same = |p: &std::path::Path, n: u64, f: &str| -> std::result::Result<bool, String> {
        // the size first: no need to read a file of another size
        if std::fs::metadata(p).map(|m| m.len()).map_err(|e| format!("Lunta couldn't read the PDF ({e})"))? != n {
            return Ok(false);
        }
        let (m, g) = crate::agent_pdf::fingerprint_file(p).map_err(|e| format!("Lunta couldn't read the PDF ({e})"))?;
        Ok(m == n && g == f)
    };
    if !same(&pdf, *size, fingerprint)? {
        return Err("The PDF has been replaced since".into());
    }
    // made in this PDF since it was attached (the agent's own, in the same run, are undone first)
    let anns: Vec<Annotation> = st
        .annotations
        .get(paper)
        .or_else(|| st.trashed.get(paper).map(|t| &t.annotations))
        .map(|m| m.values().filter(|a| a.created >= e.op.at).cloned().collect())
        .unwrap_or_default();
    if crate::attachments::pdf_marks(&anns) > 0 {
        return Err("Highlights or notes were made in this PDF since".into());
    }
    if drawn_since(&dir, e.op.at) {
        return Err("Pencil drawings were made on this PDF since".into());
    }
    match replaced {
        None => Ok(PdfUndo::Remove { pdf }),
        Some(k) => {
            if !crate::agent_pdf::is_kept_name(&k.file) {
                return Err("It can't be undone".into());
            }
            let kept = dir.join(&k.file);
            match std::fs::symlink_metadata(&kept) {
                Ok(m) if m.file_type().is_file() => {}
                Ok(_) => return Err("The PDF it replaced isn't a plain file now".into()),
                Err(_) if store.paper_files(paper).contains_key(&k.file) => return Err(format!("The PDF it replaced {NOT_HERE}")),
                Err(_) => return Err("The PDF it replaced is gone".into()),
            }
            if !same(&kept, k.size, &k.fingerprint)? {
                return Err("The PDF it replaced has changed since".into());
            }
            Ok(PdfUndo::PutBack { kept, pdf })
        }
    }
}

/// A Pencil drawing ("ink-page-<n>.drawing") in the paper's folder changed at or after `at` (ms).
fn drawn_since(dir: &std::path::Path, at: i64) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    rd.filter_map(|e| e.ok()).any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.starts_with("ink-page-")
            && n.ends_with(".drawing")
            && e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .is_some_and(|d| d.as_millis() as i64 >= at)
    })
}

fn do_pdf_undo(u: PdfUndo) -> std::result::Result<(), String> {
    match u {
        PdfUndo::Remove { pdf } => std::fs::remove_file(&pdf).map_err(|e| format!("Lunta couldn't take the PDF away ({e})")),
        // a rename within the folder: the PDF is the one or the other, never half of either
        PdfUndo::PutBack { kept, pdf } => std::fs::rename(&kept, &pdf).map_err(|e| format!("Lunta couldn't put the PDF back ({e})")),
    }
}

/// Whether the change can be undone now: by ops, or for an attached PDF by its files.
fn undoable(e: &Entry, st: &State, store: &Store) -> bool {
    match &e.op.kind {
        OpKind::PdfAttached { .. } => pdf_undo(e, st, store).is_ok(),
        _ => undo_ops(e, st).is_ok(),
    }
}

/// Both highlights of a link to put back are still there (in the library or Recently Deleted).
fn link_ends_there(st: &State, l: &FindingLink) -> std::result::Result<(), String> {
    for (p, h) in [(&l.from_paper, &l.from_highlight), (&l.to_paper, &l.to_highlight)] {
        if now_paper(st, p).is_none() {
            return Err(if st.deleted.contains(p.as_str()) { "A paper of the link has been deleted".into() } else { "A paper of the link isn't in the library".into() });
        }
        if now_ann(st, p, h).is_none() {
            return Err("A highlight of the link has been deleted".into());
        }
    }
    Ok(())
}

/// Changes one agent made close together (`gap` ms or less apart) are one run: runs newest
/// first, their changes in the order they were made.
pub fn group_runs(mut changes: Vec<AgentChange>, gap: i64) -> Vec<AgentRun> {
    changes.sort_by(|a, b| (&a.agent, a.at).cmp(&(&b.agent, b.at)));
    let mut runs: Vec<AgentRun> = vec![];
    for c in changes {
        match runs.last_mut() {
            Some(r) if r.agent == c.agent && c.at - r.end <= gap => {
                r.end = c.at;
                r.changes.push(c);
            }
            _ => runs.push(AgentRun { id: c.id.clone(), agent: c.agent.clone(), start: c.at, end: c.at, summary: String::new(), changes: vec![c], can_undo: false }),
        }
    }
    for r in &mut runs {
        r.can_undo = r.changes.iter().any(|c| c.state == AgentChangeState::CanUndo);
        r.summary = run_summary(&r.changes);
    }
    runs.sort_by(|a, b| b.end.cmp(&a.end));
    runs
}

fn kind_of(op: &OpKind) -> &'static str {
    match op {
        OpKind::AddPaper { .. } => "added",
        OpKind::SetReadingViewRemake { .. } => "remake",
        OpKind::SetMeta { .. } | OpKind::SetAdded { .. } => "details",
        OpKind::Tag { .. } => "tag",
        OpKind::Member { .. } => "folder",
        OpKind::SetRead { .. } | OpKind::SetStarred { .. } | OpKind::SetMustRead { .. } => "mark",
        OpKind::AnnotationUpsert { .. } | OpKind::AnnotationDelete { .. } => "note",
        OpKind::SetTrashed { .. } | OpKind::DeletePaper { .. } => "deleted",
        OpKind::LinkUpsert { .. } | OpKind::LinkDelete { .. } => "link",
        OpKind::PdfAttached { .. } => "pdf",
        _ => "folders",
    }
}

/// "Added 2 papers, tagged 3 papers, 1 note or highlight"
fn run_summary(changes: &[AgentChange]) -> String {
    let papers = |n: usize| format!("{n} paper{}", if n == 1 { "" } else { "s" });
    let mut parts = vec![];
    for (kind, words) in [
        ("added", "added"),
        ("details", "changed the details of"),
        ("tag", "tagged"),
        ("folder", "filed"),
        ("mark", "marked"),
        ("deleted", "deleted or put back"),
        ("remake", "requested new reading views for"),
        ("pdf", "gave a PDF to"),
    ] {
        let ids: BTreeSet<&str> = changes.iter().filter(|c| c.kind == kind).map(|c| c.paper_id.as_str()).collect();
        if !ids.is_empty() {
            parts.push(format!("{words} {}", papers(ids.len())));
        }
    }
    let n = changes.iter().filter(|c| c.kind == "note").count();
    if n > 0 {
        parts.push(if n == 1 { "1 note or highlight".to_string() } else { format!("{n} notes or highlights") });
    }
    let n = changes.iter().filter(|c| c.kind == "link").count();
    if n > 0 {
        parts.push(format!("{n} link{}", if n == 1 { "" } else { "s" }));
    }
    let n = changes.iter().filter(|c| c.kind == "folders").count();
    if n > 0 {
        parts.push(format!("{n} folder change{}", if n == 1 { "" } else { "s" }));
    }
    let s = parts.join(", ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl Library {
    /// The agents' changes with how each stands now (all of them, oldest first).
    fn agent_change_list(&self) -> Result<(Vec<AgentChange>, Vec<Entry>)> {
        let mut g = self.inner.lock().unwrap();
        let ops = g.store.read_ops(false)?;
        // folder names as they last were, for changes to folders deleted since
        let mut folders = BTreeMap::new();
        let mut titles = BTreeMap::new();
        for op in &ops {
            match &op.kind {
                OpKind::CollectionUpsert { id, name, .. } => {
                    folders.insert(id.clone(), name.clone());
                }
                OpKind::AddPaper { paper, meta } | OpKind::SetMeta { paper, meta } if !meta.title.is_empty() => {
                    titles.insert(paper.clone(), meta.title.clone());
                }
                _ => {}
            }
        }
        let (entries, undone) = gather(ops);
        let st = &g.state;
        let list = entries
            .iter()
            .map(|e| {
                let paper_id = paper_of(e).unwrap_or("").to_string();
                let title = now_paper(st, &paper_id).map(|p| p.meta.title.clone()).filter(|t| !t.is_empty()).or_else(|| titles.get(&paper_id).cloned()).unwrap_or_else(|| {
                    if paper_id.is_empty() {
                        String::new()
                    } else {
                        "Untitled".into()
                    }
                });
                let (summary, before, after) = describe(e, st, &title, &folders);
                let state = if undone.contains(&e.id) {
                    AgentChangeState::Undone
                } else if matches!(e.op.kind, OpKind::DeletePaper { .. }) {
                    AgentChangeState::CantUndo
                } else if undoable(e, st, &g.store) {
                    AgentChangeState::CanUndo
                } else {
                    AgentChangeState::ChangedSince
                };
                AgentChange { id: e.id.clone(), at: e.op.at, agent: e.op.device.clone(), paper_id, paper_title: title, kind: kind_of(&e.op.kind).into(), summary, before, after, state }
            })
            .collect();
        drop(g);
        Ok((list, entries))
    }
}

#[uniffi::export]
impl Library {
    /// Whether an agent has a change log in this library (cheap: the logs' names only), for
    /// showing Agent Changes only where it has something.
    pub fn has_agent_changes(&self) -> bool {
        let g = self.inner.lock().unwrap();
        std::fs::read_dir(g.store.root.join("ops"))
            .map(|rd| rd.filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("agent-")))
            .unwrap_or(false)
    }

    /// What AI agents changed in the library (their own change logs), in runs: the newest
    /// `max_runs` (0: all), newest first.
    pub fn agent_changes(&self, max_runs: u32) -> Result<Vec<AgentRun>> {
        let (list, _) = self.agent_change_list()?;
        let mut runs = group_runs(list, RUN_GAP_MS);
        if max_runs > 0 {
            runs.truncate(max_runs as usize);
        }
        Ok(runs)
    }

    /// Undoes these agent changes (ids from `agent_changes`) by writing, as this device, what was
    /// there before, newest change first; changes that have changed again since, or are undone
    /// already, are left and reported.
    pub fn undo_agent_changes(&self, ids: Vec<String>) -> Result<AgentUndoResult> {
        let (list, entries) = self.agent_change_list()?;
        let want: BTreeSet<&str> = ids.iter().map(|s| s.as_str()).collect();
        // newest first (the entries are in the order the logs are replayed)
        let picked: Vec<(&Entry, &AgentChange)> =
            entries.iter().zip(list.iter()).filter(|(e, _)| want.contains(e.id.as_str())).rev().collect();
        let mut out = AgentUndoResult::default();
        let skip = |c: &AgentChange, reason: &str| AgentUndoSkip { id: c.id.clone(), summary: c.summary.clone(), reason: reason.into() };
        {
            let mut g = self.inner.lock().unwrap();
            for (e, c) in picked {
                if c.state == AgentChangeState::Undone {
                    out.skipped.push(skip(c, "Undone already"));
                    continue;
                }
                if let OpKind::PdfAttached { .. } = &e.op.kind {
                    // files, checked against the library as it is after the newer undos
                    match pdf_undo(e, &g.state, &g.store).and_then(do_pdf_undo) {
                        Ok(()) => out.undone.push(e.id.clone()),
                        Err(reason) => out.skipped.push(skip(c, &reason)),
                    }
                    continue;
                }
                match undo_ops(e, &g.state) {
                    Ok(ops) => {
                        for op in ops {
                            g.write(op)?;
                        }
                        out.undone.push(e.id.clone());
                    }
                    Err(reason) => out.skipped.push(skip(c, &reason)),
                }
            }
            if !out.undone.is_empty() {
                g.write(OpKind::AgentUndone { changes: out.undone.clone() })?;
            }
        }
        for id in want.iter().filter(|id| !entries.iter().any(|e| e.id == **id)) {
            out.skipped.push(AgentUndoSkip { id: id.to_string(), summary: String::new(), reason: "Not an agent change in this library".into() });
        }
        if !out.undone.is_empty() {
            self.reindex()?;
        }
        Ok(out)
    }

    /// Undoes every change of a run (`AgentRun::id`) that can be undone.
    pub fn undo_agent_run(&self, run: String) -> Result<AgentUndoResult> {
        let runs = self.agent_changes(0)?;
        let r = runs.into_iter().find(|r| r.id == run).ok_or_else(|| CoreError::NotFound(run.clone()))?;
        self.undo_agent_changes(r.changes.into_iter().map(|c| c.id).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("lunta-agent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d.join("lib")
    }

    fn open(root: &std::path::Path, device: &str) -> Arc<Library> {
        let cache = root.parent().unwrap().join(format!("cache-{device}"));
        Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), device.into()).unwrap()
    }

    fn meta(title: &str) -> PaperMeta {
        PaperMeta { title: title.into(), authors: vec!["Ada Lovelace".into()], date: "2020".into(), journal: "Notes".into(), ..Default::default() }
    }

    /// The logs order ops of the same millisecond by device: keep the user's and the agent's apart.
    fn pause() {
        std::thread::sleep(std::time::Duration::from_millis(3));
    }

    fn all(lib: &Library) -> Vec<AgentChange> {
        lib.agent_changes(0).unwrap().into_iter().flat_map(|r| r.changes).collect()
    }

    #[test]
    fn undo_move_respects_a_later_manual_move_of_the_old_parent() {
        let root = tmp();
        let mac = open(&root, "mac");
        let a = mac.create_collection("A".into(), None).unwrap();
        let b = mac.create_collection("B".into(), Some(a.id.clone())).unwrap();
        pause();
        let agent = open(&root, "agent-test");
        agent.move_collection(b.id.clone(), None).unwrap();
        mac.refresh().unwrap();
        let change = all(&mac).remove(0);
        assert_eq!(change.state, AgentChangeState::CanUndo);
        pause();
        mac.move_collection(a.id.clone(), Some(b.id.clone())).unwrap();
        let result = mac.undo_agent_changes(vec![change.id]).unwrap();
        assert_eq!(result.skipped.len(), 1);
        assert!(result.undone.is_empty());
        assert!(mac.collections().iter().any(|c| c.id == b.id && c.parent.is_none()));
    }

    #[test]
    fn lists_agent_changes_with_before_and_after() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = mac.add_paper(meta("Notes on the engine"), None, None, None).unwrap();
        mac.set_tag(p.id.clone(), "mine".into(), true).unwrap();

        assert!(!mac.has_agent_changes());
        pause();
        let agent = open(&root, "agent-1234abcd");
        agent.set_tag(p.id.clone(), "review".into(), true).unwrap();
        agent.set_read(p.id.clone(), true).unwrap();
        let mut m = agent.paper(p.id.clone()).unwrap().meta;
        m.title = "Notes on the analytical engine".into();
        m.date = "2021".into();
        agent.update_meta(p.id.clone(), m).unwrap();
        let q = agent.add_paper(meta("A second paper"), None, None, None).unwrap();
        let note = agent
            .save_annotation(Annotation {
                id: String::new(), paper_id: p.id.clone(), kind: AnnotationKind::Note, color: "agent".into(), location: String::new(),
                position: String::new(), quote: String::new(), prefix: String::new(), suffix: String::new(), note: "Key paper for chapter 2".into(),
                created: 0, modified: 0, spans: String::new(),
            })
            .unwrap();

        mac.refresh().unwrap();
        assert!(mac.has_agent_changes());
        let runs = mac.agent_changes(0).unwrap();
        assert_eq!(runs.len(), 1, "one run: {runs:?}");
        let r = &runs[0];
        assert_eq!(r.agent, "agent-1234abcd");
        assert!(r.can_undo);
        let s: Vec<&str> = r.changes.iter().map(|c| c.summary.as_str()).collect();
        assert_eq!(s[0], "Added the tag “review” to “Notes on the analytical engine”");
        assert!(s.contains(&"Marked “Notes on the analytical engine” read"), "{s:?}");
        assert!(s.contains(&"Changed the details of “Notes on the analytical engine”"), "{s:?}");
        assert!(s.contains(&"Added “A second paper”"), "{s:?}");
        assert!(s.contains(&"Added a note to “Notes on the analytical engine”"), "{s:?}");
        // the user's own tag, and the agent's citation keys, aren't listed
        assert_eq!(r.changes.len(), 5, "{s:?}");
        let meta_change = r.changes.iter().find(|c| c.kind == "details").unwrap();
        assert_eq!(meta_change.before, "Title: Notes on the engine\nDate: 2020");
        assert_eq!(meta_change.after, "Title: Notes on the analytical engine\nDate: 2021");
        let read = r.changes.iter().find(|c| c.kind == "mark").unwrap();
        assert_eq!((read.before.as_str(), read.after.as_str()), ("Unread", "Read"));
        assert!(r.changes.iter().all(|c| c.state == AgentChangeState::CanUndo));
        assert!(r.changes.iter().any(|c| c.paper_id == q.id));
        assert!(r.changes.iter().any(|c| c.after.contains("Key paper")));
        assert_eq!(r.summary, "Added 1 paper, changed the details of 1 paper, tagged 1 paper, marked 1 paper, 1 note or highlight");
        let _ = note;
    }

    #[test]
    fn undoes_one_change_and_a_whole_run_as_the_user() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = mac.add_paper(meta("Engine"), None, None, None).unwrap();
        pause();
        let agent = open(&root, "agent-1");
        agent.set_tag(p.id.clone(), "review".into(), true).unwrap();
        agent.set_starred(p.id.clone(), true).unwrap();
        let f = agent.create_collection("Chapter 2".into(), None).unwrap();
        agent.set_membership(f.id.clone(), p.id.clone(), true).unwrap();
        let q = agent.add_paper(meta("Added by the agent"), None, None, None).unwrap();
        let mut m = agent.paper(p.id.clone()).unwrap().meta;
        m.journal = "Wrong journal".into();
        agent.update_meta(p.id.clone(), m).unwrap();
        mac.refresh().unwrap();

        // one change
        let star = all(&mac).into_iter().find(|c| c.summary.starts_with("Starred")).unwrap();
        let res = mac.undo_agent_changes(vec![star.id.clone()]).unwrap();
        assert_eq!(res.undone, vec![star.id.clone()]);
        assert!(!mac.paper(p.id.clone()).unwrap().starred);
        assert_eq!(all(&mac).iter().find(|c| c.id == star.id).unwrap().state, AgentChangeState::Undone);
        // the agent's log is as it was: the undo is the user's
        let agent_log = std::fs::read_to_string(root.join("ops/agent-1.jsonl")).unwrap();
        assert!(!agent_log.contains("agent_undone"));
        let mac_log = std::fs::read_to_string(root.join("ops/mac.jsonl")).unwrap();
        assert!(mac_log.contains("\"op\":\"agent_undone\""));

        // the whole run: the rest
        let run = mac.agent_changes(0).unwrap().remove(0);
        let res = mac.undo_agent_run(run.id.clone()).unwrap();
        assert_eq!(res.undone.len(), 5, "{res:?}");
        assert_eq!(res.skipped.len(), 1); // the star, undone already
        let paper = mac.paper(p.id.clone()).unwrap();
        assert!(paper.tags.is_empty());
        assert!(paper.collections.is_empty());
        assert_eq!(paper.meta.journal, "Notes");
        assert!(mac.collections().is_empty(), "the folder it made is gone");
        assert!(mac.paper(q.id.clone()).is_none());
        assert_eq!(mac.trashed_papers().len(), 1, "the paper it added is in Recently Deleted, not deleted");
        assert!(mac.agent_changes(0).unwrap()[0].changes.iter().all(|c| c.state == AgentChangeState::Undone));
        assert!(!mac.agent_changes(0).unwrap()[0].can_undo);

        // another device sees the same
        let phone = open(&root, "phone");
        assert!(phone.agent_changes(0).unwrap()[0].changes.iter().all(|c| c.state == AgentChangeState::Undone));
        assert!(phone.paper(p.id).unwrap().tags.is_empty());
    }

    #[test]
    fn leaves_what_the_user_changed_since() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = mac.add_paper(meta("Engine"), None, None, None).unwrap();
        pause();
        let agent = open(&root, "agent-1");
        agent.set_tag(p.id.clone(), "review".into(), true).unwrap();
        let mut m = agent.paper(p.id.clone()).unwrap().meta;
        m.title = "Engine (agent)".into();
        m.journal = "Agent journal".into();
        agent.update_meta(p.id.clone(), m).unwrap();
        agent.set_must_read(p.id.clone(), true).unwrap();
        mac.refresh().unwrap();

        // the user takes the tag off and fixes the title themselves; leaves the journal
        mac.set_tag(p.id.clone(), "review".into(), false).unwrap();
        let mut m = mac.paper(p.id.clone()).unwrap().meta;
        m.title = "Engine, fixed by me".into();
        mac.update_meta(p.id.clone(), m).unwrap();
        let changes = all(&mac);
        let tag = changes.iter().find(|c| c.kind == "tag").unwrap();
        assert_eq!(tag.state, AgentChangeState::ChangedSince);
        let details = changes.iter().find(|c| c.kind == "details").unwrap();
        assert_eq!(details.state, AgentChangeState::ChangedSince);

        let run = mac.agent_changes(0).unwrap().remove(0);
        let res = mac.undo_agent_run(run.id).unwrap();
        assert_eq!(res.undone.len(), 1, "only the Must Read: {res:?}");
        assert_eq!(res.skipped.len(), 2);
        assert!(res.skipped.iter().any(|s| s.reason == "It has changed since"));
        assert!(res.skipped.iter().any(|s| s.reason == "Its title changed since"));
        let paper = mac.paper(p.id.clone()).unwrap();
        assert_eq!(paper.meta.title, "Engine, fixed by me");
        assert_eq!(paper.meta.journal, "Agent journal", "a skipped change is left whole");
        assert!(!paper.must_read);
        assert!(paper.tags.is_empty());
    }

    #[test]
    fn details_the_user_did_not_touch_are_put_back() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = mac.add_paper(meta("Engine"), None, None, None).unwrap();
        pause();
        let agent = open(&root, "agent-1");
        let mut m = agent.paper(p.id.clone()).unwrap().meta;
        m.journal = "Agent journal".into();
        agent.update_meta(p.id.clone(), m).unwrap();
        mac.refresh().unwrap();
        let mut m = mac.paper(p.id.clone()).unwrap().meta;
        m.volume = "12".into();
        mac.update_meta(p.id.clone(), m).unwrap();
        let c = all(&mac).remove(0);
        assert_eq!(c.state, AgentChangeState::CanUndo);
        assert_eq!(mac.undo_agent_changes(vec![c.id]).unwrap().undone.len(), 1);
        let meta = mac.paper(p.id).unwrap().meta;
        assert_eq!((meta.journal.as_str(), meta.volume.as_str()), ("Notes", "12"));
    }

    #[test]
    fn a_run_that_changed_one_thing_twice_goes_back_to_before_it() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = mac.add_paper(meta("Engine"), None, None, None).unwrap();
        let a = mac
            .save_annotation(Annotation {
                id: String::new(), paper_id: p.id.clone(), kind: AnnotationKind::Note, color: "yellow".into(), location: String::new(),
                position: String::new(), quote: String::new(), prefix: String::new(), suffix: String::new(), note: "mine".into(),
                created: 0, modified: 0, spans: String::new(),
            })
            .unwrap();
        pause();
        let agent = open(&root, "agent-1");
        agent.save_annotation(Annotation { note: "first try".into(), ..a.clone() }).unwrap();
        agent.save_annotation(Annotation { note: "second try".into(), ..a.clone() }).unwrap();
        agent.delete_annotation(p.id.clone(), a.id.clone()).unwrap();
        mac.refresh().unwrap();
        let changes = all(&mac);
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].before, "mine");
        assert_eq!(changes[0].after, "first try");
        assert_eq!(changes[2].summary, "Deleted a note on “Engine”");
        // the earlier ones show as changed since (by the agent's own later change)
        assert_eq!(changes.iter().filter(|c| c.state == AgentChangeState::CanUndo).count(), 1);
        let run = mac.agent_changes(0).unwrap().remove(0);
        let res = mac.undo_agent_run(run.id).unwrap();
        assert_eq!(res.undone.len(), 3, "{res:?}");
        let now = mac.annotations(p.id.clone());
        assert_eq!(now.len(), 1);
        assert_eq!(now[0].note, "mine");
    }

    fn hl(lib: &Library, paper: &str, quote: &str) -> String {
        lib.save_annotation(Annotation {
            id: String::new(), paper_id: paper.into(), kind: AnnotationKind::Highlight, color: "yellow".into(), location: "epub".into(),
            position: "{}".into(), quote: quote.into(), prefix: String::new(), suffix: String::new(), note: String::new(),
            created: 0, modified: 0, spans: String::new(),
        })
        .unwrap()
        .id
    }

    /// Two papers with a highlight each, and a third highlight; the user's link between the first two.
    fn linked(root: &std::path::Path) -> (Arc<Library>, [String; 2], [String; 3], crate::links::FindingLink) {
        use crate::links::LinkRelation;
        let mac = open(root, "mac");
        let p = mac.add_paper(meta("Lactate rises"), None, None, None).unwrap().id;
        let q = mac.add_paper(meta("Lactate does not rise"), None, None, None).unwrap().id;
        let (a, b, c) = (hl(&mac, &p, "lactate rose threefold"), hl(&mac, &q, "no change in lactate"), hl(&mac, &q, "lactate unchanged at 24 h"));
        let l = mac.add_link(a.clone(), b.clone(), LinkRelation::Disagrees, "different assays".into()).unwrap();
        pause();
        (mac, [p, q], [a, b, c], l)
    }

    fn link_ops(root: &std::path::Path, device: &str) -> usize {
        std::fs::read_to_string(root.join(format!("ops/{device}.jsonl"))).unwrap_or_default().lines().filter(|l| l.contains("\"op\":\"link_")).count()
    }

    #[test]
    fn an_agent_link_the_same_as_there_writes_nothing_and_a_replacement_is_planned() {
        use crate::links::{LinkPlan, LinkRelation};
        let root = tmp();
        let (_mac, _, [a, b, c], mine) = linked(&root);
        let agent = open(&root, "agent-1");
        // the same, either way round, with or without its note
        for (x, y, note) in [(&a, &b, "different assays"), (&b, &a, ""), (&a, &b, " different assays ")] {
            let plan = agent.plan_link(x.clone(), y.clone(), LinkRelation::Disagrees, note.into()).unwrap();
            assert_eq!(plan, LinkPlan::Same(mine.clone()));
            assert_eq!(agent.apply_link_plan(&plan).unwrap(), mine);
            assert_eq!(agent.add_link(x.clone(), y.clone(), LinkRelation::Disagrees, note.into()).unwrap(), mine);
        }
        assert_eq!(link_ops(&root, "agent-1"), 0);
        assert!(all(&agent).is_empty());
        // another relation, note or (for extends) direction: a replacement, old and new
        for (x, y, r, note) in [(&a, &b, LinkRelation::Agrees, ""), (&a, &b, LinkRelation::Disagrees, "agent's reason"), (&a, &b, LinkRelation::Extends, "")] {
            match agent.plan_link(x.clone(), y.clone(), r, note.into()).unwrap() {
                LinkPlan::Replace { before, after } => {
                    assert_eq!(before, mine);
                    assert_eq!((after.id.as_str(), after.relation, after.created), (mine.id.as_str(), r, mine.created));
                    assert_eq!(after.note, if note.is_empty() { "different assays" } else { note });
                }
                p => panic!("{p:?}"),
            }
        }
        let e = agent.plan_link(b.clone(), a.clone(), LinkRelation::Extends, String::new()).unwrap();
        assert!(matches!(e, LinkPlan::Replace { .. }));
        assert!(matches!(agent.plan_link(a.clone(), c.clone(), LinkRelation::Agrees, String::new()).unwrap(), LinkPlan::New(_)));
        assert_eq!(link_ops(&root, "agent-1"), 0, "planning writes nothing");
    }

    #[test]
    fn a_plan_is_written_only_while_the_library_is_as_planned() {
        use crate::links::{LinkPlan, LinkRelation};
        let root = tmp();
        let (mac, [_, q], [a, b, c], _) = linked(&root);
        let agent = open(&root, "agent-1");
        let replace = agent.plan_link(a.clone(), b.clone(), LinkRelation::Agrees, String::new()).unwrap();
        let new = agent.plan_link(a.clone(), c.clone(), LinkRelation::Agrees, String::new()).unwrap();
        assert!(matches!(new, LinkPlan::New(_)));
        // meanwhile the user changes their link, and links the other pair themselves
        mac.update_link(replace.link().id.clone(), LinkRelation::Extends, "mine".into()).unwrap();
        mac.add_link(c.clone(), a.clone(), LinkRelation::Extends, String::new()).unwrap();
        agent.refresh().unwrap();
        assert!(agent.apply_link_plan(&replace).unwrap_err().to_string().contains("changed meanwhile"));
        assert!(agent.apply_link_plan(&new).unwrap_err().to_string().contains("changed meanwhile"));
        // a highlight deleted since the plan
        let d = hl(&mac, &q, "lactate at 48 h");
        agent.refresh().unwrap();
        let plan = agent.plan_link(a.clone(), d.clone(), LinkRelation::Agrees, String::new()).unwrap();
        mac.delete_annotation(q.clone(), d).unwrap();
        agent.refresh().unwrap();
        assert!(agent.apply_link_plan(&plan).is_err());
        assert_eq!(link_ops(&root, "agent-1"), 0);
        mac.refresh().unwrap();
        assert_eq!(mac.links_for(b.clone())[0].link.note, "mine");
    }

    #[test]
    fn undoing_an_agent_link_puts_back_the_link_that_was_there() {
        use crate::links::LinkRelation;
        let root = tmp();
        let (mac, _, [a, b, c], mine) = linked(&root);
        let agent = open(&root, "agent-1");
        // the user approved the replacement (written as planned), and the agent made a new link
        let plan = agent.plan_link(b.clone(), a.clone(), LinkRelation::Extends, "the agent's reason".into()).unwrap();
        agent.apply_link_plan(&plan).unwrap();
        agent.add_link(a.clone(), c.clone(), LinkRelation::Agrees, String::new()).unwrap();
        mac.refresh().unwrap();
        let changes = all(&mac);
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert!(changes.iter().all(|c| c.kind == "link" && c.state == AgentChangeState::CanUndo));
        assert_eq!(changes[0].summary, "Changed a link of a finding in “Lactate does not rise”");
        assert_eq!(changes[0].before, "“lactate rose threefold” (Lovelace 2020) disagrees with “no change in lactate” (Lovelace 2020) — different assays");
        assert!(changes[0].after.contains("extends") && changes[0].after.contains("the agent's reason"), "{}", changes[0].after);
        assert_eq!(changes[1].summary, "Linked a finding in “Lactate rises” to another");
        assert_eq!(mac.agent_changes(0).unwrap()[0].summary, "2 links");

        let run = mac.agent_changes(0).unwrap().remove(0);
        let res = mac.undo_agent_run(run.id).unwrap();
        assert_eq!(res.undone.len(), 2, "{res:?}");
        let links = mac.all_links();
        assert_eq!(links.len(), 1, "the agent's new link is gone");
        let back = &links[0].link;
        assert_eq!(
            (&back.id, &back.from_highlight, &back.to_highlight, back.relation, &back.note, back.created),
            (&mine.id, &mine.from_highlight, &mine.to_highlight, mine.relation, &mine.note, mine.created),
            "the user's link, whole, direction and all"
        );
        assert!(all(&mac).iter().all(|c| c.state == AgentChangeState::Undone));
        let phone = open(&root, "phone");
        assert_eq!(phone.links_for(a.clone())[0].link.note, "different assays");
    }

    #[test]
    fn undo_leaves_a_link_the_user_changed_since() {
        use crate::links::LinkRelation;
        let root = tmp();
        let (mac, _, [a, b, _], mine) = linked(&root);
        let agent = open(&root, "agent-1");
        let plan = agent.plan_link(a.clone(), b.clone(), LinkRelation::Agrees, "same cohort".into()).unwrap();
        agent.apply_link_plan(&plan).unwrap();
        mac.refresh().unwrap();
        pause();
        mac.update_link(mine.id.clone(), LinkRelation::Agrees, "same cohort, I checked".into()).unwrap();
        let c = all(&mac).remove(0);
        assert_eq!(c.state, AgentChangeState::ChangedSince);
        let res = mac.undo_agent_changes(vec![c.id]).unwrap();
        assert!(res.undone.is_empty());
        assert_eq!(res.skipped[0].reason, "It has changed since");
        assert_eq!(mac.links_for(a)[0].link.note, "same cohort, I checked");
    }

    #[test]
    fn undo_of_a_link_with_a_highlight_deleted() {
        use crate::links::LinkRelation;
        let root = tmp();
        let (mac, [_, q], [a, b, c], mine) = linked(&root);
        let agent = open(&root, "agent-1");
        let plan = agent.plan_link(a.clone(), b.clone(), LinkRelation::Agrees, String::new()).unwrap();
        agent.apply_link_plan(&plan).unwrap();
        agent.add_link(a.clone(), c.clone(), LinkRelation::Agrees, String::new()).unwrap();
        mac.refresh().unwrap();
        pause();
        mac.delete_annotation(q.clone(), b.clone()).unwrap();
        mac.delete_annotation(q.clone(), c.clone()).unwrap();
        // the replaced link can't be put back without its highlight; the new one is still taken away
        let changes = all(&mac);
        assert_eq!(changes[0].state, AgentChangeState::ChangedSince);
        assert_eq!(changes[1].state, AgentChangeState::CanUndo);
        let res = mac.undo_agent_changes(changes.iter().map(|c| c.id.clone()).collect()).unwrap();
        assert_eq!(res.undone, vec![changes[1].id.clone()]);
        assert_eq!(res.skipped[0].reason, "A highlight of the link has been deleted");
        let st_links: Vec<_> = { let g = mac.inner.lock().unwrap(); g.state.links.values().cloned().collect() };
        assert_eq!(st_links.len(), 1);
        assert_eq!(st_links[0].relation, LinkRelation::Agrees, "left as the agent wrote it");
        assert_eq!(st_links[0].id, mine.id);
    }

    #[test]
    fn undoing_a_link_an_agent_deleted() {
        use crate::links::LinkRelation;
        let root = tmp();
        let (mac, _, [a, b, _], mine) = linked(&root);
        let agent = open(&root, "agent-1");
        agent.delete_link(mine.id.clone()).unwrap();
        mac.refresh().unwrap();
        let c = all(&mac).remove(0);
        assert_eq!(c.summary, "Deleted a link of a finding in “Lactate rises”");
        assert!(c.before.contains("different assays"));
        assert_eq!(mac.undo_agent_changes(vec![c.id.clone()]).unwrap().undone, vec![c.id]);
        assert_eq!(mac.links_for(a.clone())[0].link, crate::links::FindingLink { modified: mac.links_for(a.clone())[0].link.modified, ..mine.clone() });
        // linked again by the user before the undo: left as it is
        agent.refresh().unwrap();
        agent.delete_link(mine.id.clone()).unwrap();
        mac.refresh().unwrap();
        pause();
        mac.add_link(b.clone(), a.clone(), LinkRelation::Agrees, String::new()).unwrap();
        let c = all(&mac).pop().unwrap();
        assert_eq!(c.state, AgentChangeState::ChangedSince);
    }

    #[test]
    fn runs_are_split_by_time_and_agent() {
        let c = |id: &str, agent: &str, at: i64| AgentChange {
            id: id.into(), at, agent: agent.into(), paper_id: "p".into(), paper_title: "T".into(), kind: "mark".into(), summary: "Starred “T”".into(),
            before: String::new(), after: String::new(), state: AgentChangeState::CanUndo,
        };
        let min = 60_000;
        let runs = group_runs(
            vec![c("a#1", "agent-a", 0), c("a#2", "agent-a", 5 * min), c("a#3", "agent-a", 60 * min), c("b#1", "agent-b", 6 * min)],
            RUN_GAP_MS,
        );
        let ids: Vec<Vec<&str>> = runs.iter().map(|r| r.changes.iter().map(|c| c.id.as_str()).collect()).collect();
        assert_eq!(ids, vec![vec!["a#3"], vec!["b#1"], vec!["a#1", "a#2"]]);
        assert_eq!(runs[2].start, 0);
        assert_eq!(runs[2].end, 5 * min);
        assert_eq!(runs[2].summary, "Marked 1 paper");
    }

    #[test]
    fn older_versions_skip_the_undone_op() {
        // an op this version doesn't know is skipped quietly; AgentUndone is read as a no-op here
        let line = r#"{"at":1,"device":"mac","op":"agent_undone","changes":["agent-1@1767000000000.0"]}"#;
        let op: Op = serde_json::from_str(line).unwrap();
        assert!(matches!(op.kind, OpKind::AgentUndone { .. }));
        let mut st = State::default();
        st.apply(&op);
        assert!(st.papers.is_empty());
    }

    fn pdf(text: &str) -> Vec<u8> {
        format!("%PDF-1.4\n% {text}\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF\n").into_bytes()
    }

    fn pdf_now(lib: &Library, id: &str) -> Option<Vec<u8>> {
        lib.file_path(id.to_string(), FileKind::Pdf).map(|p| std::fs::read(p).unwrap())
    }

    /// The files in the paper's folder, by name.
    fn files(root: &std::path::Path, id: &str) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(root.join("papers").join(id))
            .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    fn pdf_highlight(paper: &str, quote: &str) -> Annotation {
        Annotation {
            id: String::new(), paper_id: paper.into(), kind: AnnotationKind::Highlight, color: "yellow".into(), location: "pdf".into(),
            position: "1200".into(), quote: quote.into(), prefix: String::new(), suffix: String::new(), note: String::new(),
            created: 0, modified: 0, spans: String::new(),
        }
    }

    /// A PDF an agent attaches to a paper without one is listed with its file's name, and Undo
    /// takes it away again, on every device.
    #[test]
    fn an_attached_pdf_is_listed_and_undo_takes_it_away() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = mac.add_paper(meta("Engine"), None, None, None).unwrap();
        pause();
        let agent = open(&root, "agent-1");
        let r = agent.agent_attach_pdf(p.id.clone(), pdf("one"), "/Users/me/Downloads/smith2020.pdf".into(), false).unwrap();
        assert_eq!(r, crate::agent_pdf::PdfAttach { same: false, kept: None, has_reading_view: false });
        assert_eq!(pdf_now(&agent, &p.id), Some(pdf("one")));
        let log = std::fs::read_to_string(root.join("ops/agent-1.jsonl")).unwrap();
        assert!(log.contains("\"op\":\"pdf_attached\"") && log.contains("\"name\":\"smith2020.pdf\""), "{log}");
        assert!(!log.contains("replaced"), "no PDF was replaced: {log}");

        mac.refresh().unwrap();
        assert!(mac.paper(p.id.clone()).unwrap().has_pdf);
        let runs = mac.agent_changes(0).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].summary, "Gave a PDF to 1 paper");
        let c = &runs[0].changes[0];
        assert_eq!((c.kind.as_str(), c.summary.as_str()), ("pdf", "Attached a PDF to “Engine”"));
        assert_eq!((c.before.as_str(), c.after.as_str()), ("No PDF", "smith2020.pdf (1 KB)"));
        assert_eq!(c.paper_id, p.id);
        assert_eq!(c.state, AgentChangeState::CanUndo);

        let res = mac.undo_agent_changes(vec![c.id.clone()]).unwrap();
        assert_eq!(res.undone, vec![c.id.clone()], "{res:?}");
        assert_eq!(pdf_now(&mac, &p.id), None);
        assert!(!mac.paper(p.id.clone()).unwrap().has_pdf);
        assert_eq!(all(&mac)[0].state, AgentChangeState::Undone);
        // the undo is the user's, and the agent's log is as it was
        assert!(std::fs::read_to_string(root.join("ops/mac.jsonl")).unwrap().contains("\"op\":\"agent_undone\""));
        assert_eq!(std::fs::read_to_string(root.join("ops/agent-1.jsonl")).unwrap(), log);
        let phone = open(&root, "phone");
        assert_eq!(all(&phone)[0].state, AgentChangeState::Undone);
        assert!(mac.undo_agent_changes(vec![c.id.clone()]).unwrap().skipped[0].reason == "Undone already");
    }

    /// Replacing a paper's PDF keeps the one it had beside it; Undo puts that one back in its place.
    #[test]
    fn a_replaced_pdf_is_kept_and_undo_puts_it_back() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = mac.add_paper(meta("Engine"), None, None, None).unwrap();
        mac.attach_file(p.id.clone(), FileKind::Pdf, pdf("mine")).unwrap();
        pause();
        let agent = open(&root, "agent-1");
        // not without replace: the PDF it has stays, and nothing is written
        let e = agent.agent_attach_pdf(p.id.clone(), pdf("theirs"), "better.pdf".into(), false).unwrap_err().to_string();
        assert!(e.contains("has a PDF already") && e.contains("replace: true"), "{e}");
        // the same file again: nothing to do
        let same = agent.agent_attach_pdf(p.id.clone(), pdf("mine"), "mine.pdf".into(), true).unwrap();
        assert!(same.same && same.kept.is_none());
        assert!(!root.join("ops/agent-1.jsonl").exists() || all(&agent).is_empty());
        assert_eq!(files(&root, &p.id), vec!["paper.pdf"]);

        let r = agent.agent_attach_pdf(p.id.clone(), pdf("theirs"), "better.pdf".into(), true).unwrap();
        let kept = r.kept.clone().unwrap();
        assert!(kept.starts_with("paper-replaced-") && kept.ends_with(".pdf"), "{kept}");
        assert_eq!(pdf_now(&agent, &p.id), Some(pdf("theirs")));
        assert_eq!(std::fs::read(root.join("papers").join(&p.id).join(&kept)).unwrap(), pdf("mine"));
        assert_eq!(files(&root, &p.id), vec![kept.clone(), "paper.pdf".to_string()], "no temporary file left");

        mac.refresh().unwrap();
        let c = all(&mac).remove(0);
        assert_eq!(c.summary, "Replaced the PDF of “Engine”");
        assert_eq!(c.before, format!("The PDF it had (1 KB), kept as {kept}"));
        assert_eq!(c.after, "better.pdf (1 KB)");
        assert_eq!(c.state, AgentChangeState::CanUndo);
        let res = mac.undo_agent_changes(vec![c.id.clone()]).unwrap();
        assert_eq!(res.undone.len(), 1, "{res:?}");
        assert_eq!(pdf_now(&mac, &p.id), Some(pdf("mine")));
        assert_eq!(files(&root, &p.id), vec!["paper.pdf"], "the kept PDF is back in its place, not copied");
    }

    /// Undo leaves a PDF the user replaced since, or made highlights in, or drew on; and a whole
    /// run with the agent's own highlights in the PDF goes back to before it.
    #[test]
    fn undo_leaves_an_attached_pdf_used_since() {
        let root = tmp();
        let mac = open(&root, "mac");
        let a = mac.add_paper(meta("Replaced by the user"), None, None, None).unwrap();
        let b = mac.add_paper(meta("Highlighted by the user"), None, None, None).unwrap();
        let d = mac.add_paper(meta("Drawn on by the user"), None, None, None).unwrap();
        let e = mac.add_paper(meta("Highlighted by the agent"), None, None, None).unwrap();
        pause();
        let agent = open(&root, "agent-1");
        for p in [&a, &b, &d, &e] {
            agent.agent_attach_pdf(p.id.clone(), pdf(&p.id), "found.pdf".into(), false).unwrap();
        }
        agent.save_annotation(pdf_highlight(&e.id, "the agent's highlight")).unwrap();
        mac.refresh().unwrap();
        pause();
        mac.attach_file(a.id.clone(), FileKind::Pdf, pdf("the user's own")).unwrap();
        mac.save_annotation(pdf_highlight(&b.id, "the user's highlight")).unwrap();
        mac.inner.lock().unwrap().store.write_named(&d.id, "ink-page-1.drawing", b"ink").unwrap();

        let reason = |id: &str| {
            let c = all(&mac).into_iter().find(|c| c.paper_id == id && c.kind == "pdf").unwrap();
            assert_eq!(c.state, AgentChangeState::ChangedSince, "{c:?}");
            mac.undo_agent_changes(vec![c.id]).unwrap().skipped.remove(0).reason
        };
        assert_eq!(reason(&a.id), "The PDF has been replaced since");
        assert_eq!(reason(&b.id), "Highlights or notes were made in this PDF since");
        assert_eq!(reason(&d.id), "Pencil drawings were made on this PDF since");
        assert_eq!(pdf_now(&mac, &a.id), Some(pdf("the user's own")));
        assert_eq!(pdf_now(&mac, &b.id), Some(pdf(&b.id)));

        // the whole run: the agent's highlight first (newest first), then its PDF
        let run = mac.agent_changes(0).unwrap().remove(0);
        let res = mac.undo_agent_run(run.id).unwrap();
        assert_eq!(res.undone.len(), 2, "{res:?}");
        assert_eq!(pdf_now(&mac, &e.id), None);
        assert!(mac.annotations(e.id.clone()).is_empty());
        assert_eq!(res.skipped.len(), 3);
    }

    /// A paper kept away from AI isn't there for the agent, and its PDF can't be changed through
    /// this even where the paper is seen (the app's own library); nor is something not a PDF taken.
    #[test]
    fn no_pdf_is_attached_to_a_paper_kept_from_ai_or_from_a_file_that_isnt_one() {
        let root = tmp();
        let mac = open(&root, "mac");
        let secret = mac.add_paper(meta("Manuscript under review"), None, None, None).unwrap();
        mac.set_keep_from_ai(secret.id.clone(), true).unwrap();
        let open_one = mac.add_paper(meta("Engine"), None, None, None).unwrap();
        let cache = root.parent().unwrap().join("cache-agent");
        let agent = Library::open_for_agent(root.to_string_lossy().into(), cache.to_string_lossy().into(), "agent-1".into()).unwrap();
        assert!(matches!(agent.agent_attach_pdf(secret.id.clone(), pdf("x"), "x.pdf".into(), true), Err(CoreError::NotFound(_))));
        let e = mac.agent_attach_pdf(secret.id.clone(), pdf("x"), "x.pdf".into(), true).unwrap_err().to_string();
        assert!(e.contains("kept away from AI"), "{e}");
        assert_eq!(files(&root, &secret.id), Vec::<String>::new());
        for bad in [b"<html>Sign in</html>".to_vec(), b"%PDF-1.7\n1 0 obj".to_vec()] {
            assert!(agent.agent_attach_pdf(open_one.id.clone(), bad, "x.pdf".into(), false).is_err());
        }
        assert_eq!(pdf_now(&mac, &open_one.id), None);
        // in Recently Deleted: not attached to
        mac.delete_paper(open_one.id.clone()).unwrap();
        agent.refresh().unwrap();
        assert!(agent.agent_attach_pdf(open_one.id.clone(), pdf("x"), "x.pdf".into(), false).is_err());
        assert!(all(&mac).is_empty());
    }
}
