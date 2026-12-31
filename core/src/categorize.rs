//! **Organize**: papers grouped by what they are about, to add as tags or (sub)folders, and the
//! user's tags suggested for a new paper. Lunta proposes, the researcher decides: nothing here
//! changes the library until the user applies it (in the app's review sheet), and then only by
//! adding: no tag or folder of the user's is ever removed or renamed.
//!
//! - **Grouping** ([`Library::suggest_categories`]), on this device, no model, deterministic:
//!   each paper is a TF-IDF vector of its title and keywords (weight 2), its abstract's start, the
//!   text of its highlights and notes (weight 1), and the user's tags and folders it is in;
//!   papers are grouped by average-linkage clustering on cosine similarity (nearest-neighbour
//!   chain, cut at [`JOIN_AT`]). Each group comes with its top terms, the user's tags and folders
//!   that fit it (most of its papers have it already, or the tag's or folder's papers are like
//!   the group's) and a name: a fitting tag or folder first (reusing the user's names before
//!   making new ones), else its top term in sentence case. The on-device model or an agent may
//!   name the groups better ([`Library::categorize_prompt`], [`Library::categorize_names_from_answer`]).
//! - **Suggest Tags** ([`Library::suggest_tags`]): for a paper (just added), the tags the user put
//!   on the papers most like it, or whose name is in its title or keywords.
//! - **Proposals** (`proposal`): an agent's `propose_categories` (lunta-mcp) writes a proposal
//!   the user approves in the app; applied changes are written as the agent's, so Agent Changes
//!   lists them and one Undo takes them back.
//!
//! Papers kept away from AI (`Paper::keep_from_ai`) are left out of all of it: never grouped,
//! never given to a model, never suggested for or changed (the agent's library doesn't have
//! them at all: `Library::open_for_agent`).

pub mod proposal;
#[cfg(test)]
mod tests;

use crate::model::*;
use crate::tidy::text::{self, Terms};
use crate::tidy::{ModelPrompt, TagSuggestion, TidyChange, TagMark, FolderMark};
use crate::Library;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Papers this similar (cosine, average over the two groups' papers) or more are grouped.
pub const JOIN_AT: f32 = 0.12;
/// At most this many papers are grouped at once (the latest added).
pub const MAX_PAPERS: usize = 1500;
/// At most this many groups are returned (the largest).
pub const MAX_GROUPS: usize = 15;

/// What to organize.
#[derive(uniffi::Enum, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CategorizeScope {
    /// Every paper.
    Library,
    /// The papers in a folder (with its subfolders' papers).
    Folder { id: String },
    /// Papers in no folder and without tags.
    Unfiled,
    /// These papers (just added, say).
    Papers { ids: Vec<String> },
}

/// What the groups will become: the name each group is given prefers a fitting tag (tags), a
/// fitting folder (folders), or a subfolder of the scope's folder that fits (subfolders).
#[derive(uniffi::Enum, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CategorizeMode {
    Tags,
    Folders,
    Subfolders,
}

/// One of the user's folders that fits a group or a paper.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FolderFit {
    pub id: String,
    pub name: String,
    /// "Neuroscience › Glia".
    pub path: String,
    /// The share of the group's papers in it already (0–1).
    pub share: f64,
}

/// Papers that belong together.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CategoryGroup {
    /// "g1", "g2", … (in this answer).
    pub key: String,
    /// The name proposed: a fitting tag or folder of the user's (`existing`), else the top term.
    pub name: String,
    /// `name` is one of the user's tags or folders.
    pub existing: bool,
    pub paper_ids: Vec<String>,
    /// What its papers share most ("spatial transcriptomics", "Visium").
    pub top_terms: Vec<String>,
    /// The user's tags that fit it, best first.
    pub tags: Vec<String>,
    /// The user's folders that fit it, best first.
    pub folders: Vec<FolderFit>,
    /// How alike its papers are (mean cosine to the group's centre, 0–1).
    pub cohesion: f64,
}

/// One of the user's folders for a paper.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FolderSuggestion {
    pub paper_id: String,
    pub folder_id: String,
    pub folder_name: String,
    pub because: String,
    pub score: f64,
}

/// What `suggest_categories` found.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct CategorySuggestion {
    pub groups: Vec<CategoryGroup>,
    /// Papers in the scope that are like no other (left out of the groups).
    pub ungrouped: Vec<String>,
    /// For Unfiled and Papers: the user's tags for each paper (as Suggest Tags).
    pub tag_placements: Vec<TagSuggestion>,
    /// For Unfiled and Papers: the user's folders for each paper.
    pub folder_placements: Vec<FolderSuggestion>,
    /// Papers looked at.
    pub papers: u32,
    /// Papers in the scope left out because they are kept away from AI.
    pub kept_from_ai: u32,
}

