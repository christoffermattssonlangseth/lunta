//! Software versions: the exact release of a tool a researcher used ("Scanpy 1.9.3, from Zenodo,
//! used on 12 March 2026"), kept with the paper that describes the tool (its methods paper) so it
//! can be cited next to it.
//!
//! The entries are the paper's (`OpKind::SetSoftware`, the latest wins; older versions skip the
//! op), and each is citable on its own: it has an id of its own, `<paper id>~sw-<entry id>`, which
//! `Library::paper` resolves to a citable `Paper` (CSL type "software"), so citing in Word and
//! Google Docs, the journal styles, BibTeX (`@software`), RIS (`COMP`) and CSL-JSON all take it as
//! they take a paper. In that `Paper` the version is kept in `meta.volume` and the day it was used
//! in `meta.accessed` (`worktype::Kind::Software`); its citation key is the paper's with the name
//! and version after it ("Wolf2018scanpy-scanpy-1.9.3"), unique in the library.

use crate::model::{Paper, PaperMeta};
use crate::store::State;
use crate::model::{CoreError, Result};
use crate::{Inner, Library};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// What joins a paper's id and an entry's in the entry's citable id.
pub const SEP: &str = "~sw-";

/// One release of a piece of software, as used.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SoftwareVersion {
    /// Stable within the paper (8 hex digits); "" for a new one (`set_software_versions` gives it one).
    pub id: String,
    /// "Scanpy", "CellProfiler".
    pub name: String,
    /// "1.9.3", "v4.2.1".
    pub version: String,
    /// The release's own DOI (Zenodo: "10.5281/zenodo.7552986"), if it has one.
    pub doi: String,
    /// Where it is (a repository, a release page).
    pub url: String,
    /// The day it was used ("2026-03-12").
    pub used: String,
    /// When the release came out ("2023-01-18" or "2023"); else citations take the year it was used.
    pub released: String,
    /// Who made it; empty: the paper's authors.
    pub authors: Vec<String>,
    /// Who published it ("Zenodo"); empty: Zenodo for a Zenodo DOI.
    pub publisher: String,
}

