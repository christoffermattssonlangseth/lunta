//! What keeps an AI agent (lunta-mcp) from undoing the user's own work, and from writing while it
//! only looks.
//!
//! - **Who wrote a highlight or note** (`Library::annotation_authors`): from the logs, every
//!   `AnnotationUpsert` of it with its device. One only agents ever wrote ("agent-…" devices) is
//!   the agents' own: an agent may change or delete it. One the user made, or changed since
//!   (on any device, an Undo included), is the user's: the server asks the user first.
//! - **Citations without writing** (`bibtex_preview`, `latex_cite_preview`): `export_bibtex` and
//!   `latex_cite` fix the papers' citation keys as they are used (a `SetCiteKey` each), which is
//!   right when the user copies a citation but not for an agent that only looks; these give the
//!   same text and write nothing. `fix_cite_keys` is the writing half, its own tool for agents.

use crate::agent_changes::is_agent;
use crate::store::{Op, OpKind};
use crate::{export, software, Library};

/// Who wrote a highlight or note, from the logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationAuthors {
    /// Only agents ever saved it: it is theirs to change.
    pub by_agents_only: bool,
    /// The device that made it ("agent-…" for an agent).
    pub created_by: String,
    /// The device that saved it last.
    pub last_by: String,
}

/// Each merged copy's original (`AnnotationsMerged`).
fn merged_from(ops: &[Op]) -> std::collections::HashMap<&str, &str> {
    let mut from = std::collections::HashMap::new();
    for o in ops {
        if let OpKind::AnnotationsMerged { copies, .. } = &o.kind {
            for (old, new) in copies {
                from.insert(new.as_str(), old.as_str());
            }
        }
    }
    from
}

/// The highlight and those it was copied from, back to the first (merged again and again).
fn lineage<'a>(id: &'a str, from: &std::collections::HashMap<&'a str, &'a str>) -> Vec<&'a str> {
    let mut chain = vec![id];
    while let Some(old) = from.get(chain[chain.len() - 1]) {
        if chain.contains(old) {
            break;
        }
        chain.push(old);
    }
    chain
}

impl Library {
    /// Who wrote this highlight or note (any paper): None when no log has it. A copy made by a
    /// merge (`AnnotationsMerged`) has the saves of the highlight it was copied from too.
    pub fn annotation_authors(&self, id: &str) -> Option<AnnotationAuthors> {
        let mut g = self.inner.lock().unwrap();
        let ops = g.store.read_ops(false).ok()?;
        let from = merged_from(&ops);
        let chain = lineage(id, &from);
        let mut saves: Vec<&Op> = ops
            .iter()
            .filter(|o| matches!(&o.kind, OpKind::AnnotationUpsert { annotation } if chain.contains(&annotation.id.as_str())))
            .collect();
        saves.sort_by(|a, b| (a.at, &a.device).cmp(&(b.at, &b.device)));
        let (first, last) = (saves.first()?, saves.last()?);
        Some(AnnotationAuthors {
            by_agents_only: saves.iter().all(|o| is_agent(&o.device)),
            created_by: first.device.clone(),
            last_by: last.device.clone(),
        })
    }

    /// The highlights and notes only agents ever saved (in one pass over the logs, for a list).
    pub fn agents_own_annotations(&self) -> std::collections::HashSet<String> {
        let mut g = self.inner.lock().unwrap();
        let Ok(ops) = g.store.read_ops(false) else { return Default::default() };
        let mut all: std::collections::HashMap<&str, bool> = Default::default();
        for o in &ops {
            if let OpKind::AnnotationUpsert { annotation } = &o.kind {
                *all.entry(annotation.id.as_str()).or_insert(true) &= is_agent(&o.device);
            }
        }
        let from = merged_from(&ops);
        all.keys()
            .filter(|id| lineage(id, &from).iter().all(|x| all.get(x).copied().unwrap_or(true)))
            .map(|id| id.to_string())
            .collect()
    }

