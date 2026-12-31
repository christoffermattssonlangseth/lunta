//! The citation map (issue #3): a paper's references and the works citing it as a graph, grown by
//! exploring a paper on it. Built from [`connected`](crate::connected)'s lookups (OpenAlex, when
//! the map opens or a paper on it is explored; kept for the session in that cache, nothing written or
//! synced). A citation is an edge from the citing work to the cited one; Similar papers are a separate,
//! undirected kind of link and never a citation. The apps draw it (Mac: CitationMap.swift; Windows and
//! Linux: desktop/src/citationmap.ts) and list the same connections for the keyboard.
use crate::connected::{self, PaperConnections};
use crate::foryou::text;
use crate::metadata::{self, DiscoverHit};
use crate::model::{CoreError, Paper, PaperMeta, Result};
use crate::Library;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How many of each list a paper adds to the map (the most cited first); the rest are counted in
/// [`CitationMap::notes`].
pub const PER_LIST: usize = 15;
/// No more papers than this on one map: exploring stops adding new ones there.
pub const MAX_NODES: usize = 300;

/// How two papers on the map are linked.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapLink {
    /// `from` cites `to` (an arrow from the citing paper to the cited one).
    Cites,
    /// OpenAlex lists them as related: not a citation, and without a direction.
    Similar,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct MapEdge {
    pub from: String,
    pub to: String,
    pub link: MapLink,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct MapNode {
    /// "lib:<paper id>" for a paper in the library, else "doi:<doi>", "pmid:<id>" or "title:<title>|<year>".
    pub key: String,
    pub hit: DiscoverHit,
    /// An empty abstract is final too (none found, or online lookups off).
    pub abstract_checked: bool,
    /// The paper the map started from.
    pub seed: bool,
    /// Its own connections are on the map.
    pub explored: bool,
    /// It can be explored: it has a DOI, PubMed ID or arXiv id, and (in the library) isn't kept from
    /// online lookups.
    pub explorable: bool,
    /// Only Similar links reach it: hidden while similar papers aren't shown.
    pub only_similar: bool,
}

#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct CitationMap {
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    /// Lists cut short ("Showing 15 of 212 works citing …"), and the map being full.
    pub notes: Vec<String>,
    /// Lookups that failed in part (the rest of the map is there).
    pub problems: Vec<String>,
}

/// The map's key for a work (see [`MapNode::key`]).
pub fn node_key(h: &DiscoverHit) -> String {
    if let Some(id) = h.in_library.as_deref().filter(|s| !s.is_empty()) {
        return format!("lib:{id}");
    }
    let doi = text::doi_key(&h.meta.doi);
    if !doi.is_empty() {
        return format!("doi:{doi}");
    }
    let pmid = h.meta.pmid.trim();
    if !pmid.is_empty() {
        return format!("pmid:{pmid}");
    }
    let title: String = h.meta.title.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    format!("title:{title}|{}", h.meta.date.get(..4).unwrap_or(""))
}

fn short_title(t: &str) -> String {
    let t = t.trim();
    if t.chars().count() <= 60 { t.to_string() } else { format!("{}…", t.chars().take(59).collect::<String>().trim_end()) }
}

