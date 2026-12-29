//! **Proposed changes**: changes an AI agent (lunta-mcp's `propose_changes`) asks the user to
//! approve in Lunta, instead of making them.
//!
//! The agent writes a proposal, `proposals/<id>.json` in the library folder: a reason and a list
//! of changes (tags, folders, read/starred/Must Read, notes, details, highlights), each with what
//! was there when it was proposed. Nothing in the library changes. The app lists the proposals
//! waiting (`Library::agent_proposals`) with what each change would do; **Apply** checks every
//! change again against the library as it is then (`check`: the same details still there, the
//! highlight as it was) and writes the ones that still fit, as the agent's (`Store::append_as`,
//! in this device's log), so Agent Changes lists them with the agent's other changes and Undo
//! works on them as on any; the others are left, saying why. **Reject** writes nothing to the
//! library. Either way the proposal file keeps the decision (`status`, and per change what
//! happened), which the agent can read back (`proposal_status`).
//!
//! The file is not part of the op log: it is the agent's request, not a change, and a proposal
//! decided on one device is decided wherever the folder syncs (iCloud, a folder the user chose).

use crate::agent_changes::{field_label, same_annotation, short, value_text};
use crate::model::*;
use crate::store::{OpKind, State};
use crate::Library;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// At most this many changes in one proposal.
pub const MAX_CHANGES: usize = 500;

/// The paper details a proposal may change (field names as in `PaperMeta`).
pub const DETAIL_FIELDS: &[&str] =
    &["title", "authors", "date", "journal", "volume", "issue", "pages", "publisher", "doi", "pmid", "pmcid", "arxiv", "url", "abstract_text", "keywords", "work_type", "series"];

/// One proposed change, with what was there when the agent proposed it (filled in by
/// `propose_agent_changes`, checked again on Apply).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Tag { paper: String, tag: String, on: bool },
    /// A folder by its name (made when Apply puts a paper in a folder that isn't there).
    Folder { paper: String, folder: String, on: bool },
    /// "read", "starred" or "must_read".
    Flag { paper: String, flag: String, on: bool },
    Note {
        paper: String,
        note: String,
        #[serde(default)]
        quote: String,
    },
    Detail {
        paper: String,
        field: String,
        #[serde(default)]
        before: Value,
        after: Value,
    },
    EditHighlight {
        paper: String,
        highlight: String,
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        before: Option<Annotation>,
    },
    DeleteHighlight {
        paper: String,
        highlight: String,
        #[serde(default)]
        before: Option<Annotation>,
    },
}

impl Change {
    fn paper(&self) -> &str {
        match self {
            Change::Tag { paper, .. }
            | Change::Folder { paper, .. }
            | Change::Flag { paper, .. }
            | Change::Note { paper, .. }
            | Change::Detail { paper, .. }
            | Change::EditHighlight { paper, .. }
            | Change::DeleteHighlight { paper, .. } => paper,
        }
    }
}

/// A proposal as kept in proposals/<id>.json.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Stored {
    id: String,
    /// The agent's device id ("agent-…"): applied changes are written as its.
    agent: String,
    at: i64,
    reason: String,
    changes: Vec<Change>,
    /// "waiting", "applied" or "rejected".
    status: String,
    #[serde(default)]
    decided_at: i64,
    /// Per change, after the decision: "applied", or why it was left.
    #[serde(default)]
    outcomes: Vec<String>,
}

/// A proposal for the apps.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct AgentProposal {
    pub id: String,
    pub agent: String,
    /// When it was proposed (Unix ms).
    pub at: i64,
    /// What the agent says it is for.
    pub reason: String,
    /// "waiting", "applied" or "rejected".
    pub status: String,
    pub decided_at: i64,
    pub changes: Vec<AgentProposedChange>,
}

/// One change of a proposal, as the apps show it.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct AgentProposedChange {
    pub index: u32,
    /// "tag", "folder", "mark", "note" (a note or highlight), "details", "deleted" (a highlight deleted), as Agent Changes.
    pub kind: String,
    pub paper_id: String,
    pub paper_title: String,
    /// "Add the tag “review” to “…”".
    pub summary: String,
    pub before: String,
    pub after: String,
    /// While waiting: why Apply would leave it ("" when it can be applied).
    pub problem: String,
    /// After the decision: "applied" or why it was left.
    pub outcome: String,
}