    /// `export_bibtex` without fixing any citation key: the same text, nothing written. A key not
    /// fixed yet is the one the paper has now (`Paper::cite_key`), which may still change.
    pub fn bibtex_preview(&self, ids: Vec<String>) -> String {
        let ids = software::with_software(&self.inner.lock().unwrap(), ids);
        let papers = self.collect(ids);
        let (options, own) = {
            let g = self.inner.lock().unwrap();
            let own = papers.iter().filter_map(|p| g.state.bib_fields.get(&p.id).map(|f| (p.id.clone(), f.clone()))).collect();
            (g.state.bibtex_options.unwrap_or_default(), own)
        };
        export::bibtex_with(&papers, options, &own)
    }

    /// `latex_cite` without fixing any citation key ("" if none is known).
    pub fn latex_cite_preview(&self, ids: Vec<String>) -> String {
        let g = self.inner.lock().unwrap();
        let entries = if ids.iter().any(|id| software::split_id(id).is_some()) { software::keys(&g.state) } else { Default::default() };
        let keys: Vec<String> = ids.iter().filter_map(|id| g.state.cite_keys.get(id).or_else(|| entries.get(id)).cloned()).collect();
        if keys.is_empty() {
            String::new()
        } else {
            export::latex_cite(&keys)
        }
    }

    /// Of these papers, those whose citation key isn't fixed yet (it could still change).
    pub fn unfixed_cite_keys(&self, ids: &[String]) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        ids.iter().filter(|id| g.state.papers.contains_key(*id) && !g.state.fixed_keys.contains(*id)).cloned().collect()
    }

    /// Fixes the papers' citation keys as they are now, so they never change (as copying a
    /// citation in the apps does): (paper id, key, whether it was fixed just now).
    pub fn fix_cite_keys(&self, ids: Vec<String>) -> crate::model::Result<Vec<(String, String, bool)>> {
        let unfixed = self.unfixed_cite_keys(&ids);
        {
            let mut g = self.inner.lock().unwrap();
            g.fix_keys(&software::paper_ids(&ids))?;
        }
        let g = self.inner.lock().unwrap();
        Ok(ids.iter().filter_map(|id| g.state.cite_keys.get(id).map(|k| (id.clone(), k.clone(), unfixed.contains(id)))).collect())
    }
}

#[cfg(test)]
mod tests {
    use crate::model::*;
    use crate::Library;
    use std::sync::Arc;