impl CitationMap {
    fn index(&self, key: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.key == key)
    }

    /// The node for `h` (added, unless the map is full: then None). A work already on the map under
    /// another key (it was added to the library since, or is now found by its DOI) is that node: keys
    /// never change once given, as edges use them, but the node learns that it is in the library.
    fn node(&mut self, h: &DiscoverHit, explorable: bool) -> Option<String> {
        let key = node_key(h);
        if self.index(&key).is_some() {
            return Some(key);
        }
        let doi = text::doi_key(&h.meta.doi);
        let pmid = h.meta.pmid.trim();
        let same = |n: &MapNode| {
            (!doi.is_empty() && text::doi_key(&n.hit.meta.doi) == doi)
                || (!pmid.is_empty() && n.hit.meta.pmid.trim() == pmid)
                || (h.in_library.is_some() && n.hit.in_library == h.in_library)
        };
        if let Some(n) = self.nodes.iter_mut().find(|n| same(n)) {
            if n.hit.in_library.is_none() && h.in_library.is_some() {
                n.hit.in_library = h.in_library.clone();
                n.explorable = explorable;
            }
            return Some(n.key.clone());
        }
        if self.nodes.len() >= MAX_NODES {
            return None;
        }
        self.nodes.push(MapNode { key: key.clone(), hit: h.clone(), abstract_checked: false, seed: false, explored: false, explorable, only_similar: true });
        Some(key)
    }

    fn edge(&mut self, from: &str, to: &str, link: MapLink) {
        if from == to {
            return;
        }
        let same = |e: &MapEdge| {
            e.link == link && ((e.from == from && e.to == to) || (link == MapLink::Similar && e.from == to && e.to == from))
        };
        // a citation between the two replaces a Similar link (they are drawn once, as the citation)
        if link == MapLink::Cites {
            self.edges.retain(|e| !(e.link == MapLink::Similar && ((e.from == from && e.to == to) || (e.from == to && e.to == from))));
        } else if self.edges.iter().any(|e| e.link == MapLink::Cites && ((e.from == from && e.to == to) || (e.from == to && e.to == from))) {
            return;
        }
        if !self.edges.iter().any(same) {
            self.edges.push(MapEdge { from: from.into(), to: to.into(), link });
        }
    }

    fn refresh_similar_only(&mut self) {
        for i in 0..self.nodes.len() {
            let k = self.nodes[i].key.clone();
            let cited = self.nodes[i].seed || self.edges.iter().any(|e| e.link == MapLink::Cites && (e.from == k || e.to == k));
            self.nodes[i].only_similar = !cited;
        }
    }

    /// Adds `c`, the connections of the node `key`: its references (it cites them), the works citing
    /// it, and similar papers. Works already on the map are linked, not added again.
    pub fn add(&mut self, key: &str, c: &PaperConnections, explorable: impl Fn(&DiscoverHit) -> bool, per_list: usize) {
        let Some(i) = self.index(key) else { return };
        self.nodes[i].explored = true;
        let name = short_title(&self.nodes[i].hit.meta.title);
        let mut full = false;
        let lists: [(&Vec<DiscoverHit>, u32, MapLink, bool, &str); 3] = [
            (&c.references, c.references_count, MapLink::Cites, false, "references of"),
            (&c.cited_by, c.cited_by_count, MapLink::Cites, true, "works citing"),
            (&c.similar, 0, MapLink::Similar, false, "similar papers to"),
        ];
        for (list, count, link, cites_it, what) in lists {
            let shown = list.len().min(per_list);
            for h in list.iter().take(per_list) {
                let Some(k) = self.node(h, explorable(h)) else {
                    full = true;
                    continue;
                };
                if cites_it { self.edge(&k, key, link) } else { self.edge(key, &k, link) }
            }
            let total = (count as usize).max(list.len());
            if total > shown {
                self.notes.push(format!("Showing {shown} of {total} {what} “{name}”."));
            }
        }
        if full {
            self.notes.push(format!("The map is full ({MAX_NODES} papers): start a new map from a paper on it to go further."));
        }
        if let Some(p) = &c.problem {
            self.problems.push(format!("“{name}”: {p}"));
        }
        self.refresh_similar_only();
    }
}

// One answer per identifier for this open library. Concurrent selections share the request,
// without holding the library or cache lock over the network. Only public answers go here.
pub(crate) type AbstractCache = Mutex<HashMap<String, Arc<OnceLock<String>>>>;

fn abstract_key(meta: &PaperMeta) -> Option<String> {
    let doi = text::doi_key(&meta.doi);
    if !doi.is_empty() {
        return Some(format!("DOI:{doi}"));
    }
    let pmid = meta.pmid.trim().trim_start_matches("PMID:").trim();
    (!pmid.is_empty() && pmid.bytes().all(|b| b.is_ascii_digit())).then(|| format!("PMID:{pmid}"))
}