/// One group to add, as the review sheet applies it: a tag, or a folder (under `parent`, a
/// folder id; a folder with the name there is reused).
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CategoryAdd {
    pub name: String,
    pub as_folder: bool,
    pub parent: Option<String>,
    pub paper_ids: Vec<String>,
}

// ---------------------------------------------------------------- vectors

/// A paper's features before weighting: term → weight. Tags and folders are "#t:" and "#f:".
fn features(p: &Paper, notes: &str, skip_folder: Option<&str>) -> (BTreeMap<String, f32>, Terms) {
    let mut t = text::terms(&p.meta);
    let mut f: BTreeMap<String, f32> = t.map.iter().map(|(k, (_, strong))| (k.clone(), if *strong { 2.0 } else { 1.0 })).collect();
    if !notes.trim().is_empty() {
        let mut n = Terms::default();
        text::add_text(&mut n, notes, false);
        for (k, (s, _)) in n.map {
            f.entry(k.clone()).or_insert(1.0);
            t.map.entry(k).or_insert((s, false));
        }
    }
    for tag in &p.tags {
        let k = text::name_key(tag);
        if !k.is_empty() {
            f.insert(format!("#t:{k}"), 2.5);
        }
    }
    for c in &p.collections {
        if Some(c.as_str()) != skip_folder {
            f.insert(format!("#f:{c}"), 2.0);
        }
    }
    (f, t)
}

type Vector = Vec<(u32, f32)>;

fn cosine(a: &Vector, b: &Vector) -> f32 {
    let (mut i, mut j, mut s) = (0, 0, 0.0f32);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                s += a[i].1 * b[j].1;
                i += 1;
                j += 1;
            }
        }
    }
    s
}

fn normalize(v: &mut Vector) {
    let n = v.iter().map(|x| x.1 * x.1).sum::<f32>().sqrt();
    if n > 0.0 {
        for x in v.iter_mut() {
            x.1 /= n;
        }
    }
}

/// The mean of some vectors, normalized.
fn centroid(vs: &[&Vector]) -> Vector {
    let mut m: BTreeMap<u32, f32> = BTreeMap::new();
    for v in vs {
        for (k, w) in v.iter() {
            *m.entry(*k).or_default() += *w;
        }
    }
    let mut v: Vector = m.into_iter().collect();
    normalize(&mut v);
    v
}

/// The papers as TF-IDF vectors over a shared vocabulary.
pub(crate) struct Space {
    pub papers: Vec<Paper>,
    pub vecs: Vec<Vector>,
    pub terms: Vec<Terms>,
    /// vocabulary index → key
    pub vocab: Vec<String>,
}

impl Space {
    /// `papers`: the library as the grouping sees it (kept-away papers already left out);
    /// `notes`: each paper's highlight and note text.
    pub fn new(papers: Vec<Paper>, notes: &HashMap<String, String>, skip_folder: Option<&str>) -> Space {
        let feats: Vec<(BTreeMap<String, f32>, Terms)> = papers.iter().map(|p| features(p, notes.get(&p.id).map(|s| s.as_str()).unwrap_or(""), skip_folder)).collect();
        let n = papers.len();
        let mut df: HashMap<&str, usize> = HashMap::new();
        for (f, _) in &feats {
            for k in f.keys() {
                *df.entry(k.as_str()).or_default() += 1;
            }
        }
        // a term only one paper has links nothing; one most papers have says nothing
        let too_common = if n >= 10 { (n as f64 * 0.6) as usize } else { n };
        let mut keys: Vec<&str> = df.iter().filter(|(_, &d)| d >= 2 && d <= too_common.max(2)).map(|(k, _)| *k).collect();
        keys.sort();
        let index: HashMap<&str, u32> = keys.iter().enumerate().map(|(i, k)| (*k, i as u32)).collect();
        let vecs: Vec<Vector> = feats
            .iter()
            .map(|(f, _)| {
                let mut v: Vector = f
                    .iter()
                    .filter_map(|(k, w)| {
                        let i = *index.get(k.as_str())?;
                        let idf = ((n as f32 + 1.0) / df[k.as_str()] as f32).ln().max(0.05);
                        Some((i, w * idf))
                    })
                    .collect();
                v.sort_by_key(|x| x.0);
                normalize(&mut v);
                v
            })
            .collect();
        let vocab = keys.iter().map(|k| k.to_string()).collect();
        Space { papers, vecs, terms: feats.into_iter().map(|x| x.1).collect(), vocab }
    }
}

// ---------------------------------------------------------------- grouping