impl SoftwareVersion {
    fn cleaned(mut self) -> Self {
        for f in [&mut self.name, &mut self.version, &mut self.doi, &mut self.url, &mut self.used, &mut self.released, &mut self.publisher] {
            *f = f.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        self.doi = crate::metadata::normalize_doi(&self.doi);
        self.authors = self.authors.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
        self
    }
}

/// The entry's citable id.
pub fn entry_id(paper: &str, entry: &str) -> String {
    format!("{paper}{SEP}{entry}")
}

/// A citable id's paper and entry; None for a paper's own id.
pub fn split_id(id: &str) -> Option<(&str, &str)> {
    id.split_once(SEP).filter(|(p, e)| !p.is_empty() && !e.is_empty())
}

/// The entry's details as a citable work's.
pub fn meta_of(paper: &PaperMeta, e: &SoftwareVersion) -> PaperMeta {
    let publisher = if !e.publisher.is_empty() {
        e.publisher.clone()
    } else if e.doi.to_lowercase().starts_with("10.5281/") {
        "Zenodo".into()
    } else {
        String::new()
    };
    PaperMeta {
        title: e.name.clone(),
        authors: if e.authors.is_empty() { paper.authors.clone() } else { e.authors.clone() },
        date: if e.released.is_empty() { e.used.clone() } else { e.released.clone() },
        volume: e.version.clone(),
        publisher,
        doi: e.doi.clone(),
        url: e.url.clone(),
        accessed: e.used.clone(),
        work_type: "software".into(),
        ..Default::default()
    }
}

/// "scanpy-1.9.3": the entry's part of its key (ASCII letters, digits and `. + -` only).
fn key_tail(e: &SoftwareVersion) -> String {
    let name: String = crate::export::ascii_fold(&e.name).chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    let version: String = e.version.trim_start_matches(['v', 'V']).chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-')).collect();
    let name = if name.is_empty() { "software".to_string() } else { name };
    if version.is_empty() { name } else { format!("{name}-{version}") }
}

/// Every entry's citation key, by citable id: the paper's key, "-" and the entry's name and
/// version, with a letter after it where another key has that already (papers' keys first, then
/// entries in the order of their papers' ids and their own).
pub(crate) fn keys(state: &State) -> std::collections::BTreeMap<String, String> {
    let mut taken: HashSet<String> = state.cite_keys.values().map(|k| k.to_lowercase()).collect();
    let mut out = std::collections::BTreeMap::new();
    for (paper, entries) in &state.software {
        let Some(pk) = state.cite_keys.get(paper) else { continue };
        for e in entries {
            let k = crate::export::unique_key(&format!("{pk}-{}", key_tail(e)), &taken);
            taken.insert(k.to_lowercase());
            out.insert(entry_id(paper, &e.id), k);
        }
    }
    out
}

/// A citable id's work, if the paper and the entry are in the library.
pub(crate) fn citable(g: &Inner, id: &str) -> Option<Paper> {
    let (paper, entry) = split_id(id)?;
    let e = g.state.software.get(paper)?.iter().find(|e| e.id == entry)?;
    let p = g.state.papers.get(paper)?;
    Some(Paper {
        id: id.to_string(),
        meta: meta_of(&p.meta, e),
        added: p.date_added(),
        modified: p.modified,
        has_pdf: false,
        has_epub: false,
        has_audio: false,
        read: false,
        starred: false,
        must_read: false,
        collections: p.collections.iter().cloned().collect(),
        tags: vec![],
        annotation_count: 0,
        cite_key: keys(&g.state).remove(id).unwrap_or_default(),
        keep_from_ai: false, no_lookups: false,
    })
}

/// The ids with each paper's software right after it (once each), for exports.
pub(crate) fn with_software(g: &Inner, ids: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !out.contains(&id) {
            out.push(id.clone());
        }
        for e in g.state.software.get(&id).map(|v| v.as_slice()).unwrap_or(&[]) {
            let s = entry_id(&id, &e.id);
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

/// The papers' own ids for these ids (an entry's paper for an entry), to fix their keys.
pub(crate) fn paper_ids(ids: &[String]) -> Vec<String> {
    ids.iter().map(|id| split_id(id).map(|(p, _)| p.to_string()).unwrap_or_else(|| id.clone())).collect()
}

fn new_entry_id(taken: &[String]) -> String {
    loop {
        let id: String = uuid::Uuid::new_v4().simple().to_string().chars().take(8).collect();
        if !taken.contains(&id) {
            return id;
        }
    }
}

#[uniffi::export]
impl Library {
    /// The software versions kept with a paper (`SoftwareVersion`), in their order.
    pub fn software_versions(&self, paper: String) -> Vec<SoftwareVersion> {
        self.inner.lock().unwrap().state.software.get(&paper).cloned().unwrap_or_default()
    }

    /// Replaces the paper's software versions (synced). Entries without a name are left out; new
    /// ones (id "") get an id. Fixes the paper's citation key, which the entries' keys start
    /// with. Returns the entries as kept.
    pub fn set_software_versions(&self, paper: String, entries: Vec<SoftwareVersion>) -> Result<Vec<SoftwareVersion>> {
        let mut g = self.inner.lock().unwrap();
        if !g.state.papers.contains_key(&paper) {
            return Err(CoreError::NotFound(paper));
        }
        let mut ids: Vec<String> = entries.iter().map(|e| e.id.clone()).filter(|i| !i.is_empty()).collect();
        let mut kept: Vec<SoftwareVersion> = Vec::new();
        for e in entries.into_iter().map(SoftwareVersion::cleaned).filter(|e| !e.name.is_empty()) {
            let mut e = e;
            let id: String = e.id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            if id.is_empty() || kept.iter().any(|k| k.id == id) {
                e.id = new_entry_id(&ids);
                ids.push(e.id.clone());
            } else {
                e.id = id;
            }
            kept.push(e);
        }
        if g.state.software.get(&paper).cloned().unwrap_or_default() == kept {
            return Ok(kept);
        }
        g.fix_keys(std::slice::from_ref(&paper))?;
        g.write(crate::store::OpKind::SetSoftware { paper, entries: kept.clone() })?;
        Ok(kept)
    }

    /// The paper's software versions as citable works (ids `<paper>~sw-<entry>`, their keys),
    /// for showing and copying their citations.
    pub fn software_papers(&self, paper: String) -> Vec<Paper> {
        let g = self.inner.lock().unwrap();
        g.state.software.get(&paper).map(|v| v.iter().filter_map(|e| citable(&g, &entry_id(&paper, &e.id))).collect()).unwrap_or_default()
    }

    /// The search the citation add-ins use: a pasted DOI's paper (or software version), the
    /// library's search hits, and the software versions of the papers found (right after their
    /// paper) or whose name, version or DOI has every word of the query.
    pub fn search_citable(&self, query: String, limit: u32) -> Vec<Paper> {
        let q = query.trim().to_string();
        if q.is_empty() {
            return vec![];
        }
        let mut papers: Vec<Paper> = Vec::new();
        if let Some(p) = self.find_by_doi(q.clone()) {
            papers.push(p);
        }
        for h in self.search(q.clone(), limit).unwrap_or_default() {
            if !papers.iter().any(|p| p.id == h.paper.id) {
                papers.push(h.paper);
            }
        }
        papers.truncate(limit.max(1) as usize);
        let g = self.inner.lock().unwrap();
        if g.state.software.is_empty() {
            return papers;
        }
        let words: Vec<String> = q.to_lowercase().split_whitespace().map(str::to_string).collect();
        let doi = crate::metadata::normalize_doi(&q).to_lowercase();
        let mut out: Vec<Paper> = Vec::new();
        let mut extra: Vec<Paper> = Vec::new();
        for p in &papers {
            out.push(p.clone());
            for e in g.state.software.get(&p.id).map(|v| v.as_slice()).unwrap_or(&[]) {
                out.extend(citable(&g, &entry_id(&p.id, &e.id)));
            }
        }
        for (paper, entries) in &g.state.software {
            if papers.iter().any(|p| &p.id == paper) {
                continue;
            }
            for e in entries {
                let hay = format!("{} {} {}", e.name, e.version, e.doi).to_lowercase();
                let hit = (!doi.is_empty() && e.doi.to_lowercase() == doi) || words.iter().all(|w| hay.contains(w.as_str()));
                if hit {
                    extra.extend(citable(&g, &entry_id(paper, &e.id)));
                }
            }
        }
        // a match by DOI or name first: it is what was asked for
        extra.extend(out);
        extra
    }
}

#[cfg(test)]
#[path = "software_tests.rs"]
mod tests;