    fn open(root: &std::path::Path, device: &str) -> Arc<Library> {
        let cache = root.parent().unwrap().join(format!("cache-{device}"));
        Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), device.into()).unwrap()
    }

    fn note(paper: &str, text: &str) -> Annotation {
        Annotation {
            id: String::new(), paper_id: paper.into(), kind: AnnotationKind::Note, color: "agent".into(), location: "paper".into(),
            position: String::new(), quote: String::new(), prefix: String::new(), suffix: String::new(), note: text.into(),
            created: 0, modified: 0, spans: String::new(),
        }
    }

    #[test]
    fn who_wrote_a_note() {
        let dir = std::env::temp_dir().join(format!("lunta-safety-{}", uuid::Uuid::new_v4()));
        let root = dir.join("lib");
        let mac = open(&root, "mac");
        let p = mac.add_paper(PaperMeta { title: "A paper".into(), ..Default::default() }, None, None, None).unwrap();
        let mine = mac.save_annotation(note(&p.id, "the user's")).unwrap();
        let agent = open(&root, "agent-1234");
        let _ = agent.refresh();
        let theirs = agent.save_annotation(note(&p.id, "the agent's")).unwrap();
        assert_eq!(agent.annotation_authors(&mine.id).map(|a| a.by_agents_only), Some(false));
        let a = agent.annotation_authors(&theirs.id).unwrap();
        assert!(a.by_agents_only);
        assert_eq!((a.created_by.as_str(), a.last_by.as_str()), ("agent-1234", "agent-1234"));
        // the user edits the agent's note: now it is the user's too
        let _ = mac.refresh();
        let mut edited = mac.annotation(theirs.id.clone()).unwrap();
        edited.note = "the agent's, corrected".into();
        mac.save_annotation(edited).unwrap();
        let _ = agent.refresh();
        assert_eq!(agent.annotation_authors(&theirs.id).map(|a| (a.by_agents_only, a.last_by)), Some((false, "mac".into())));
        assert!(agent.annotation_authors("no-such-note").is_none());
        assert!(agent.agents_own_annotations().is_empty(), "the user changed the agent's only note");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_merge_by_an_agent_keeps_who_wrote_the_notes() {
        let dir = std::env::temp_dir().join(format!("lunta-safety-{}", uuid::Uuid::new_v4()));
        let root = dir.join("lib");
        let mac = open(&root, "mac");
        let keep = mac.add_paper(PaperMeta { title: "A paper".into(), ..Default::default() }, None, None, None).unwrap();
        let dup = mac.add_paper(PaperMeta { title: "A paper, again".into(), ..Default::default() }, None, None, None).unwrap();
        mac.save_annotation(note(&dup.id, "the user's")).unwrap();
        let agent = open(&root, "agent-1234");
        let _ = agent.refresh();
        agent.save_annotation(note(&dup.id, "the agent's")).unwrap();
        agent.merge_papers(keep.id.clone(), vec![dup.id.clone()]).unwrap();
        let anns = agent.annotations(keep.id.clone());
        let by = |text: &str| anns.iter().find(|a| a.note == text).unwrap().id.clone();
        let (users, agents) = (by("the user's"), by("the agent's"));
        assert_eq!(agent.annotation_authors(&users).map(|a| (a.by_agents_only, a.created_by)), Some((false, "mac".into())));
        assert!(agent.annotation_authors(&agents).unwrap().by_agents_only);
        let own = agent.agents_own_annotations();
        assert!(own.contains(&agents) && !own.contains(&users), "{own:?}");
        // merged once more, by the agent: still the user's
        let third = agent.add_paper(PaperMeta { title: "A paper, third".into(), ..Default::default() }, None, None, None).unwrap();
        agent.merge_papers(third.id.clone(), vec![keep.id.clone()]).unwrap();
        let again = agent.annotations(third.id.clone()).into_iter().find(|a| a.note == "the user's").unwrap();
        assert_eq!(agent.annotation_authors(&again.id).map(|a| a.by_agents_only), Some(false));
        assert!(!agent.agents_own_annotations().contains(&again.id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn citing_without_writing() {
        let dir = std::env::temp_dir().join(format!("lunta-safety-{}", uuid::Uuid::new_v4()));
        let root = dir.join("lib");
        let lib = open(&root, "agent-1234");
        let p = lib
            .add_paper(PaperMeta { title: "Rims".into(), authors: vec!["Anna Kukanja".into()], date: "2024".into(), ..Default::default() }, None, None, None)
            .unwrap();
        let ops = || std::fs::read_to_string(root.join("ops/agent-1234.jsonl")).unwrap().lines().count();
        let before = ops();
        let key = lib.paper(p.id.clone()).unwrap().cite_key;
        assert!(lib.bibtex_preview(vec![p.id.clone()]).contains(&key));
        assert_eq!(lib.latex_cite_preview(vec![p.id.clone()]), format!("\\cite{{{key}}}"));
        assert_eq!(ops(), before, "a preview writes nothing");
        // the export the apps use gives the same text (and fixes the key)
        let unfixed = lib.unfixed_cite_keys(&[p.id.clone()]);
        let fixed = lib.fix_cite_keys(vec![p.id.clone()]).unwrap();
        assert_eq!(fixed, vec![(p.id.clone(), key.clone(), !unfixed.is_empty())]);
        assert!(lib.unfixed_cite_keys(&[p.id.clone()]).is_empty());
        assert_eq!(lib.fix_cite_keys(vec![p.id.clone()]).unwrap()[0].2, false, "fixed already");
        assert_eq!(lib.bibtex_preview(vec![p.id.clone()]), lib.export_bibtex(vec![p.id.clone()]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