fn fetch_abstract(get: connected::Get, key: &str) -> String {
    let doi = key.strip_prefix("DOI:");
    let query = if let Some(d) = doi {
        let url = format!("https://api.openalex.org/works/doi:{}?select=abstract_inverted_index", metadata::enc(d));
        if let Ok(j) = get(&url) {
            let a = metadata::strip_tags(&metadata::inverted_abstract(&j["abstract_inverted_index"]));
            if !a.is_empty() { return a; }
        }
        format!("DOI:\"{d}\"")
    } else {
        format!("EXT_ID:{} AND SRC:MED", key.trim_start_matches("PMID:"))
    };
    if let Ok(j) = get(&metadata::europe_pmc_url(&query)) {
        let a = metadata::strip_tags(j["resultList"]["result"][0]["abstractText"].as_str().unwrap_or(""));
        if !a.is_empty() { return a; }
    }
    if let Some(d) = doi {
        if let Ok(j) = get(&metadata::crossref_url(d)) {
            let a = metadata::crossref_item(&j["message"]).abstract_text;
            if !a.is_empty() { return a; }
        }
    }
    let url = format!("https://api.semanticscholar.org/graph/v1/paper/{}?fields=abstract", metadata::enc(key));
    get(&url).ok().and_then(|j| j["abstract"].as_str().map(metadata::strip_tags)).unwrap_or_default()
}

impl Library {
    fn map_pmid_match(&self, meta: &PaperMeta) -> Option<Paper> {
        let pmid = meta.pmid.trim().trim_start_matches("PMID:").trim();
        if pmid.is_empty() || !pmid.bytes().all(|b| b.is_ascii_digit()) { return None; }
        let g = self.inner.lock().unwrap();
        let (id, _) = g.state.papers.iter().find(|(_, p)| {
            p.meta.pmid.trim().trim_start_matches("PMID:").trim() == pmid && !metadata::ids_conflict(&p.meta, meta)
        })?;
        Some(crate::paper_of(&g, id))
    }

    fn map_abstract_with(&self, get: connected::Get, meta: &PaperMeta) -> String {
        let saved = self.find_by_doi(meta.doi.clone()).or_else(|| self.map_pmid_match(meta)).or_else(|| self.find_by_title(meta));
        if let Some(p) = saved {
            if !p.meta.abstract_text.trim().is_empty() { return p.meta.abstract_text; }
            if p.no_lookups { return String::new(); }
        }
        if !meta.abstract_text.trim().is_empty() { return meta.abstract_text.clone(); }
        let Some(key) = abstract_key(meta) else { return String::new() };
        let answer = self.map_abstracts.lock().unwrap().entry(key.clone()).or_default().clone();
        answer.get_or_init(|| fetch_abstract(get, &key)).clone()
    }

    /// Prefer the library's text, including for a paper added since the map opened. Opening or
    /// growing a map never starts an abstract request.
    fn prepare_abstracts(&self, map: &mut CitationMap) {
        for n in &mut map.nodes {
            let meta = &mut n.hit.meta;
            // Some inverted indexes contain literal markup. Leave a saved abstract as written.
            if !n.abstract_checked && !n.seed && meta.abstract_text.contains(['<', '&']) {
                meta.abstract_text = metadata::strip_tags(&meta.abstract_text);
            }
            let saved = match &n.hit.in_library {
                Some(id) => self.paper(id.clone()),
                None => self.map_pmid_match(meta),
            };
            if let Some(p) = saved {
                n.hit.in_library = Some(p.id);
                n.explorable = !p.no_lookups && connected::lookup_key(&p.meta).is_some();
                if !p.meta.abstract_text.trim().is_empty() { meta.abstract_text = p.meta.abstract_text }
                if meta.url.is_empty() { meta.url = p.meta.url }
                if meta.doi.is_empty() { meta.doi = p.meta.doi }
                if meta.pmid.is_empty() { meta.pmid = p.meta.pmid }
                if p.no_lookups { n.abstract_checked = true }
            }
            if !meta.abstract_text.trim().is_empty() {
                n.abstract_checked = true;
            } else if let Some(key) = abstract_key(meta) {
                if let Some(a) = self.map_abstracts.lock().unwrap().get(&key).and_then(|v| v.get()) {
                    meta.abstract_text = a.clone();
                    n.abstract_checked = true;
                }
            } else {
                n.abstract_checked = true;
            }
        }
    }