/// Average-linkage clusters of `members` (indices into `vecs`) whose papers are at least
/// `join_at` alike, by the nearest-neighbour chain (O(n²); deterministic: ties go to the lower
/// index). Each cluster's indices ascending, clusters in no particular order.
pub(crate) fn cluster(vecs: &[Vector], members: &[usize], join_at: f32) -> Vec<Vec<usize>> {
    let n = members.len();
    if n == 0 {
        return vec![];
    }
    let mut sim = vec![0f32; n * n];
    for a in 0..n {
        for b in (a + 1)..n {
            let s = cosine(&vecs[members[a]], &vecs[members[b]]);
            sim[a * n + b] = s;
            sim[b * n + a] = s;
        }
    }
    let mut size = vec![1usize; n];
    let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![members[i]]).collect();
    let mut active = vec![true; n];
    let mut done: Vec<Vec<usize>> = vec![];
    let mut chain: Vec<usize> = vec![];
    loop {
        if chain.is_empty() {
            match (0..n).find(|&i| active[i]) {
                Some(i) => chain.push(i),
                None => break,
            }
        }
        let a = *chain.last().unwrap();
        let prev = if chain.len() >= 2 { Some(chain[chain.len() - 2]) } else { None };
        // a's nearest active cluster; the one before it in the chain wins a tie
        let mut best: Option<(usize, f32)> = prev.map(|p| (p, sim[a * n + p]));
        for b in 0..n {
            if b != a && active[b] && Some(b) != prev && best.map_or(true, |(_, s)| sim[a * n + b] > s) {
                best = Some((b, sim[a * n + b]));
            }
        }
        match best {
            Some((b, s)) if s >= join_at => {
                if Some(b) == prev {
                    chain.pop();
                    chain.pop();
                    // merge into the lower index
                    let (k, o) = if a < b { (a, b) } else { (b, a) };
                    let (sk, so) = (size[k] as f32, size[o] as f32);
                    for c in 0..n {
                        if active[c] && c != k && c != o {
                            let v = (sk * sim[k * n + c] + so * sim[o * n + c]) / (sk + so);
                            sim[k * n + c] = v;
                            sim[c * n + k] = v;
                        }
                    }
                    size[k] += size[o];
                    active[o] = false;
                    let moved = std::mem::take(&mut groups[o]);
                    groups[k].extend(moved);
                } else {
                    chain.push(b);
                }
            }
            _ => {
                // like nothing left closely enough: final
                active[a] = false;
                chain.pop();
                let mut g = std::mem::take(&mut groups[a]);
                g.sort();
                done.push(g);
            }
        }
    }
    done
}

/// A folder's path: "Parent › Child".
fn folder_path(folders: &BTreeMap<String, (String, Option<String>)>, id: &str) -> String {
    let mut parts = vec![];
    let mut cur = Some(id.to_string());
    let mut guard = 0;
    while let Some(c) = cur {
        guard += 1;
        if guard > 32 {
            break;
        }
        match folders.get(&c) {
            Some((name, parent)) => {
                parts.push(name.clone());
                cur = parent.clone();
            }
            None => break,
        }
    }
    parts.reverse();
    parts.join(" › ")
}

/// The folder and the folders under it.
fn subtree(folders: &BTreeMap<String, (String, Option<String>)>, id: &str) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = [id.to_string()].into();
    loop {
        let more: Vec<String> = folders.iter().filter(|(c, (_, p))| p.as_ref().is_some_and(|p| out.contains(p)) && !out.contains(*c)).map(|(c, _)| c.clone()).collect();
        if more.is_empty() {
            return out;
        }
        out.extend(more);
    }
}

