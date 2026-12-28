//! An agent's proposal to organize papers (lunta-mcp's `propose_categories`), which the user
//! approves in the app; nothing changes until then.
//!
//! Kept as `category-proposals/<id>.json` in the library folder, the agent's request rather than a
//! change (so not in the op log), decided wherever the folder syncs. The file has the shape of
//! the general proposals of agent-safety's `propose_changes` (`crate::proposals` there: id,
//! agent, at, reason, changes as `{"kind": "tag", "paper", "tag", "on"}` and `{"kind": "folder",
//! "paper", "folder", "on"}`, status, decided_at, outcomes), with `"purpose": "categorize"` and
//! a folder's `parent` (a folder id, for subfolders) added, so those lists can show and apply
//! these too once both are in. Only additions can be proposed.
//!
//! **Apply** checks each change again against the library as it is then (the paper still
//! there, not in Recently Deleted, not kept away from AI; the parent folder still there) and
//! writes the ones that fit as the agent's ops (`Store::append_as`, in this device's log), so
//! Agent Changes lists them as the agent's run and one Undo takes them all back.

use super::{clean_name, folder_path, reuse, CategoryAdd};
use crate::model::*;
use crate::store::OpKind;
use crate::tidy::text;
use crate::Library;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

/// At most this many changes (one per paper and group) in one proposal.
pub const MAX_CHANGES: usize = 500;
pub const PURPOSE: &str = "categorize";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Change {
    Tag {
        paper: String,
        tag: String,
        on: bool,
    },
    Folder {
        paper: String,
        folder: String,
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Stored {
    id: String,
    agent: String,
    at: i64,
    reason: String,
    changes: Vec<Change>,
    status: String,
    #[serde(default)]
    decided_at: i64,
    #[serde(default)]
    outcomes: Vec<String>,
    #[serde(default)]
    purpose: String,
}

/// A paper of a proposed group.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct CategoryProposalPaper {
    /// The change's index (Apply's `only`).
    pub index: u32,
    pub paper_id: String,
    pub title: String,
    /// While waiting: why Apply would leave it ("" when it can be applied). After: "applied" or why not.
    pub problem: String,
}

/// A tag or folder the agent proposes, with its papers.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct CategoryProposalGroup {
    pub name: String,
    pub as_folder: bool,
    /// For a subfolder: its parent's path ("Neuroscience › Glia"); "" at the top.
    pub parent_path: String,
    /// No tag or folder with this name yet: Apply makes it.
    pub is_new: bool,
    pub papers: Vec<CategoryProposalPaper>,
}

/// An agent's proposal for the review sheet.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct CategoryProposal {
    pub id: String,
    pub agent: String,
    pub at: i64,
    pub reason: String,
    /// "waiting", "applied" or "rejected".
    pub status: String,
    pub groups: Vec<CategoryProposalGroup>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct CategorySkip {
    pub index: u32,
    pub title: String,
    pub reason: String,
}

/// What Apply did.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Default)]
pub struct CategoryOutcome {
    pub applied: u32,
    pub skipped: Vec<CategorySkip>,
    /// "Added the tag Glia to 4 papers; made the folder Spatial transcriptomics with 6."
    pub summary: String,
}

fn is_proposal_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

type Folders = BTreeMap<String, (String, Option<String>)>;

/// The folder called `name` under `parent` (case and plurals aside).
fn folder_named(folders: &Folders, name: &str, parent: &Option<String>) -> Option<String> {
    let k = text::name_key(name);
    folders.iter().find(|(_, (n, p))| p == parent && text::name_key(n) == k).map(|(id, _)| id.clone())
}

impl Library {
    fn category_proposals_dir(&self) -> PathBuf {
        self.inner.lock().unwrap().store.root.join("category-proposals")
    }

    fn read_stored(&self, id: &str) -> Result<Stored> {
        if !is_proposal_id(id) {
            return Err(CoreError::Invalid(format!("not a proposal id: {id:?}")));
        }
        let path = self.category_proposals_dir().join(format!("{id}.json"));
        let s = std::fs::read_to_string(&path).map_err(|_| CoreError::NotFound(format!("proposal {id}")))?;
        let st: Stored = serde_json::from_str(&s).map_err(|e| CoreError::Invalid(e.to_string()))?;
        if st.purpose != PURPOSE {
            return Err(CoreError::Invalid(format!("proposal {id} isn't one to organize papers")));
        }
        Ok(st)
    }