    fn explorable(&self, h: &DiscoverHit) -> bool {
        match h.in_library.as_deref() {
            Some(id) => self.paper(id.to_string()).is_some_and(|p| !p.no_lookups && connected::lookup_key(&p.meta).is_some()),
            None => connected::lookup_key(&h.meta).is_some(),
        }
    }

    pub(crate) fn citation_map_with(&self, get: connected::Get, id: &str, refresh: bool, now: i64) -> Result<CitationMap> {
        let p = self.paper(id.to_string()).ok_or_else(|| CoreError::NotFound(id.to_string()))?;
        let c = self.paper_connections_with(get, id, refresh, now)?;
        if c.openalex.is_empty() {
            return Err(CoreError::Invalid("OpenAlex doesn't have this paper (yet), so there is no map of it.".into()));
        }
        let seed = DiscoverHit { meta: p.meta.clone(), cited_by: c.cited_by_count, open_access: false, in_library: Some(p.id.clone()) };
        let key = node_key(&seed);
        let mut map = CitationMap::default();
        map.nodes.push(MapNode { key: key.clone(), hit: seed, abstract_checked: false, seed: true, explored: false, explorable: true, only_similar: false });
        map.add(&key, &c, |h| self.explorable(h), PER_LIST);
        self.prepare_abstracts(&mut map);
        Ok(map)
    }

    pub(crate) fn citation_map_explore_with(&self, get: connected::Get, mut map: CitationMap, key: &str, refresh: bool, now: i64) -> Result<CitationMap> {
        let n = map.nodes.iter().find(|n| n.key == key).ok_or_else(|| CoreError::NotFound(key.to_string()))?;
        if !self.explorable(&n.hit) {
            return Err(CoreError::Invalid("This paper can't be looked up on OpenAlex (no DOI, PubMed ID or arXiv id, or it is kept from online lookups).".into()));
        }
        let c = match n.hit.in_library.clone() {
            Some(id) => self.paper_connections_with(get, &id, refresh, now)?,
            None => self.work_connections_with(get, &n.hit.meta, refresh, now)?,
        };
        // OpenAlex doesn't have it: said, and the paper stays unexplored (it may be there later)
        if c.openalex.is_empty() {
            return Err(CoreError::Invalid("OpenAlex doesn't have this paper (yet), so its connections can't be shown.".into()));
        }
        map.add(key, &c, |h| self.explorable(h), PER_LIST);
        self.prepare_abstracts(&mut map);
        Ok(map)
    }
}

#[uniffi::export]
impl Library {
    /// The selected paper's abstract, or an empty string. Blocking, with a short limit per source.
    pub fn map_abstract(&self, meta: PaperMeta) -> Result<String> {
        Ok(self.map_abstract_with(&|url| metadata::get_json_within(url, Some(Duration::from_secs(2))), &meta))
    }

    /// A citation map of a library paper (blocking: OpenAlex, as `paper_connections`): the paper, the
    /// most cited of its references and of the works citing it, and similar papers (shown only when
    /// asked for: `only_similar`). An error for a paper kept from online lookups, without an id, or
    /// that OpenAlex doesn't have.
    pub fn citation_map(&self, id: String, refresh: bool) -> Result<CitationMap> {
        self.citation_map_with(&crate::metadata::get_json, &id, refresh, now_ms())
    }

    /// `map` with the connections of its paper `key` added (blocking: OpenAlex, unless kept from
    /// earlier). Papers already on it are linked, not added again.
    pub fn citation_map_explore(&self, map: CitationMap, key: String, refresh: bool) -> Result<CitationMap> {
        self.citation_map_explore_with(&crate::metadata::get_json, map, &key, refresh, now_ms())
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
#[path = "citation_map_tests.rs"]
mod tests;