/// The groups of the papers `scope` (indices into `space`) and what fits them.
pub(crate) fn groups(space: &Space, scope: &[usize], folders: &BTreeMap<String, (String, Option<String>)>, scope_folder: Option<&str>, mode: CategorizeMode) -> (Vec<CategoryGroup>, Vec<String>) {
    let mut found = cluster(&space.vecs, scope, JOIN_AT);
    let min = if scope.len() < 20 { 2 } else { 3 };
    let mut ungrouped: Vec<String> = vec![];
    found.retain(|g| {
        if g.len() < min {
            ungrouped.extend(g.iter().map(|&i| space.papers[i].id.clone()));
            false
        } else {
            true
        }
    });
    // largest first; ties by their first paper (stable)
    found.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
    for g in found.iter().skip(MAX_GROUPS) {
        ungrouped.extend(g.iter().map(|&i| space.papers[i].id.clone()));
    }
    found.truncate(MAX_GROUPS);

    // tag and folder → their papers (the whole space)
    let mut by_tag: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut by_folder: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, p) in space.papers.iter().enumerate() {
        for t in &p.tags {
            by_tag.entry(t.clone()).or_default().push(i);
        }
        for c in &p.collections {
            by_folder.entry(c.clone()).or_default().push(i);
        }
    }
    let scope_tree = scope_folder.map(|f| subtree(folders, f)).unwrap_or_default();

    let mut out = vec![];
    let mut used_names: HashSet<String> = HashSet::new();
    for (gi, g) in found.iter().enumerate() {
        let vs: Vec<&Vector> = g.iter().map(|&i| &space.vecs[i]).collect();
        let c = centroid(&vs);
        let cohesion = vs.iter().map(|v| cosine(v, &c) as f64).sum::<f64>() / vs.len() as f64;
        let members: HashSet<usize> = g.iter().copied().collect();

        // top terms: weight in the centre × the share of papers with it
        let mut scored: Vec<(f64, &str)> = c
            .iter()
            .filter_map(|(k, w)| {
                let key = space.vocab[*k as usize].as_str();
                if key.starts_with('#') {
                    return None;
                }
                let have = g.iter().filter(|&&i| space.terms[i].has(key)).count();
                if have < 2.min(g.len()) {
                    return None;
                }
                let words = key.split(' ').count() as f64;
                Some((*w as f64 * have as f64 / g.len() as f64 * (1.0 + 0.25 * (words - 1.0)), key))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
        // a word that is part of a better phrase adds nothing
        let mut top_keys: Vec<&str> = vec![];
        for (_, k) in &scored {
            if top_keys.len() >= 5 {
                break;
            }
            let dup = top_keys.iter().any(|t| t.split(' ').any(|w| k.split(' ').any(|v| v == w)));
            if !dup {
                top_keys.push(k);
            }
        }
        let label = |key: &str| {
            let mut surfaces: HashMap<String, usize> = HashMap::new();
            for &i in g {
                if let Some((s, strong)) = space.terms[i].map.get(key) {
                    *surfaces.entry(s.clone()).or_default() += if *strong { 2 } else { 1 };
                }
            }
            text::label(&surfaces)
        };
        let top_terms: Vec<String> = top_keys.iter().map(|k| label(k)).collect();
        // a tag or folder named like a term most of the group's papers have
        let named_like = |name: &str| {
            let k = text::name_key(name);
            !k.is_empty() && g.iter().filter(|&&i| space.terms[i].has(&k)).count() * 2 >= g.len()
        };

        // the user's tags that fit: most of the group has it, or its papers elsewhere are like
        // the group's, or its name is the group's top term
        let fit = |papers: &[usize]| -> (f64, f64) {
            let have = papers.iter().filter(|i| members.contains(i)).count();
            let share = have as f64 / g.len() as f64;
            let outside: Vec<&Vector> = papers.iter().filter(|i| !members.contains(i)).map(|&i| &space.vecs[i]).collect();
            let like = if outside.len() >= 2 { cosine(&centroid(&outside), &c) as f64 } else { 0.0 };
            (share, like)
        };
        let mut tags: Vec<(f64, String)> = by_tag
            .iter()
            .filter_map(|(t, ps)| {
                let (share, like) = fit(ps);
                let named = named_like(t);
                (share >= 0.5 || like >= 0.3 || named).then(|| (share + like + if named { 0.5 } else { 0.0 }, t.clone()))
            })
            .collect();
        tags.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut fs: Vec<(f64, FolderFit)> = by_folder
            .iter()
            .filter(|(f, _)| Some(f.as_str()) != scope_folder && folders.contains_key(*f))
            // organizing a folder into subfolders: its own subfolders
            .filter(|(f, _)| mode != CategorizeMode::Subfolders || scope_tree.contains(*f))
            .filter_map(|(f, ps)| {
                let (share, like) = fit(ps);
                let name = folders[f].0.clone();
                let named = named_like(&name);
                (share >= 0.5 || like >= 0.3 || named).then(|| (share + like + if named { 0.5 } else { 0.0 }, FolderFit { id: f.clone(), path: folder_path(folders, f), name, share }))
            })
            .collect();
        fs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.path.cmp(&b.1.path)));
        let tags: Vec<String> = tags.into_iter().take(3).map(|x| x.1).collect();
        let folder_fits: Vec<FolderFit> = fs.into_iter().take(3).map(|x| x.1).collect();

        // a name: the user's own first (an already used one isn't given twice)
        let own = match mode {
            CategorizeMode::Tags => tags.iter().find(|t| !used_names.contains(&text::name_key(t))).cloned(),
            _ => folder_fits.iter().map(|f| f.name.clone()).find(|n| !used_names.contains(&text::name_key(n))),
        };
        let (name, existing) = match own {
            Some(n) => (n, true),
            None => (top_terms.iter().find(|t| !used_names.contains(&text::name_key(t))).cloned().unwrap_or_else(|| format!("Group {}", gi + 1)), false),
        };
        used_names.insert(text::name_key(&name));
        let mut ids: Vec<&Paper> = g.iter().map(|&i| &space.papers[i]).collect();
        ids.sort_by(|a, b| b.added.cmp(&a.added).then(a.id.cmp(&b.id)));
        out.push(CategoryGroup {
            key: format!("g{}", gi + 1),
            name,
            existing,
            paper_ids: ids.iter().map(|p| p.id.clone()).collect(),
            top_terms,
            tags,
            folders: folder_fits,
            cohesion: (cohesion * 100.0).round() / 100.0,
        });
    }
    (out, ungrouped)
}

