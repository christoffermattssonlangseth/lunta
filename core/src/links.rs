//! **Linked findings**: two highlights, in the same paper or in two, joined with what one says
//! about the other (disagrees with, agrees with, extends) and the researcher's note about why.
//!
//! A link is its own op in the change log (`LinkUpsert`, `LinkDelete`; versions before it skip
//! them), so it syncs like a highlight. It names its two highlights by id and is shown only while
//! both are in the library: a deleted highlight hides its links, and a paper in Recently Deleted
//! hides them until it is put back (its highlights are kept, so they come back with it). There is
//! one link per pair of highlights: linking the two again changes the link that is there, and
//! linking them again the same way changes nothing. An agent plans the link first (`plan_link`) and
//! may not replace one without the user's approval; Agent Changes lists its links, and Undo puts
//! back the link that was there before (`agent_changes`).

use crate::model::*;
use crate::store::OpKind;
use crate::Library;
use serde::{Deserialize, Serialize};

/// What the first highlight (`from`) says about the second (`to`).
#[derive(uniffi::Enum, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum LinkRelation {
    Disagrees,
    Agrees,
    Extends,
}

impl LinkRelation {
    pub fn key(self) -> &'static str {
        match self {
            LinkRelation::Disagrees => "disagrees",
            LinkRelation::Agrees => "agrees",
            LinkRelation::Extends => "extends",
        }
    }

    pub fn from_key(s: &str) -> Option<LinkRelation> {
        match s.trim().to_lowercase().as_str() {
            "disagrees" | "disagree" | "conflicts" | "contradicts" => Some(LinkRelation::Disagrees),
            "agrees" | "agree" | "supports" => Some(LinkRelation::Agrees),
            "extends" | "extend" | "builds_on" => Some(LinkRelation::Extends),
            _ => None,
        }
    }
}

/// A link between two highlights, as kept in the logs.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FindingLink {
    pub id: String,
    pub from_paper: String,
    pub from_highlight: String,
    pub to_paper: String,
    pub to_highlight: String,
    pub relation: LinkRelation,
    #[serde(default)]
    pub note: String,
    pub created: i64,
    pub modified: i64,
}

/// A link seen from one of its highlights (`highlight`): the other one, its paper, and which way the
/// relation reads.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LinkedFinding {
    pub link: FindingLink,
    /// The relation reads from `highlight` to `other` ("highlight disagrees with other"); false: from `other`.
    pub outgoing: bool,
    pub highlight: Annotation,
    pub other: Annotation,
    /// "Kukanja et al. 2024", and the title, of `other`'s paper.
    pub other_label: String,
    pub other_title: String,
    /// The same for `highlight`'s paper.
    pub highlight_label: String,
    pub highlight_title: String,
    /// "Disagrees with", "Agrees with", "Extends", "Extended by": the relation as `highlight` sees it.
    pub relation_label: String,
}

/// The relation as the highlight on one side sees it: "Disagrees with", "Agrees with",
/// "Extends" (outgoing) or "Extended by".
#[uniffi::export]
pub fn link_relation_label(relation: LinkRelation, outgoing: bool) -> String {
    match (relation, outgoing) {
        (LinkRelation::Disagrees, _) => "Disagrees with",
        (LinkRelation::Agrees, _) => "Agrees with",
        (LinkRelation::Extends, true) => "Extends",
        (LinkRelation::Extends, false) => "Extended by",
    }
    .to_string()
}

#[uniffi::export]
impl Library {
    /// Links two highlights (any papers): `from` disagrees with, agrees with or extends `to`, with a
    /// note about why. Linking a pair that is linked already changes that link (relation, note and,
    /// for Extends, its direction); linking it again the same way changes nothing.
    pub fn add_link(&self, from: String, to: String, relation: LinkRelation, note: String) -> Result<FindingLink> {
        let plan = self.plan_link(from, to, relation, note)?;
        self.apply_link_plan(&plan)
    }