/// What Apply did.
#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct ProposalOutcome {
    pub applied: u32,
    /// (change index, summary, why it was left).
    pub skipped: Vec<ProposalSkip>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct ProposalSkip {
    pub index: u32,
    pub summary: String,
    pub reason: String,
}

fn is_proposal_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn meta_field(meta: &PaperMeta, field: &str) -> Value {
    serde_json::to_value(meta).ok().and_then(|v| v.get(field).cloned()).unwrap_or(Value::Null)
}

fn title_of(st: &State, paper: &str) -> String {
    st.papers.get(paper).map(|p| p.meta.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Untitled".into())
}

fn ann_now<'a>(st: &'a State, paper: &str, id: &str) -> Option<&'a Annotation> {
    st.annotations.get(paper).and_then(|m| m.get(id))
}

fn ann_text(a: &Annotation) -> String {
    match (a.note.trim().is_empty(), a.quote.trim().is_empty()) {
        (false, false) => format!("“{}” — {}", short(&a.quote, 80), short(&a.note, 120)),
        (false, true) => short(&a.note, 160),
        (true, false) => format!("“{}”", short(&a.quote, 120)),
        (true, true) => String::new(),
    }
}

/// (kind, summary, before, after) for the apps.
fn describe(st: &State, c: &Change) -> (&'static str, String, String, String) {
    let t = short(&title_of(st, c.paper()), 80);
    match c {
        Change::Tag { tag, on: true, .. } => ("tag", format!("Add the tag “{tag}” to “{t}”"), String::new(), String::new()),
        Change::Tag { tag, on: false, .. } => ("tag", format!("Take the tag “{tag}” off “{t}”"), String::new(), String::new()),
        Change::Folder { folder, on: true, .. } => ("folder", format!("Put “{t}” in the folder “{folder}”"), String::new(), String::new()),
        Change::Folder { folder, on: false, .. } => ("folder", format!("Take “{t}” out of the folder “{folder}”"), String::new(), String::new()),
        Change::Flag { flag, on, .. } => {
            let s = match (flag.as_str(), on) {
                ("read", true) => format!("Mark “{t}” read"),
                ("read", false) => format!("Mark “{t}” unread"),
                ("starred", true) => format!("Star “{t}”"),
                ("starred", false) => format!("Unstar “{t}”"),
                (_, true) => format!("Put “{t}” on Must Read"),
                (_, false) => format!("Take “{t}” off Must Read"),
            };
            ("mark", s, String::new(), String::new())
        }
        Change::Note { note, quote, .. } => {
            let after = if quote.trim().is_empty() { short(note, 160) } else { format!("“{}” — {}", short(quote, 80), short(note, 120)) };
            ("note", format!("Add a note to “{t}”"), String::new(), after)
        }
        Change::Detail { field, before, after, .. } => {
            ("details", format!("Change the {} of “{t}”", field_label(field).to_lowercase()), value_text(before), value_text(after))
        }
        Change::EditHighlight { note, color, before, .. } => {
            let was = before.as_ref().map(ann_text).unwrap_or_default();
            let mut after = before.clone().map(|mut a| {
                if let Some(n) = note {
                    a.note = n.clone();
                }
                ann_text(&a)
            });
            if let Some(c) = color {
                let a = after.take().unwrap_or_default();
                after = Some(if a.is_empty() { format!("Colour: {c}") } else { format!("{a} (colour: {c})") });
            }
            ("note", format!("Change a highlight in “{t}”"), was, after.unwrap_or_default())
        }
        Change::DeleteHighlight { before, .. } => {
            ("deleted", format!("Delete a highlight in “{t}”"), before.as_ref().map(ann_text).unwrap_or_default(), String::new())
        }
    }
}

const CHANGED: &str = "It has changed since the agent proposed it";

