//! What happened in the library since a day (lunta-mcp `library_activity`): papers added, papers
//! marked read (when, from the change logs: the paper itself only says that it is read), the
//! highlights and notes made, and what waits on the Must Read list. For a weekly digest or a
//! supervision meeting.
//!
//! Only what the library shows: in an agent's library (`Library::open_for_agent`) papers kept
//! away from AI aren't in it, so nothing of theirs is listed, not even from the logs.

use crate::model::*;
use crate::store::OpKind;
use crate::Library;
use std::collections::BTreeMap;

/// A paper marked read in the period.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadMark {
    pub paper: Paper,
    /// When it was last marked read, Unix ms.
    pub at: i64,
    /// Marked by an AI agent (its own log), not by the user in an app.
    pub by_agent: bool,
}

/// A paper's highlights and notes made in the period.
#[derive(Clone, Debug, PartialEq)]
pub struct Highlighted {
    pub paper: Paper,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Activity {
    pub since: i64,
    /// Newest first.
    pub added: Vec<Paper>,
    /// Newest first.
    pub read: Vec<ReadMark>,
    /// Papers with the most new highlights and notes first.
    pub highlighted: Vec<Highlighted>,
    /// On the Must Read list now (added longest ago first).
    pub must_read_waiting: Vec<Paper>,
}

impl Library {
    /// The library's activity since `since` (Unix ms), in these papers only when `within` is
    /// given (a folder's).
    pub fn library_activity(&self, since: i64, within: Option<Vec<String>>) -> Result<Activity> {
        let keep = |id: &str| within.as_ref().is_none_or(|w| w.iter().any(|x| x == id));
        let papers: BTreeMap<String, Paper> =
            self.full_papers(PaperFilter::default(), SortKey::Added).into_iter().filter(|p| keep(&p.id)).map(|p| (p.id.clone(), p)).collect();
        let ops = self.inner.lock().unwrap().store.read_ops(false)?;
        let mut read: BTreeMap<String, (i64, bool)> = BTreeMap::new();
        for op in ops.iter().filter(|o| o.at >= since) {
            if let OpKind::SetRead { paper, read: true } = &op.kind {
                // only papers this library shows, read now
                if papers.get(paper).is_some_and(|p| p.read) && read.get(paper).is_none_or(|(at, _)| *at <= op.at) {
                    read.insert(paper.clone(), (op.at, op.device.starts_with("agent-")));
                }
            }
        }
        let mut read: Vec<ReadMark> = read.into_iter().map(|(id, (at, by_agent))| ReadMark { paper: papers[&id].clone(), at, by_agent }).collect();
        read.sort_by(|a, b| b.at.cmp(&a.at));
        let mut added: Vec<Paper> = papers.values().filter(|p| p.added >= since).cloned().collect();
        added.sort_by(|a, b| b.added.cmp(&a.added));
        let mut by_paper: BTreeMap<String, Vec<Annotation>> = BTreeMap::new();
        for a in self.find_annotations(Default::default()) {
            if a.created >= since && papers.contains_key(&a.paper_id) {
                by_paper.entry(a.paper_id.clone()).or_default().push(a);
            }
        }
        let mut highlighted: Vec<Highlighted> = by_paper
            .into_iter()
            .map(|(id, mut annotations)| {
                annotations.sort_by_key(|a| a.created);
                Highlighted { paper: papers[&id].clone(), annotations }
            })
            .collect();
        highlighted.sort_by(|a, b| b.annotations.len().cmp(&a.annotations.len()).then(a.paper.meta.title.cmp(&b.paper.meta.title)));
        let mut must_read_waiting: Vec<Paper> = papers.values().filter(|p| p.must_read && !p.read).cloned().collect();
        must_read_waiting.sort_by_key(|p| p.added);
        Ok(Activity { since, added, read, highlighted, must_read_waiting })
    }
}