    /// Changes a link's relation and note.
    pub fn update_link(&self, id: String, relation: LinkRelation, note: String) -> Result<FindingLink> {
        let mut l = {
            let g = self.inner.lock().unwrap();
            g.state.links.get(&id).cloned()
        }
        .ok_or_else(|| CoreError::NotFound(format!("no link with id {id}")))?;
        l.relation = relation;
        l.note = note.trim().to_string();
        l.modified = now_ms();
        self.op(OpKind::LinkUpsert { link: l.clone() })?;
        Ok(l)
    }

    /// Removes a link (the highlights stay).
    pub fn delete_link(&self, id: String) -> Result<()> {
        self.op(OpKind::LinkDelete { id })
    }

    /// The links of one highlight, seen from it, newest first.
    pub fn links_for(&self, highlight: String) -> Vec<LinkedFinding> {
        self.linked(|l| l.from_highlight == highlight || l.to_highlight == highlight, Some(&highlight), None)
    }

    /// The links of a paper's highlights, seen from them (a link between two highlights of the
    /// paper once, from its `from`), newest first.
    pub fn paper_links(&self, paper: String) -> Vec<LinkedFinding> {
        self.linked(|l| l.from_paper == paper || l.to_paper == paper, None, Some(&paper))
    }

    /// Every link shown (both highlights in the library), from its `from`, newest first.
    pub fn all_links(&self) -> Vec<LinkedFinding> {
        self.linked(|_| true, None, None)
    }
}

/// What linking two highlights would do (`Library::plan_link`), before anything is written: for
/// an agent, which must not replace a link without the user's approval (lunta-mcp's add_link).
#[derive(Clone, Debug, PartialEq)]
pub enum LinkPlan {
    /// The pair isn't linked: a new link.
    New(FindingLink),
    /// The pair is linked so already: nothing to write.
    Same(FindingLink),
    /// The pair is linked otherwise (relation, direction or note): `before` would become `after`.
    Replace { before: FindingLink, after: FindingLink },
}

impl LinkPlan {
    /// The link as it will be.
    pub fn link(&self) -> &FindingLink {
        match self {
            LinkPlan::New(l) | LinkPlan::Same(l) => l,
            LinkPlan::Replace { after, .. } => after,
        }
    }
}

/// Whether two links of a pair say the same: the same highlights, relation and note, and for
/// Extends the same direction (disagrees and agrees read the same either way round).
pub fn same_finding(a: &FindingLink, b: &FindingLink) -> bool {
    fn ends(l: &FindingLink) -> (&str, &str) {
        (l.from_highlight.as_str(), l.to_highlight.as_str())
    }
    let (x, y) = (ends(a), ends(b));
    let same_ends = x == y || (a.relation != LinkRelation::Extends && x == (y.1, y.0));
    same_ends && a.relation == b.relation && a.note.trim() == b.note.trim()
}

impl Library {
    /// What `add_link` would do, writing nothing. An empty `note` on a pair that is linked
    /// already keeps that link's note.
    pub fn plan_link(&self, from: String, to: String, relation: LinkRelation, note: String) -> Result<LinkPlan> {
        if from == to {
            return Err(CoreError::Invalid("a highlight can't be linked to itself".into()));
        }
        let a = self.annotation(from.clone()).ok_or_else(|| CoreError::NotFound(format!("no highlight with id {from}")))?;
        let b = self.annotation(to.clone()).ok_or_else(|| CoreError::NotFound(format!("no highlight with id {to}")))?;
        let now = now_ms();
        let existing = {
            let g = self.inner.lock().unwrap();
            g.state.links.values().find(|l| same_pair(l, &from, &to)).cloned()
        };
        let note = match (note.trim(), &existing) {
            ("", Some(l)) => l.note.clone(),
            (n, _) => n.to_string(),
        };
        let link = FindingLink {
            id: existing.as_ref().map_or_else(|| uuid::Uuid::new_v4().to_string(), |l| l.id.clone()),
            from_paper: a.paper_id,
            from_highlight: from,
            to_paper: b.paper_id,
            to_highlight: to,
            relation,
            note,
            created: existing.as_ref().map_or(now, |l| l.created),
            modified: now,
        };
        Ok(match existing {
            None => LinkPlan::New(link),
            Some(old) if same_finding(&old, &link) => LinkPlan::Same(old),
            Some(old) => LinkPlan::Replace { before: old, after: link },
        })
    }