/// The ops that make the change on the library as it is now, or why it can't be made.
fn check(st: &State, c: &Change, now: i64) -> std::result::Result<Vec<OpKind>, String> {
    let p = st.papers.get(c.paper()).ok_or_else(|| {
        if st.trashed.contains_key(c.paper()) { "The paper is in Recently Deleted".to_string() } else { "The paper isn't in the library".to_string() }
    })?;
    let paper = c.paper().to_string();
    let already = || Err("It is so already".to_string());
    match c {
        Change::Tag { tag, on, .. } => {
            if p.tags.contains(tag) == *on {
                return already();
            }
            Ok(vec![OpKind::Tag { paper, tag: tag.clone(), present: *on }])
        }
        Change::Folder { folder, on, .. } => {
            let found = st.collections.iter().find(|(_, (n, _))| n.eq_ignore_ascii_case(folder)).map(|(id, _)| id.clone());
            match (found, on) {
                (Some(id), _) if p.collections.contains(&id) == *on => already(),
                (Some(id), _) => Ok(vec![OpKind::Member { collection: id, paper, present: *on }]),
                (None, false) => Err(format!("There is no folder called “{folder}”")),
                (None, true) => {
                    let id = uuid::Uuid::new_v4().to_string();
                    Ok(vec![OpKind::CollectionUpsert { id: id.clone(), name: folder.clone(), parent: None }, OpKind::Member { collection: id, paper, present: true }])
                }
            }
        }
        Change::Flag { flag, on, .. } => {
            let on = *on;
            match flag.as_str() {
                "read" if p.read == on => already(),
                // as `Library::set_read`: read takes it off Must Read
                "read" => Ok([(on && p.must_read).then(|| OpKind::SetMustRead { paper: paper.clone(), must_read: false }), Some(OpKind::SetRead { paper, read: on })]
                    .into_iter()
                    .flatten()
                    .collect()),
                "starred" if p.starred == on => already(),
                "starred" => Ok(vec![OpKind::SetStarred { paper, starred: on }]),
                "must_read" if p.must_read == on => already(),
                "must_read" => Ok([(on && p.read).then(|| OpKind::SetRead { paper: paper.clone(), read: false }), Some(OpKind::SetMustRead { paper, must_read: on })]
                    .into_iter()
                    .flatten()
                    .collect()),
                f => Err(format!("Lunta doesn't know the mark {f}")),
            }
        }
        Change::Note { note, quote, .. } => Ok(vec![OpKind::AnnotationUpsert {
            annotation: Annotation {
                id: uuid::Uuid::new_v4().to_string(), paper_id: paper, kind: AnnotationKind::Note, color: "agent".into(),
                location: "paper".into(), position: String::new(), quote: quote.clone(), prefix: String::new(), suffix: String::new(),
                note: note.clone(), created: now, modified: now, spans: String::new(),
            },
        }]),
        Change::Detail { field, before, after, .. } => {
            let cur = meta_field(&p.meta, field);
            if cur == *after {
                return already();
            }
            if cur != *before {
                return Err(format!("Its {} has changed since the agent proposed it", field_label(field).to_lowercase()));
            }
            let mut v = serde_json::to_value(&p.meta).map_err(|e| e.to_string())?;
            v.as_object_mut().ok_or("unreadable details")?.insert(field.clone(), after.clone());
            let meta: PaperMeta = serde_json::from_value(v).map_err(|_| format!("Not a value for the {}", field_label(field).to_lowercase()))?;
            Ok(vec![OpKind::SetMeta { paper, meta }])
        }
        Change::EditHighlight { highlight, note, color, before, .. } => {
            let cur = ann_now(st, &paper, highlight).ok_or("The highlight has been deleted")?;
            if !before.as_ref().is_some_and(|b| same_annotation(b, cur)) {
                return Err(CHANGED.into());
            }
            let mut a = cur.clone();
            if let Some(c) = color {
                a.color = c.clone();
            }
            if let Some(n) = note {
                a.note = n.trim().to_string();
                if !a.quote.trim().is_empty() && a.kind != AnnotationKind::FigureMark && a.kind != AnnotationKind::Explanation {
                    a.kind = if a.note.is_empty() { AnnotationKind::Highlight } else { AnnotationKind::Note };
                }
            }
            if same_annotation(&a, cur) {
                return already();
            }
            a.modified = now;
            Ok(vec![OpKind::AnnotationUpsert { annotation: a }])
        }
        Change::DeleteHighlight { highlight, before, .. } => {
            let cur = ann_now(st, &paper, highlight).ok_or("The highlight has been deleted already")?;
            if !before.as_ref().is_some_and(|b| same_annotation(b, cur)) {
                return Err(CHANGED.into());
            }
            Ok(vec![OpKind::AnnotationDelete { paper, id: highlight.clone() }])
        }
    }
}