/// The user's tags and folders for each of `targets` (indices), from the papers most like it
/// (in `space`, not among the targets) and the tags whose name is in its title or keywords.
pub(crate) fn placements(space: &Space, targets: &[usize], folders: &BTreeMap<String, (String, Option<String>)>) -> (Vec<TagSuggestion>, Vec<FolderSuggestion>) {
    let target_set: HashSet<usize> = targets.iter().copied().collect();
    let others: Vec<usize> = (0..space.papers.len()).filter(|i| !target_set.contains(i) && (!space.papers[*i].tags.is_empty() || !space.papers[*i].collections.is_empty())).collect();
    let all_tags: BTreeSet<&String> = others.iter().flat_map(|&i| space.papers[i].tags.iter()).collect();
    let mut tag_out = vec![];
    let mut folder_out = vec![];
    for &t in targets {
        let p = &space.papers[t];
        let mut near: Vec<(f32, usize)> = others.iter().map(|&o| (cosine(&space.vecs[t], &space.vecs[o]), o)).filter(|x| x.0 >= 0.1).collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        near.truncate(10);
        let mut tags: BTreeMap<String, (f64, usize, f32)> = BTreeMap::new();
        let mut fols: BTreeMap<String, (f64, usize, f32)> = BTreeMap::new();
        for (s, o) in &near {
            for tag in &space.papers[*o].tags {
                let e = tags.entry(tag.clone()).or_default();
                e.0 += *s as f64;
                e.1 += 1;
                e.2 = e.2.max(*s);
            }
            for f in &space.papers[*o].collections {
                if folders.contains_key(f) {
                    let e = fols.entry(f.clone()).or_default();
                    e.0 += *s as f64;
                    e.1 += 1;
                    e.2 = e.2.max(*s);
                }
            }
        }
        let good = |(score, count, best): (f64, usize, f32)| (count >= 2 && score >= 0.3) || best >= 0.45;
        let mut ts: Vec<TagSuggestion> = vec![];
        for tag in &all_tags {
            if p.tags.contains(tag) {
                continue;
            }
            let key = text::name_key(tag);
            if key.chars().count() >= 3 && space.terms[t].strong(&key) {
                ts.push(TagSuggestion { paper_id: p.id.clone(), tag: (*tag).clone(), because: format!("“{tag}” is in its title or keywords"), score: 1.0 + tags.get(*tag).map_or(0.0, |x| x.0) });
            } else if let Some(x) = tags.get(*tag).copied().filter(|x| good(*x)) {
                let because = if x.1 == 1 { format!("a paper much like it is tagged {tag}") } else { format!("{} papers like it are tagged {tag}", x.1) };
                ts.push(TagSuggestion { paper_id: p.id.clone(), tag: (*tag).clone(), because, score: (x.0 * 100.0).round() / 100.0 });
            }
        }
        ts.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.tag.cmp(&b.tag)));
        tag_out.extend(ts.into_iter().take(3));
        let mut fsg: Vec<FolderSuggestion> = fols
            .into_iter()
            .filter(|(f, x)| !p.collections.contains(f) && good(*x))
            .map(|(f, x)| {
                let name = folders[&f].0.clone();
                let because = if x.1 == 1 { format!("a paper much like it is in {name}") } else { format!("{} papers like it are in {name}", x.1) };
                FolderSuggestion { paper_id: p.id.clone(), folder_name: folder_path(folders, &f), folder_id: f, because, score: (x.0 * 100.0).round() / 100.0 }
            })
            .collect();
        fsg.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.folder_id.cmp(&b.folder_id)));
        folder_out.extend(fsg.into_iter().take(2));
    }
    (tag_out, folder_out)
}

// ---------------------------------------------------------------- names