    /// Writes a plan from `plan_link`, if the library is still as it was planned on: both
    /// highlights there, and the pair unlinked (New) or linked exactly as `before` (Replace).
    /// Otherwise nothing is written and the error says what changed. Same writes nothing.
    pub fn apply_link_plan(&self, plan: &LinkPlan) -> Result<FindingLink> {
        let link = plan.link();
        let mut g = self.inner.lock().unwrap();
        let st = &g.state;
        let has = |p: &str, h: &str| st.annotations.get(p).is_some_and(|m| m.contains_key(h));
        if !has(&link.from_paper, &link.from_highlight) || !has(&link.to_paper, &link.to_highlight) {
            return Err(CoreError::NotFound("a highlight of the link isn't in the library any more".into()));
        }
        let now: Vec<&FindingLink> = st.links.values().filter(|l| same_pair(l, &link.from_highlight, &link.to_highlight)).collect();
        let changed = || CoreError::Invalid("the link between these highlights changed meanwhile: look at it again".into());
        match plan {
            LinkPlan::New(_) if !now.is_empty() => return Err(changed()),
            LinkPlan::Replace { before, .. } if now.len() != 1 || now[0] != before => return Err(changed()),
            LinkPlan::Same(l) => return now.into_iter().find(|x| same_finding(x, l)).cloned().ok_or_else(changed),
            _ => {}
        }
        let link = FindingLink { modified: now_ms(), ..link.clone() };
        g.write(OpKind::LinkUpsert { link: link.clone() })?;
        Ok(link)
    }
}

impl Library {
    fn linked(&self, keep: impl Fn(&FindingLink) -> bool, highlight: Option<&str>, paper: Option<&str>) -> Vec<LinkedFinding> {
        let g = self.inner.lock().unwrap();
        let st = &g.state;
        let ann = |p: &str, id: &str| st.annotations.get(p).and_then(|m| m.get(id)).cloned();
        let label = |p: &str| st.papers.get(p).map(|x| (crate::outline::author_year(&x.meta), x.meta.title.clone())).unwrap_or_default();
        let mut out: Vec<LinkedFinding> = st
            .links
            .values()
            .filter(|l| keep(l))
            .filter_map(|l| {
                let (Some(a), Some(b)) = (ann(&l.from_paper, &l.from_highlight), ann(&l.to_paper, &l.to_highlight)) else { return None };
                // seen from the highlight asked for, else from the paper's side, else from `from`
                let outgoing = match (highlight, paper) {
                    (Some(h), _) => l.from_highlight == h,
                    (None, Some(p)) => l.from_paper == p,
                    _ => true,
                };
                let (highlight, other) = if outgoing { (a, b) } else { (b, a) };
                let (highlight_label, highlight_title) = label(&highlight.paper_id);
                let (other_label, other_title) = label(&other.paper_id);
                Some(LinkedFinding {
                    relation_label: link_relation_label(l.relation, outgoing),
                    link: l.clone(),
                    outgoing,
                    highlight,
                    other,
                    other_label,
                    other_title,
                    highlight_label,
                    highlight_title,
                })
            })
            .collect();
        out.sort_by(|a, b| (b.link.modified, &b.link.id).cmp(&(a.link.modified, &a.link.id)));
        out
    }
}