impl Library {
    fn proposals_dir(&self) -> PathBuf {
        self.inner.lock().unwrap().store.root.join("proposals")
    }

    fn read_proposal(&self, id: &str) -> Result<Stored> {
        if !is_proposal_id(id) {
            return Err(CoreError::NotFound(id.to_string()));
        }
        let text = std::fs::read_to_string(self.proposals_dir().join(format!("{id}.json"))).map_err(|_| CoreError::NotFound(id.to_string()))?;
        serde_json::from_str(&text).map_err(|e| CoreError::Invalid(format!("the proposal {id} can't be read: {e}")))
    }

    fn write_proposal(&self, p: &Stored) -> Result<()> {
        let dir = self.proposals_dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{}.json.tmp", p.id));
        std::fs::write(&tmp, serde_json::to_vec_pretty(p).map_err(|e| CoreError::Invalid(e.to_string()))?)?;
        std::fs::rename(&tmp, dir.join(format!("{}.json", p.id)))?;
        Ok(())
    }

    fn shown(&self, p: &Stored) -> AgentProposal {
        let g = self.inner.lock().unwrap();
        let now = now_ms();
        let changes = p
            .changes
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let (kind, summary, before, after) = describe(&g.state, c);
                let problem = if p.status == "waiting" { check(&g.state, c, now).err().unwrap_or_default() } else { String::new() };
                AgentProposedChange {
                    index: i as u32,
                    kind: kind.into(),
                    paper_id: c.paper().to_string(),
                    paper_title: title_of(&g.state, c.paper()),
                    summary,
                    before,
                    after,
                    problem,
                    outcome: p.outcomes.get(i).cloned().unwrap_or_default(),
                }
            })
            .collect();
        AgentProposal { id: p.id.clone(), agent: p.agent.clone(), at: p.at, reason: p.reason.clone(), status: p.status.clone(), decided_at: p.decided_at, changes }
    }

    /// Writes a proposal of these changes by this library's device (an agent's), with what is
    /// there now as each change's `before`. Changes that would change nothing are left out;
    /// one naming a paper or highlight that isn't there, or a detail Lunta doesn't keep, is an
    /// error (index and why). Nothing in the library changes.
    pub fn propose_agent_changes(&self, reason: &str, changes: Vec<Change>) -> Result<(AgentProposal, usize)> {
        if changes.is_empty() {
            return Err(CoreError::Invalid("no changes to propose".into()));
        }
        if changes.len() > MAX_CHANGES {
            return Err(CoreError::Invalid(format!("at most {MAX_CHANGES} changes in one proposal")));
        }
        let (agent, kept, dropped) = {
            let g = self.inner.lock().unwrap();
            let st = &g.state;
            let now = now_ms();
            let mut kept = Vec::new();
            let mut dropped = 0;
            for (i, mut c) in changes.into_iter().enumerate() {
                let bad = |why: String| CoreError::Invalid(format!("change {}: {why}", i + 1));
                let p = st.papers.get(c.paper()).ok_or_else(|| bad(format!("no paper with id {}", c.paper())))?;
                match &mut c {
                    Change::Tag { tag, .. } => {
                        *tag = tag.trim().to_string();
                        if tag.is_empty() {
                            return Err(bad("an empty tag".into()));
                        }
                    }
                    Change::Folder { folder, .. } => {
                        *folder = folder.trim().to_string();
                        if folder.is_empty() {
                            return Err(bad("an empty folder name".into()));
                        }
                    }
                    Change::Flag { flag, .. } if !["read", "starred", "must_read"].contains(&flag.as_str()) => {
                        return Err(bad(format!("no mark {flag}: read, starred or must_read")));
                    }
                    Change::Note { note, .. } if note.trim().is_empty() => return Err(bad("an empty note".into())),
                    Change::Detail { field, before, after, .. } => {
                        if !DETAIL_FIELDS.contains(&field.as_str()) {
                            return Err(bad(format!("Lunta doesn't change the detail {field} here")));
                        }
                        *before = meta_field(&p.meta, field);
                        // the same kind of value as the field (a list of authors, a text)
                        if std::mem::discriminant(&*before) != std::mem::discriminant(&*after) {
                            return Err(bad(format!("{field} is {}", if before.is_array() { "a list of texts" } else { "a text" })));
                        }
                    }
                    Change::EditHighlight { paper, highlight, color, before, .. } => {
                        let a = ann_now(st, paper, highlight).ok_or_else(|| bad(format!("no highlight {highlight} in that paper")))?;
                        if let Some(c) = color {
                            *c = c.trim().to_lowercase();
                            if !crate::highlight::COLORS.contains(&c.as_str()) {
                                return Err(bad(format!("unknown colour {c}: use yellow, green, blue or pink")));
                            }
                        }
                        *before = Some(a.clone());
                    }
                    Change::DeleteHighlight { paper, highlight, before } => {
                        let a = ann_now(st, paper, highlight).ok_or_else(|| bad(format!("no highlight {highlight} in that paper")))?;
                        *before = Some(a.clone());
                    }
                    _ => {}
                }
                match check(st, &c, now) {
                    Err(e) if e == "It is so already" => dropped += 1,
                    _ => kept.push(c),
                }
            }
            (g.store.device.clone(), kept, dropped)
        };
        if kept.is_empty() {
            return Err(CoreError::Invalid("nothing to propose: the library is like that already".into()));
        }
        let at = now_ms();
        let id = format!("p{at:x}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
        let stored = Stored { id, agent, at, reason: reason.trim().to_string(), changes: kept, status: "waiting".into(), decided_at: 0, outcomes: vec![] };
        self.write_proposal(&stored)?;
        Ok((self.shown(&stored), dropped))
    }
}