/// A name as a tag or folder: one line, spaces tidied, no quotes or markdown, at most 60
/// characters; sentence case unless it was written with capitals inside ("RNA-seq", "COVID-19").
pub fn clean_name(s: &str) -> String {
    let s = s.trim().trim_matches(|c: char| matches!(c, '"' | '“' | '”' | '\'' | '*' | '_' | '`' | '#')).trim();
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s: String = s.chars().take(60).collect();
    let s = s.trim().to_string();
    // Title Case Of Every Word → Sentence case (words with other capitals kept)
    let words: Vec<&str> = s.split(' ').collect();
    let plain = |w: &str| {
        let mut cs = w.chars();
        cs.next().is_some_and(|c| c.is_uppercase()) && cs.clone().count() > 0 && cs.all(|c| c.is_lowercase() || !c.is_alphabetic())
    };
    if words.len() > 1 && words.iter().skip(1).filter(|w| plain(w)).count() >= 1 {
        let mut out: Vec<String> = vec![];
        for (i, w) in words.iter().enumerate() {
            out.push(if i > 0 && plain(w) { w.to_lowercase() } else { w.to_string() });
        }
        return first_upper(&out.join(" "));
    }
    first_upper(&s)
}

fn first_upper(s: &str) -> String {
    let mut cs = s.chars();
    match cs.next() {
        Some(c) if c.is_lowercase() && !cs.clone().any(|x| x.is_uppercase()) => c.to_uppercase().collect::<String>() + cs.as_str(),
        _ => s.to_string(),
    }
}

/// The user's tag or folder with this name (case and plurals aside), to reuse it.
pub(crate) fn reuse<'a>(name: &str, existing: impl IntoIterator<Item = &'a String>) -> Option<String> {
    let k = text::name_key(name);
    if k.is_empty() {
        return None;
    }
    existing.into_iter().find(|e| text::name_key(e) == k).cloned()
}

pub const NAME_INSTRUCTIONS: &str = "You name groups of scientific papers in a researcher's library, the way the researcher would name a tag or folder. \
For each group you get the words its papers share and some of their titles. Name each group in 1 to 4 words, in sentence case (for example \"Spatial transcriptomics\" or \"Multiple sclerosis\"). \
When one of the researcher's existing names given fits a group, use that name exactly. \
Name the research topic, never the kind of paper (no \"Reviews\", \"Methods\", \"Other\", \"Miscellaneous\"). \
Answer only with one line per group, in the form: G1: Name. No other text.";

/// The model's prompt for naming the groups (titles cut short; at most 6 per group, ~12 groups
/// fit Apple's on-device model).
pub(crate) fn name_prompt(groups: &[CategoryGroup], titles: &HashMap<String, String>, existing: &[String]) -> ModelPrompt {
    let mut s = String::new();
    for (i, g) in groups.iter().enumerate() {
        s += &format!("G{}: shared words: {}\n", i + 1, g.top_terms.join(", "));
        for id in g.paper_ids.iter().take(6) {
            if let Some(t) = titles.get(id) {
                let t: String = crate::metadata::strip_tags(t).chars().take(110).collect();
                s += &format!("  - {}\n", t.trim());
            }
        }
        let fits: Vec<&str> = g.tags.iter().map(|t| t.as_str()).chain(g.folders.iter().map(|f| f.name.as_str())).collect();
        if !fits.is_empty() {
            s += &format!("  existing names that may fit: {}\n", fits.join(", "));
        }
    }
    let have = if existing.is_empty() { String::new() } else { format!("\nThe researcher's existing tags and folders: {}.\n", existing.iter().take(40).cloned().collect::<Vec<_>>().join(", ")) };
    ModelPrompt {
        instructions: NAME_INSTRUCTIONS.into(),
        prompt: format!("Groups:\n{s}{have}\nName each group, one per line: G1: Name."),
        max_tokens: 300,
        ids: groups.iter().map(|g| g.key.clone()).collect(),
    }
}

