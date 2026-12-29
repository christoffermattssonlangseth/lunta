//! The citation map (issue #3): a paper's references and the works citing it as a graph, grown by
//! exploring a paper on it. Built from [`connected`](crate::connected)'s lookups (OpenAlex, only when
//! the map opens or a paper on it is explored; kept for the session in that cache, nothing written or
//! synced). A citation is an edge from the citing work to the cited one; Similar papers are a separate,
//! undirected kind of link and never a citation. The apps draw it (Mac: CitationMap.swift; Windows and
//! Linux: desktop/src/citationmap.ts) and list the same connections for the keyboard.
use crate::connected::{self, PaperConnections};
use crate::foryou::text;
use crate::metadata::DiscoverHit;
use crate::model::{CoreError, Result};
use crate::Library;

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
        self.nodes.push(MapNode { key: key.clone(), hit: h.clone(), seed: false, explored: false, explorable, only_similar: true });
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

impl Library {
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
        map.nodes.push(MapNode { key: key.clone(), hit: seed, seed: true, explored: false, explorable: true, only_similar: false });
        map.add(&key, &c, |h| self.explorable(h), PER_LIST);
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
        Ok(map)
    }
}

#[uniffi::export]
impl Library {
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