#[uniffi::export]
impl Library {
    /// Agents' proposals in this library, newest first: those waiting for the user, and with
    /// `decided` the applied and rejected ones too.
    pub fn agent_proposals(&self, decided: bool) -> Vec<AgentProposal> {
        let Ok(rd) = std::fs::read_dir(self.proposals_dir()) else { return vec![] };
        let mut list: Vec<Stored> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".json")).filter(|n| is_proposal_id(n)).map(String::from))
            .filter_map(|id| self.read_proposal(&id).ok())
            .filter(|p| decided || p.status == "waiting")
            .collect();
        list.sort_by(|a, b| b.at.cmp(&a.at));
        list.iter().map(|p| self.shown(p)).collect()
    }

    /// One proposal (an id from `agent_proposals`, or a lunta://proposal link's).
    pub fn agent_proposal(&self, id: String) -> Result<AgentProposal> {
        Ok(self.shown(&self.read_proposal(&id)?))
    }

    /// Applies a waiting proposal: each change (of `only`, by index; empty: all) checked again
    /// against the library now and written as the agent's when it still fits; the rest left,
    /// saying why. The proposal is then applied.
    pub fn apply_agent_proposal(&self, id: String, only: Vec<u32>) -> Result<ProposalOutcome> {
        let mut p = self.read_proposal(&id)?;
        if p.status != "waiting" {
            return Err(CoreError::Invalid(format!("This proposal was {} already.", p.status)));
        }
        let mut out = ProposalOutcome::default();
        let mut outcomes = Vec::new();
        {
            let mut g = self.inner.lock().unwrap();
            for (i, c) in p.changes.iter().enumerate() {
                let summary = describe(&g.state, c).1;
                if !only.is_empty() && !only.contains(&(i as u32)) {
                    outcomes.push("Left out".to_string());
                    out.skipped.push(ProposalSkip { index: i as u32, summary, reason: "Left out".into() });
                    continue;
                }
                match check(&g.state, c, now_ms()) {
                    Ok(ops) => {
                        for op in ops {
                            g.write_as(op, Some(&p.agent))?;
                        }
                        out.applied += 1;
                        outcomes.push("applied".into());
                    }
                    Err(why) => {
                        out.skipped.push(ProposalSkip { index: i as u32, summary, reason: why.clone() });
                        outcomes.push(why);
                    }
                }
            }
        }
        p.status = "applied".into();
        p.decided_at = now_ms();
        p.outcomes = outcomes;
        self.write_proposal(&p)?;
        if out.applied > 0 {
            self.reindex()?;
        }
        Ok(out)
    }

    /// Rejects a waiting proposal: nothing changes in the library.
    pub fn reject_agent_proposal(&self, id: String) -> Result<()> {
        let mut p = self.read_proposal(&id)?;
        if p.status != "waiting" {
            return Err(CoreError::Invalid(format!("This proposal was {} already.", p.status)));
        }
        p.status = "rejected".into();
        p.decided_at = now_ms();
        p.outcomes = vec!["Rejected".into(); p.changes.len()];
        self.write_proposal(&p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn open(root: &std::path::Path, device: &str) -> Arc<Library> {
        let cache = root.parent().unwrap().join(format!("cache-{device}"));
        Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), device.into()).unwrap()
    }

    #[test]
    fn a_proposal_applied_in_the_app_is_the_agents_change() {
        let dir = std::env::temp_dir().join(format!("lunta-proposals-{}", uuid::Uuid::new_v4()));
        let root = dir.join("lib");
        let mac = open(&root, "mac");
        let a = mac.add_paper(PaperMeta { title: "Iron rims".into(), journal: "Brain".into(), ..Default::default() }, None, None, None).unwrap();
        let b = mac.add_paper(PaperMeta { title: "Slow lesions".into(), ..Default::default() }, None, None, None).unwrap();
        let note = mac
            .save_annotation(Annotation {
                id: String::new(), paper_id: a.id.clone(), kind: AnnotationKind::Note, color: "yellow".into(), location: "paper".into(),
                position: String::new(), quote: String::new(), prefix: String::new(), suffix: String::new(), note: "the user's note".into(),
                created: 0, modified: 0, spans: String::new(),
            })
            .unwrap();
        mac.set_tag(b.id.clone(), "review".into(), true).unwrap();

        let agent = open(&root, "agent-77");
        let changes = vec![
            Change::Tag { paper: a.id.clone(), tag: " review ".into(), on: true },
            Change::Tag { paper: b.id.clone(), tag: "review".into(), on: true }, // so already: left out
            Change::Folder { paper: a.id.clone(), folder: "MS rims".into(), on: true },
            Change::Flag { paper: a.id.clone(), flag: "starred".into(), on: true },
            Change::Detail { paper: a.id.clone(), field: "journal".into(), before: Value::Null, after: Value::String("Brain (Oxford)".into()) },
            Change::Detail { paper: b.id.clone(), field: "title".into(), before: Value::Null, after: Value::String("Slowly expanding lesions".into()) },
            Change::DeleteHighlight { paper: a.id.clone(), highlight: note.id.clone(), before: None },
        ];
        let (p, dropped) = agent.propose_agent_changes("Tidy the rim papers", changes).unwrap();
        assert_eq!((p.changes.len(), dropped, p.status.as_str()), (6, 1, "waiting"));
        assert_eq!(p.changes[0].summary, "Add the tag “review” to “Iron rims”");
        assert_eq!((p.changes[3].before.as_str(), p.changes[3].after.as_str()), ("Brain", "Brain (Oxford)"));
        assert!(p.changes.iter().all(|c| c.problem.is_empty()), "{p:?}");
        // nothing changed yet
        assert!(agent.paper(a.id.clone()).unwrap().tags.is_empty());
        assert!(agent.propose_agent_changes("x", vec![Change::Detail { paper: a.id.clone(), field: "license".into(), before: Value::Null, after: Value::String("CC-BY".into()) }]).is_err());
        assert!(agent.propose_agent_changes("x", vec![Change::Detail { paper: a.id.clone(), field: "authors".into(), before: Value::Null, after: Value::String("A".into()) }]).is_err());

        // meanwhile the user renames paper b themselves: that change is left
        let _ = mac.refresh();
        let mut m = mac.paper(b.id.clone()).unwrap().meta;
        m.title = "Slow lesions (the user's title)".into();
        mac.update_meta(b.id.clone(), m).unwrap();
        let waiting = mac.agent_proposals(false);
        assert_eq!(waiting.len(), 1);
        assert!(waiting[0].changes[4].problem.contains("title has changed"), "{:?}", waiting[0].changes[4]);

        let r = mac.apply_agent_proposal(p.id.clone(), vec![]).unwrap();
        assert_eq!(r.applied, 5, "{r:?}");
        assert_eq!(r.skipped.len(), 1);
        let pa = mac.paper(a.id.clone()).unwrap();
        assert!(pa.tags.iter().any(|t| t == "review") && pa.starred && pa.meta.journal == "Brain (Oxford)");
        assert_eq!(mac.paper(b.id.clone()).unwrap().meta.title, "Slow lesions (the user's title)");
        assert!(mac.annotation(note.id.clone()).is_none());
        assert!(mac.collections().iter().any(|c| c.name == "MS rims" && c.paper_count == 1));
        // listed as the agent's changes, and undone like them
        let runs = mac.agent_changes(0).unwrap();
        let all: Vec<_> = runs.iter().flat_map(|r| r.changes.iter()).collect();
        assert!(all.iter().all(|c| c.agent == "agent-77"));
        assert!(all.iter().any(|c| c.kind == "deleted" || c.summary.contains("highlight") || c.summary.contains("note")), "{all:?}");
        let undo = mac.undo_agent_changes(all.iter().map(|c| c.id.clone()).collect()).unwrap();
        assert!(!undo.undone.is_empty());
        assert!(mac.annotation(note.id.clone()).is_some(), "the deleted note is back");
        // decided: not waiting any more, and can't be applied twice
        assert!(mac.agent_proposals(false).is_empty());
        let done = mac.agent_proposal(p.id.clone()).unwrap();
        assert_eq!(done.status, "applied");
        assert_eq!(done.changes[0].outcome, "applied");
        assert!(done.changes[4].outcome.contains("changed since"));
        assert!(mac.apply_agent_proposal(p.id.clone(), vec![]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejected_or_partly_applied() {
        let dir = std::env::temp_dir().join(format!("lunta-proposals-{}", uuid::Uuid::new_v4()));
        let root = dir.join("lib");
        let mac = open(&root, "mac");
        let a = mac.add_paper(PaperMeta { title: "A".into(), ..Default::default() }, None, None, None).unwrap();
        let agent = open(&root, "agent-77");
        let two = || vec![Change::Flag { paper: a.id.clone(), flag: "read".into(), on: true }, Change::Note { paper: a.id.clone(), note: "Read for the review".into(), quote: String::new() }];
        let (p, _) = agent.propose_agent_changes("r", two()).unwrap();
        let _ = mac.refresh();
        mac.reject_agent_proposal(p.id.clone()).unwrap();
        assert!(!mac.paper(a.id.clone()).unwrap().read);
        assert_eq!(mac.agent_proposal(p.id.clone()).unwrap().status, "rejected");
        let (p, _) = agent.propose_agent_changes("r", two()).unwrap();
        let r = mac.apply_agent_proposal(p.id.clone(), vec![1]).unwrap();
        assert_eq!((r.applied, r.skipped.len()), (1, 1));
        assert!(!mac.paper(a.id.clone()).unwrap().read);
        assert_eq!(mac.annotations(a.id.clone()).len(), 1);
        // the agent reads the decision back
        let _ = agent.refresh();
        assert_eq!(agent.agent_proposal(p.id.clone()).unwrap().changes[0].outcome, "Left out");
        // ids that would be paths are no proposal
        assert!(mac.agent_proposal("../ops/mac".into()).is_err());
        assert!(mac.agent_proposal("".into()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