/// The groups named as the model answered (a line it got wrong, or a vague name, keeps the
/// name the group had; a name that is one of the user's is written as theirs).
pub(crate) fn names_from_answer(prompt: &ModelPrompt, answer: &str, groups: &[CategoryGroup], existing: &[String]) -> Vec<CategoryGroup> {
    let answer = crate::tidy::without_thinking(answer);
    let re = Regex::new(r"(?i)^\s*(?:[-*•]\s*)?\**\s*G\s*(\d+)\s*\**\s*[:.)–—-]\s*(.+?)\s*$").unwrap();
    const VAGUE: [&str; 9] = ["other", "miscellaneous", "misc", "general", "various", "uncategorized", "review", "method", "paper"];
    let mut out = groups.to_vec();
    let mut taken: HashSet<String> = HashSet::new();
    let mut named: HashMap<usize, String> = HashMap::new();
    for line in answer.lines() {
        let Some(c) = re.captures(line) else { continue };
        let Some(n) = c[1].parse::<usize>().ok().filter(|&n| n >= 1 && n <= prompt.ids.len()) else { continue };
        let name = clean_name(&c[2]);
        let key = text::name_key(&name);
        if key.is_empty() || name.chars().count() > 48 || VAGUE.contains(&key.as_str()) || named.contains_key(&(n - 1)) || !taken.insert(key) {
            continue;
        }
        named.insert(n - 1, name);
    }
    for (i, g) in out.iter_mut().enumerate() {
        let Some(key) = prompt.ids.get(i) else { continue };
        if &g.key != key {
            continue;
        }
        if let Some(name) = named.remove(&i) {
            match reuse(&name, existing) {
                Some(own) => {
                    g.name = own;
                    g.existing = true;
                }
                None => {
                    g.name = name;
                    g.existing = false;
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- the library

impl Library {
    /// The papers the grouping may look at (kept-away and trashed ones left out), with their
    /// highlight and note text, and the folders.
    pub(crate) fn categorize_space(&self, skip_folder: Option<&str>) -> (Space, BTreeMap<String, (String, Option<String>)>, Vec<String>) {
        let (notes, folders, kept) = {
            let g = self.inner.lock().unwrap();
            let kept: Vec<String> = g.state.papers.iter().filter(|(_, p)| p.keep_from_ai).map(|(id, _)| id.clone()).collect();
            let notes: HashMap<String, String> = g
                .state
                .annotations
                .iter()
                .map(|(pid, m)| (pid.clone(), m.values().map(|a| format!("{}. {}", a.quote, a.note)).collect::<Vec<_>>().join("\n")))
                .collect();
            (notes, g.state.collections.clone(), kept)
        };
        let mut papers = self.full_papers(PaperFilter::default(), SortKey::Added);
        papers.retain(|p| !p.keep_from_ai);
        papers.truncate(MAX_PAPERS * 2);
        (Space::new(papers, &notes, skip_folder), folders, kept)
    }
}

#[uniffi::export]
impl Library {
    /// Groups of alike papers in `scope`, with their top terms and the user's tags and folders
    /// that fit, to add as tags or (sub)folders (`mode` picks which of the user's names each
    /// group is given first). On this device, no model; papers kept away from AI are left out.
    pub fn suggest_categories(&self, scope: CategorizeScope, mode: CategorizeMode) -> CategorySuggestion {
        let folder = match &scope {
            CategorizeScope::Folder { id } => Some(id.clone()),
            _ => None,
        };
        let (space, folders, kept) = self.categorize_space(folder.as_deref());
        let kept: HashSet<String> = kept.into_iter().collect();
        let tree = folder.as_ref().map(|f| subtree(&folders, f)).unwrap_or_default();
        let mut scope_idx: Vec<usize> = (0..space.papers.len())
            .filter(|&i| {
                let p = &space.papers[i];
                match &scope {
                    CategorizeScope::Library => true,
                    CategorizeScope::Folder { .. } => p.collections.iter().any(|c| tree.contains(c)),
                    CategorizeScope::Unfiled => p.collections.iter().all(|c| !folders.contains_key(c)) && p.tags.is_empty(),
                    CategorizeScope::Papers { ids } => ids.contains(&p.id),
                }
            })
            .collect();
        scope_idx.truncate(MAX_PAPERS);
        let kept_in_scope = match &scope {
            CategorizeScope::Library => kept.len(),
            CategorizeScope::Papers { ids } => ids.iter().filter(|i| kept.contains(*i)).count(),
            CategorizeScope::Folder { .. } | CategorizeScope::Unfiled => {
                let g = self.inner.lock().unwrap();
                kept.iter()
                    .filter(|id| {
                        g.state.papers.get(*id).is_some_and(|p| match &scope {
                            CategorizeScope::Folder { .. } => p.collections.iter().any(|c| tree.contains(c)),
                            _ => p.collections.iter().all(|c| !folders.contains_key(c)) && p.tags.is_empty(),
                        })
                    })
                    .count()
            }
        };
        let (groups, ungrouped) = groups(&space, &scope_idx, &folders, folder.as_deref(), mode);
        let (tag_placements, folder_placements) = match scope {
            CategorizeScope::Unfiled | CategorizeScope::Papers { .. } => placements(&space, &scope_idx, &folders),
            _ => (vec![], vec![]),
        };
        CategorySuggestion { groups, ungrouped, tag_placements, folder_placements, papers: scope_idx.len() as u32, kept_from_ai: kept_in_scope as u32 }
    }

    /// The user's tags for a paper (just added, say), from the papers most like it and the
    /// tags whose name is in its title or keywords; at most three, best first. Nothing for a
    /// paper kept away from AI. Suggestions only: `apply_tag_suggestions` adds the ones approved.
    pub fn suggest_tags(&self, paper_id: String) -> Vec<TagSuggestion> {
        let (space, folders, _) = self.categorize_space(None);
        let Some(i) = space.papers.iter().position(|p| p.id == paper_id) else { return vec![] };
        placements(&space, &[i], &folders).0
    }

    /// The model's prompt for naming the groups of a suggestion (only their shared words and
    /// up to six titles each; kept-away papers are in no group). Give the answer to
    /// `categorize_names_from_answer`.
    pub fn categorize_prompt(&self, groups: Vec<CategoryGroup>) -> ModelPrompt {
        let titles: HashMap<String, String> = {
            let g = self.inner.lock().unwrap();
            groups.iter().flat_map(|x| x.paper_ids.iter()).filter_map(|id| g.state.papers.get(id).filter(|p| !p.keep_from_ai).map(|p| (id.clone(), p.meta.title.clone()))).collect()
        };
        name_prompt(&groups, &titles, &self.own_names())
    }

    /// The groups with the names the model gave them (`categorize_prompt`'s answer).
    pub fn categorize_names_from_answer(&self, prompt: ModelPrompt, answer: String, groups: Vec<CategoryGroup>) -> Vec<CategoryGroup> {
        names_from_answer(&prompt, &answer, &groups, &self.own_names())
    }

    /// Adds the approved groups, as the user: each a tag on its papers, or a folder (one with the
    /// name under the parent reused, else made) with its papers put in. Only adds; papers kept
    /// away from AI or not in the library are left out. Undo with `undo_tidy_change`.
    pub fn apply_categories(&self, adds: Vec<CategoryAdd>) -> Result<TidyChange> {
        let mut ch = TidyChange::default();
        let mut counts: Vec<String> = vec![];
        let tags = self.tags();
        let mut made: HashMap<(Option<String>, String), String> = HashMap::new();
        for a in &adds {
            let name = clean_name(&a.name);
            if name.is_empty() {
                continue;
            }
            let papers: Vec<Paper> = a.paper_ids.iter().filter_map(|id| self.paper(id.clone())).filter(|p| !p.keep_from_ai).collect();
            if papers.is_empty() {
                continue;
            }
            let mut n = 0;
            if a.as_folder {
                if let Some(parent) = &a.parent {
                    if !self.collections().iter().any(|c| &c.id == parent) {
                        return Err(CoreError::NotFound(format!("folder {parent}")));
                    }
                }
                let key = (a.parent.clone(), text::name_key(&name));
                let existing = self.collections().into_iter().find(|c| c.parent == a.parent && text::name_key(&c.name) == key.1).map(|c| c.id);
                let id = match existing.or_else(|| made.get(&key).cloned()) {
                    Some(id) => id,
                    None => {
                        let c = self.create_collection(name.clone(), a.parent.clone())?;
                        ch.created_folders.push(c.id.clone());
                        made.insert(key, c.id.clone());
                        c.id
                    }
                };
                for p in &papers {
                    if !p.collections.contains(&id) && !ch.members.iter().any(|m| m.collection == id && m.paper_id == p.id) {
                        self.set_membership(id.clone(), p.id.clone(), true)?;
                        ch.members.push(FolderMark { collection: id.clone(), paper_id: p.id.clone() });
                        n += 1;
                    }
                }
            } else {
                let tag = reuse(&name, &tags).unwrap_or(name.clone());
                for p in &papers {
                    if !p.tags.contains(&tag) && !ch.tags.iter().any(|t| t.paper_id == p.id && t.tag == tag) {
                        self.set_tag(p.id.clone(), tag.clone(), true)?;
                        ch.tags.push(TagMark { paper_id: p.id.clone(), tag: tag.clone() });
                        n += 1;
                    }
                }
            }
            if n > 0 {
                counts.push(format!("{name} ({n})"));
            }
        }
        ch.summary = match (ch.tags.is_empty(), ch.members.is_empty(), counts.len()) {
            (_, _, 0) => "Nothing to add.".into(),
            (false, true, 1) => format!("Added the tag {}.", counts[0]),
            (true, false, 1) => format!("Filed papers in {}.", counts[0]),
            _ => format!("Organized papers: {}.", counts.join(", ")),
        };
        Ok(ch)
    }
}

impl Library {
    /// The user's tags and folder names, as a model may see them: none used only by papers kept
    /// away from AI.
    pub(crate) fn own_names(&self) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        let open = || g.state.papers.values().filter(|p| !p.keep_from_ai);
        let kept_only = |c: &String| !open().any(|p| p.collections.contains(c)) && g.state.papers.values().any(|p| p.collections.contains(c));
        let tags: BTreeSet<String> = open().flat_map(|p| p.tags.iter().cloned()).collect();
        let mut v: Vec<String> = tags.into_iter().collect();
        v.extend(g.state.collections.iter().filter(|(id, _)| !kept_only(id)).map(|(_, (n, _))| n.clone()));
        let mut seen = HashSet::new();
        v.retain(|n| seen.insert(text::name_key(n)));
        v
    }
}