    fn write_stored(&self, p: &Stored) -> Result<()> {
        let dir = self.category_proposals_dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".{}.json.tmp", p.id));
        std::fs::write(&tmp, serde_json::to_string_pretty(p).map_err(|e| CoreError::Invalid(e.to_string()))?)?;
        std::fs::rename(&tmp, dir.join(format!("{}.json", p.id)))?;
        Ok(())
    }

    /// Why a change can't be applied now ("" when it can).
    fn problem(&self, c: &Change, folders: &Folders) -> String {
        let g = self.inner.lock().unwrap();
        let paper = match c {
            Change::Tag { paper, .. } | Change::Folder { paper, .. } => paper,
        };
        let Some(p) = g.state.papers.get(paper) else {
            return if g.state.trashed.contains_key(paper) { "The paper is in Recently Deleted".into() } else { "The paper isn't in the library".into() };
        };
        if p.trashed.is_some() {
            return "The paper is in Recently Deleted".into();
        }
        if p.keep_from_ai {
            return "The paper is kept away from AI".into();
        }
        match c {
            Change::Tag { tag, .. } if p.tags.contains(tag) => "It has the tag already".into(),
            Change::Folder { parent: Some(par), .. } if !folders.contains_key(par) => "The folder it was to go in isn't there any more".into(),
            Change::Folder { folder, parent, .. } => match folder_named(folders, folder, parent) {
                Some(id) if p.collections.contains(&id) => "It is in the folder already".into(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }

    fn shown_category(&self, p: &Stored) -> CategoryProposal {
        let (folders, titles, tags): (Folders, HashMap<String, String>, Vec<String>) = {
            let g = self.inner.lock().unwrap();
            let titles = p
                .changes
                .iter()
                .map(|c| match c {
                    Change::Tag { paper, .. } | Change::Folder { paper, .. } => paper,
                })
                .map(|id| (id.clone(), g.state.papers.get(id).map(|x| x.meta.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Untitled".into())))
                .collect();
            let tags = g.state.papers.values().flat_map(|x| x.tags.iter().cloned()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            (g.state.collections.clone(), titles, tags)
        };
        let mut groups: Vec<CategoryProposalGroup> = vec![];
        for (i, c) in p.changes.iter().enumerate() {
            let (name, as_folder, parent, paper) = match c {
                Change::Tag { tag, paper, .. } => (tag.clone(), false, None, paper),
                Change::Folder { folder, parent, paper, .. } => (folder.clone(), true, parent.clone(), paper),
            };
            let problem = if p.status == "waiting" { self.problem(c, &folders) } else { p.outcomes.get(i).cloned().unwrap_or_default() };
            // a kept-away paper's title isn't shown either (it was locked after the proposal)
            let title = if problem == "The paper is kept away from AI" { "A paper kept away from AI".into() } else { titles.get(paper).cloned().unwrap_or_default() };
            let row = CategoryProposalPaper { index: i as u32, paper_id: paper.clone(), title, problem };
            let parent_path = parent.as_deref().map(|x| folder_path(&folders, x)).unwrap_or_default();
            match groups.iter_mut().find(|g| g.name == name && g.as_folder == as_folder && g.parent_path == parent_path) {
                Some(g) => g.papers.push(row),
                None => {
                    let is_new = if as_folder { folder_named(&folders, &name, &parent).is_none() } else { !tags.contains(&name) };
                    groups.push(CategoryProposalGroup { name, as_folder, parent_path, is_new, papers: vec![row] });
                }
            }
        }
        CategoryProposal { id: p.id.clone(), agent: p.agent.clone(), at: p.at, reason: p.reason.clone(), status: p.status.clone(), groups }
    }

    /// Writes a proposal of these groups by this library's agent (its device id "agent-…"):
    /// names tidied and the user's own tag or folder name used when one matches; papers that
    /// have it already left out. A paper that isn't in the library (as the agent sees it: none
    /// kept away from AI) or a parent folder that isn't there is an error. Nothing in the
    /// library changes. Returns the proposal and how many changes it holds.
    pub fn propose_categories(&self, reason: &str, adds: Vec<CategoryAdd>) -> Result<(CategoryProposal, usize)> {
        let (agent, folders, tags) = {
            let g = self.inner.lock().unwrap();
            let tags: Vec<String> = g.state.papers.values().flat_map(|x| x.tags.iter().cloned()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            (g.store.device.clone(), g.state.collections.clone(), tags)
        };
        if !agent.starts_with("agent-") {
            return Err(CoreError::Invalid("only an agent proposes changes".into()));
        }
        let mut changes: Vec<Change> = vec![];
        for (gi, a) in adds.iter().enumerate() {
            let name = clean_name(&a.name);
            if name.is_empty() {
                return Err(CoreError::Invalid(format!("group {}: a name is needed", gi + 1)));
            }
            if let Some(par) = &a.parent {
                if !folders.contains_key(par) {
                    return Err(CoreError::NotFound(format!("group {}: no folder with id {par}", gi + 1)));
                }
            }
            let name = if a.as_folder {
                folder_named(&folders, &name, &a.parent).map(|id| folders[&id].0.clone()).unwrap_or(name)
            } else {
                reuse(&name, &tags).unwrap_or(name)
            };
            for id in &a.paper_ids {
                let Some(p) = self.paper(id.clone()) else {
                    return Err(CoreError::NotFound(format!("group {}: no paper with id {id}", gi + 1)));
                };
                let c = if a.as_folder {
                    Change::Folder { paper: id.clone(), folder: name.clone(), on: true, parent: a.parent.clone() }
                } else {
                    Change::Tag { paper: id.clone(), tag: name.clone(), on: true }
                };
                let already = match &c {
                    Change::Tag { tag, .. } => p.tags.contains(tag),
                    Change::Folder { folder, parent, .. } => folder_named(&folders, folder, parent).is_some_and(|f| p.collections.contains(&f)),
                };
                if !already && !changes.contains(&c) {
                    changes.push(c);
                }
            }
        }
        if changes.is_empty() {
            return Err(CoreError::Invalid("nothing to propose: the papers have these tags and folders already".into()));
        }
        if changes.len() > MAX_CHANGES {
            return Err(CoreError::Invalid(format!("{} changes; at most {MAX_CHANGES} in one proposal", changes.len())));
        }
        let at = now_ms();
        let id = format!("p{at:x}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
        let n = changes.len();
        let st = Stored { id, agent, at, reason: reason.trim().chars().take(500).collect(), changes, status: "waiting".into(), decided_at: 0, outcomes: vec![], purpose: PURPOSE.into() };
        self.write_stored(&st)?;
        Ok((self.shown_category(&st), n))
    }
}

#[uniffi::export]
impl Library {
    /// Agents' proposals to organize papers that wait for the user, newest first.
    pub fn category_proposals(&self) -> Vec<CategoryProposal> {
        let dir = self.category_proposals_dir();
        let mut out: Vec<Stored> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let id = name.strip_suffix(".json")?;
                if !is_proposal_id(id) {
                    return None;
                }
                // another kind of proposal (propose_changes) isn't read here
                let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok()?;
                if v.get("purpose").and_then(|p| p.as_str()) != Some(PURPOSE) {
                    return None;
                }
                serde_json::from_value::<Stored>(v).ok().filter(|s| s.status == "waiting" && s.id == id)
            })
            .collect();
        out.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.cmp(&b.id)));
        out.iter().map(|s| self.shown_category(s)).collect()
    }

    /// One proposal (waiting or decided).
    pub fn category_proposal(&self, id: String) -> Result<CategoryProposal> {
        Ok(self.shown_category(&self.read_stored(&id)?))
    }

    /// Applies a waiting proposal: the changes of `only` (indices; empty: all), each checked
    /// again and written as the agent's when it still fits (Agent Changes lists them, Undo All
    /// takes them back); the rest left, saying why. Only adds.
    pub fn apply_category_proposal(&self, id: String, only: Vec<u32>) -> Result<CategoryOutcome> {
        let mut st = self.read_stored(&id)?;
        if st.status != "waiting" {
            return Err(CoreError::Invalid(format!("the proposal was {} already", st.status)));
        }
        let mut out = CategoryOutcome::default();
        let mut outcomes = vec![String::new(); st.changes.len()];
        let mut made: HashMap<(Option<String>, String), String> = HashMap::new();
        let mut counts: Vec<(String, bool, bool, u32)> = vec![];
        {
            let mut folders: Folders = self.inner.lock().unwrap().state.collections.clone();
            for (i, c) in st.changes.iter().enumerate() {
                if !only.is_empty() && !only.contains(&(i as u32)) {
                    outcomes[i] = "Not picked".into();
                    continue;
                }
                let problem = self.problem(c, &folders);
                if !problem.is_empty() {
                    out.skipped.push(CategorySkip { index: i as u32, title: String::new(), reason: problem.clone() });
                    outcomes[i] = problem;
                    continue;
                }
                let mut ops = vec![];
                let (name, as_folder, is_new) = match c {
                    Change::Tag { paper, tag, .. } => {
                        let new = !self.tags().contains(tag);
                        ops.push(OpKind::Tag { paper: paper.clone(), tag: tag.clone(), present: true });
                        (tag.clone(), false, new)
                    }
                    Change::Folder { paper, folder, parent, .. } => {
                        let key = (parent.clone(), text::name_key(folder));
                        let mut new = false;
                        let fid = match folder_named(&folders, folder, parent).or_else(|| made.get(&key).cloned()) {
                            Some(f) => f,
                            None => {
                                let f = uuid::Uuid::new_v4().to_string();
                                ops.push(OpKind::CollectionUpsert { id: f.clone(), name: folder.clone(), parent: parent.clone() });
                                folders.insert(f.clone(), (folder.clone(), parent.clone()));
                                made.insert(key, f.clone());
                                new = true;
                                f
                            }
                        };
                        new |= made.values().any(|m| m == &fid);
                        ops.push(OpKind::Member { collection: fid, paper: paper.clone(), present: true });
                        (folder.clone(), true, new)
                    }
                };
                {
                    let mut g = self.inner.lock().unwrap();
                    for op in ops {
                        g.store.append_as(op, &st.agent)?;
                    }
                }
                outcomes[i] = "applied".into();
                out.applied += 1;
                match counts.iter_mut().find(|x| x.0 == name && x.1 == as_folder) {
                    Some(x) => x.3 += 1,
                    None => counts.push((name, as_folder, is_new, 1)),
                }
            }
        }
        {
            let mut g = self.inner.lock().unwrap();
            g.state = g.store.replay()?;
        }
        self.reindex_quick()?;
        let titles: HashMap<String, String> = st
            .changes
            .iter()
            .map(|c| match c {
                Change::Tag { paper, .. } | Change::Folder { paper, .. } => paper.clone(),
            })
            .filter_map(|id| self.paper(id.clone()).filter(|p| !p.keep_from_ai).map(|p| (id, p.meta.title)))
            .collect();
        for s in out.skipped.iter_mut() {
            let id = match &st.changes[s.index as usize] {
                Change::Tag { paper, .. } | Change::Folder { paper, .. } => paper,
            };
            s.title = titles.get(id).cloned().unwrap_or_else(|| "A paper".into());
        }
        let parts: Vec<String> = counts
            .iter()
            .map(|(name, folder, new, n)| {
                let papers = if *n == 1 { "1 paper".to_string() } else { format!("{n} papers") };
                match (folder, new) {
                    (false, _) => format!("tagged {papers} {name}"),
                    (true, true) => format!("made the folder {name} with {papers}"),
                    (true, false) => format!("put {papers} in {name}"),
                }
            })
            .collect();
        out.summary = if parts.is_empty() {
            "Nothing was changed.".into()
        } else {
            let s = parts.join("; ");
            let mut cs = s.chars();
            cs.next().map(|c| c.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default() + "."
        };
        st.status = "applied".into();
        st.decided_at = now_ms();
        st.outcomes = outcomes;
        self.write_stored(&st)?;
        Ok(out)
    }

    /// Rejects a waiting proposal: nothing changes in the library.
    pub fn reject_category_proposal(&self, id: String) -> Result<()> {
        let mut st = self.read_stored(&id)?;
        if st.status != "waiting" {
            return Err(CoreError::Invalid(format!("the proposal was {} already", st.status)));
        }
        st.status = "rejected".into();
        st.decided_at = now_ms();
        st.outcomes = vec!["rejected".into(); st.changes.len()];
        self.write_stored(&st)
    }
}