fn same_pair(l: &FindingLink, a: &str, b: &str) -> bool {
    (l.from_highlight == a && l.to_highlight == b) || (l.from_highlight == b && l.to_highlight == a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("lunta-links-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d.join("lib")
    }

    fn open(root: &PathBuf, device: &str) -> Arc<Library> {
        let cache = root.parent().unwrap().join(format!("cache-{device}"));
        Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), device.into()).unwrap()
    }

    fn paper(lib: &Library, title: &str, author: &str) -> String {
        let meta = PaperMeta { title: title.into(), authors: vec![author.into()], date: "2021".into(), ..Default::default() };
        lib.add_paper(meta, None, None, None).unwrap().id
    }

    fn highlight(lib: &Library, paper: &str, quote: &str) -> String {
        lib.save_annotation(Annotation {
            id: String::new(),
            paper_id: paper.into(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: "epub".into(),
            position: "{}".into(),
            quote: quote.into(),
            prefix: String::new(),
            suffix: String::new(),
            note: String::new(),
            created: 0,
            modified: 0,
            spans: String::new(),
        })
        .unwrap()
        .id
    }

    #[test]
    fn links_sync_show_on_both_sides_and_follow_their_highlights() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p1 = paper(&mac, "Lactate in CSF rises after injury", "Ann Smith");
        let p2 = paper(&mac, "Lactate in CSF does not rise", "Bo Lee");
        let a = highlight(&mac, &p1, "lactate rose threefold");
        let b = highlight(&mac, &p2, "no change in lactate");
        let l = mac.add_link(a.clone(), b.clone(), LinkRelation::Disagrees, " different assays ".into()).unwrap();
        assert_eq!(l.note, "different assays");
        assert!(mac.add_link(a.clone(), a.clone(), LinkRelation::Agrees, String::new()).is_err());
        assert!(mac.add_link(a.clone(), "nope".into(), LinkRelation::Agrees, String::new()).is_err());

        // the phone sees it, from either highlight
        let phone = open(&root, "phone");
        let from_a = phone.links_for(a.clone());
        assert_eq!(from_a.len(), 1);
        assert!(from_a[0].outgoing);
        assert_eq!(from_a[0].other.id, b);
        assert_eq!(from_a[0].other_label, "Lee 2021");
        assert_eq!(from_a[0].relation_label, "Disagrees with");
        let from_b = phone.links_for(b.clone());
        assert_eq!(from_b.len(), 1);
        assert!(!from_b[0].outgoing);
        assert_eq!(from_b[0].other.id, a);
        assert_eq!(phone.paper_links(p2.clone())[0].other.paper_id, p1);
        assert_eq!(phone.all_links().len(), 1);

        // linking the pair again (the other way) changes the one link
        let l2 = phone.add_link(b.clone(), a.clone(), LinkRelation::Extends, "builds on it".into()).unwrap();
        assert_eq!(l2.id, l.id);
        assert_eq!(l2.created, l.created);
        mac.refresh().unwrap();
        let seen = mac.links_for(a.clone());
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].relation_label, "Extended by");
        assert_eq!(phone.links_for(b.clone())[0].relation_label, "Extends");

        // linking it again the same way writes nothing
        let ops = || std::fs::read_to_string(root.join("ops/phone.jsonl")).unwrap().lines().filter(|l| l.contains("link_upsert")).count();
        let n = ops();
        assert_eq!(phone.add_link(b.clone(), a.clone(), LinkRelation::Extends, "builds on it".into()).unwrap(), l2);
        assert_eq!(phone.add_link(b.clone(), a.clone(), LinkRelation::Extends, String::new()).unwrap().note, "builds on it");
        assert_eq!(ops(), n);

        // a later change than the phone's: in the same millisecond the phone's would win the tie ("mac" < "phone")
        std::thread::sleep(std::time::Duration::from_millis(5));
        let l3 = mac.update_link(l.id.clone(), LinkRelation::Agrees, "same cohort".into()).unwrap();
        assert_eq!(l3.relation, LinkRelation::Agrees);
        assert_eq!(mac.links_for(b.clone())[0].link.note, "same cohort");

        // a paper in Recently Deleted hides its links; putting it back shows them again
        mac.delete_paper(p2.clone()).unwrap();
        assert!(mac.links_for(a.clone()).is_empty());
        assert!(mac.paper_links(p1.clone()).is_empty());
        mac.restore_paper(p2.clone()).unwrap();
        assert_eq!(mac.links_for(a.clone()).len(), 1);

        // a deleted highlight hides them; a deleted link is gone
        mac.delete_annotation(p2.clone(), b.clone()).unwrap();
        assert!(mac.links_for(a.clone()).is_empty());
        let c = highlight(&mac, &p2, "lactate unchanged at 24 h");
        let l4 = mac.add_link(a.clone(), c.clone(), LinkRelation::Disagrees, String::new()).unwrap();
        assert_ne!(l4.id, l.id);
        mac.delete_link(l4.id).unwrap();
        assert!(mac.links_for(c).is_empty());
    }

    #[test]
    fn merging_duplicates_keeps_the_links() {
        let root = tmp();
        let mac = open(&root, "mac");
        let keep = paper(&mac, "Lactate in CSF rises after injury", "Ann Smith");
        let dup = paper(&mac, "Lactate in CSF rises after injury (preprint)", "Ann Smith");
        let other = paper(&mac, "Lactate in CSF does not rise", "Bo Lee");
        let a = highlight(&mac, &dup, "lactate rose threefold");
        let same = highlight(&mac, &dup, "shared passage");
        let kept_same = highlight(&mac, &keep, "shared passage");
        let b = highlight(&mac, &other, "no change in lactate");
        mac.add_link(a.clone(), b.clone(), LinkRelation::Disagrees, "assays".into()).unwrap();
        mac.add_link(b.clone(), same.clone(), LinkRelation::Extends, String::new()).unwrap();
        mac.add_link(same.clone(), kept_same.clone(), LinkRelation::Agrees, String::new()).unwrap();
        mac.merge_papers(keep.clone(), vec![dup]).unwrap();
        let links = mac.paper_links(keep.clone());
        assert_eq!(links.len(), 2, "{links:?}");
        assert!(links.iter().all(|l| l.highlight.paper_id == keep && l.other.id == b));
        assert!(links.iter().any(|l| l.highlight.id == kept_same && l.relation_label == "Extended by"));
        assert!(links.iter().any(|l| l.highlight.quote == "lactate rose threefold" && l.link.note == "assays"));
    }

    #[test]
    fn a_relation_from_a_newer_version_is_skipped() {
        let root = tmp();
        let mac = open(&root, "mac");
        let p = paper(&mac, "A paper about something", "Ann Smith");
        let a = highlight(&mac, &p, "one");
        let b = highlight(&mac, &p, "two");
        mac.add_link(a.clone(), b.clone(), LinkRelation::Agrees, String::new()).unwrap();
        // a later version's relation, and an op this one doesn't know, in another device's log
        let line = format!(
            "{{\"at\":9999999999999,\"device\":\"new\",\"op\":\"link_upsert\",\"link\":{{\"id\":\"x\",\"from_paper\":\"{p}\",\"from_highlight\":\"{a}\",\"to_paper\":\"{p}\",\"to_highlight\":\"{b}\",\"relation\":\"replicates\",\"note\":\"\",\"created\":1,\"modified\":1}}}}\n"
        );
        std::fs::write(root.join("ops/new.jsonl"), line).unwrap();
        let phone = open(&root, "phone");
        assert_eq!(phone.links_for(a).len(), 1);
        assert!(phone.log_problems().is_empty());
        assert_eq!(LinkRelation::from_key("Disagrees"), Some(LinkRelation::Disagrees));
        assert_eq!(LinkRelation::Extends.key(), "extends");
    }
}
