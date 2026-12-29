//! A review's corpus, systematically: chosen sections of every paper in it searched for terms
//! (`scan_sections`), with what was searched and what couldn't be; and the corpus frozen as a
//! portable manifest, compared with an earlier one (`snapshot`, `diff`).
//!
//! Scanning searches the papers' own text only (the reading view, else fulltext.txt), never the
//! user's notes unless asked, and tells three outcomes apart: the section searched with no match,
//! the section not found in the paper, and no text of the paper on this device.
//!
//! The manifest holds what identifies each paper and its sources, not the papers: ids, DOI and
//! other identifiers, title, first author, year, journal, type, what text is available, a
//! fingerprint of each local file (FNV-1a of its bytes, the same on every device) and the
//! publication warnings Lunta's checks recorded. No paths, notes, tags, abstracts or text.

use super::{bare_title, PaperText};
use crate::model::*;
use crate::Library;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Section kinds asked for by name: a request for one matches headings with any of its words
/// ("Methods" finds "Materials and Methods", "Patients and Methods", "Experimental Procedures").
const KINDS: &[(&str, &[&str])] = &[
    ("methods", &["method", "materials", "experimental procedure", "experimental design", "study design", "participants", "procedures", "statistical analys"]),
    ("results", &["result", "findings"]),
    ("discussion", &["discussion"]),
    ("introduction", &["introduction", "background"]),
    ("abstract", &["abstract", "summary"]),
    ("conclusions", &["conclusion"]),
    ("limitations", &["limitation"]),
];

/// Whether a section heading is one of the sections asked for.
pub fn section_matches(title: &str, wanted: &str) -> bool {
    let t = bare_title(title);
    let w = bare_title(wanted);
    if t.is_empty() || w.is_empty() {
        return false;
    }
    if t == w || t.starts_with(&w) || t.contains(&w) {
        return true;
    }
    let kind = KINDS.iter().find(|(k, words)| w == *k || (w.len() >= 4 && (k.starts_with(&w) || w.starts_with(k))) || words.iter().any(|x| w == *x));
    kind.is_some_and(|(_, words)| words.iter().any(|x| t.contains(x)))
}

/// A term's pattern: case aside, at a word's start ("blind" finds "blinded", "blinding"),
/// spaces as any whitespace or hyphen ("sample size" finds "sample-size").
fn term_re(term: &str) -> Option<regex::Regex> {
    let words: Vec<String> = term.split_whitespace().map(regex::escape).collect();
    if words.is_empty() {
        return None;
    }
    regex::Regex::new(&format!(r"(?i)(?:^|[^\p{{L}}\p{{N}}]){}", words.join(r"[\s\-‐–]+"))).ok()
}

/// A sentence that matched.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanHit {
    pub section_id: String,
    pub section: String,
    pub terms: Vec<String>,
    pub sentence: String,
}

/// What happened with one paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanStatus {
    /// Some sentence in the sections matched.
    Matched,
    /// The sections were there and searched; nothing matched.
    NoMatch,
    /// None of the sections asked for is in the paper (its headings are listed).
    SectionMissing,
    /// No text of the paper on this device (no reading view or full text).
    NoText,
}

impl ScanStatus {
    pub fn key(self) -> &'static str {
        match self {
            ScanStatus::Matched => "matched",
            ScanStatus::NoMatch => "no_match",
            ScanStatus::SectionMissing => "section_missing",
            ScanStatus::NoText => "no_text",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaperScan {
    pub paper_id: String,
    pub status: ScanStatus,
    /// The sections searched ("s4 Materials and Methods"); with no sections asked for, all but
    /// back matter.
    pub searched: Vec<String>,
    /// The paper's headings, when the sections asked for weren't among them.
    pub headings: Vec<String>,
    /// Every matching sentence (the caller shows a few).
    pub hits: Vec<ScanHit>,
    /// Which terms matched somewhere in the sections.
    pub terms_found: Vec<String>,
    pub source: &'static str,
}

/// Scans one paper's text: the sections asked for (with their subsections; none asked: every
/// section but references and other back matter), each sentence against the terms.
pub fn scan_text(paper_id: &str, text: Option<&PaperText>, sections: &[String], terms: &[String]) -> PaperScan {
    let mut out = PaperScan { paper_id: paper_id.into(), status: ScanStatus::NoText, searched: vec![], headings: vec![], hits: vec![], terms_found: vec![], source: "" };
    let Some(t) = text else { return out };
    out.source = t.source.key();
    let res: Vec<(String, regex::Regex)> = terms.iter().filter_map(|x| Some((x.clone(), term_re(x)?))).collect();
    // the sections to search, each once (a subsection of one asked for comes with it)
    let mut chosen: BTreeSet<usize> = BTreeSet::new();
    for (i, s) in t.sections.iter().enumerate() {
        let asked = if sections.is_empty() { !s.is_back_matter() } else { sections.iter().any(|w| section_matches(&s.title, w)) };
        if asked && !chosen.contains(&i) {
            chosen.extend(if sections.is_empty() { i..i + 1 } else { t.span(i, true) });
        }
    }
    if chosen.is_empty() {
        out.status = ScanStatus::SectionMissing;
        out.headings = t.sections.iter().filter(|s| !s.title.is_empty()).map(|s| s.title.clone()).collect();
        return out;
    }
    let mut found: BTreeSet<String> = BTreeSet::new();
    for &i in &chosen {
        let s = &t.sections[i];
        out.searched.push(if s.title.is_empty() { format!("{} (before the first heading)", s.id) } else { format!("{} {}", s.id, s.title) });
        for line in &s.lines {
            for sentence in crate::sentences::sentences(line) {
                let matched: Vec<String> = res.iter().filter(|(_, r)| r.is_match(&sentence)).map(|(x, _)| x.clone()).collect();
                if matched.is_empty() {
                    continue;
                }
                found.extend(matched.iter().cloned());
                out.hits.push(ScanHit { section_id: s.id.clone(), section: s.title.clone(), terms: matched, sentence });
            }
        }
    }
    out.terms_found = terms.iter().filter(|x| found.contains(*x)).cloned().collect();
    out.status = if out.hits.is_empty() { ScanStatus::NoMatch } else { ScanStatus::Matched };
    out
}

impl Library {
    /// `scan_text` for a library paper.
    pub fn scan_paper(&self, id: &str, sections: &[String], terms: &[String]) -> PaperScan {
        scan_text(id, self.paper_text(id).as_ref(), sections, terms)
    }
}

// ---------------------------------------------------------------- manifest

/// The manifest's format, in its `format` field.
pub const MANIFEST_FORMAT: &str = "lunta-review-manifest";
pub const MANIFEST_VERSION: u32 = 1;

/// FNV-1a of a local file's bytes, "fnv1a64:<hex>"; None when it isn't on this device.
fn fingerprint(lib: &Library, id: &str, kind: FileKind) -> Option<String> {
    if lib.file_status(id.to_string(), kind) != FileStatus::Local {
        return None;
    }
    let bytes = std::fs::read(lib.file_path(id.to_string(), kind)?).ok()?;
    Some(format!("fnv1a64:{}", crate::figmark::hash_bytes(&bytes)))
}

fn first_author(m: &PaperMeta) -> String {
    m.authors.first().map(|a| a.trim().to_string()).unwrap_or_default()
}

/// The publication warnings recorded for a paper: "retracted", "concern", "corrected",
/// "published_version_available".
fn warnings(u: Option<&crate::checks::PaperUpdates>) -> Vec<String> {
    let Some(u) = u else { return vec![] };
    let mut w = vec![];
    let level = format!("{:?}", crate::checks::updates_level(u.clone())).to_lowercase();
    if level != "none" {
        w.push(level);
    }
    if u.published.is_some() {
        w.push("published_version_available".into());
    }
    w
}

/// One paper's entry in a manifest.
pub fn manifest_entry(lib: &Library, p: &Paper, updates: Option<&crate::checks::PaperUpdates>) -> Value {
    let m = &p.meta;
    let local = |k| lib.file_status(p.id.clone(), k) == FileStatus::Local;
    let has = |k| lib.file_status(p.id.clone(), k) != FileStatus::Missing;
    let text = if has(FileKind::Epub) {
        "reading_view"
    } else if has(FileKind::Fulltext) {
        "full_text"
    } else if has(FileKind::Pdf) {
        "pdf_only"
    } else if !m.abstract_text.trim().is_empty() {
        "abstract_only"
    } else {
        "details_only"
    };
    let mut fp = serde_json::Map::new();
    for (k, kind) in [("pdf", FileKind::Pdf), ("reading_view", FileKind::Epub), ("full_text", FileKind::Fulltext)] {
        if let Some(f) = fingerprint(lib, &p.id, kind) {
            fp.insert(k.into(), json!(f));
        } else if has(kind) && !local(kind) {
            fp.insert(k.into(), json!("not_on_this_device"));
        }
    }
    json!({
        "id": p.id,
        "doi": crate::metadata::normalize_doi(&m.doi),
        "pmid": m.pmid.trim(),
        "pmcid": m.pmcid.trim(),
        "arxiv": m.arxiv.trim(),
        "title": m.title.trim(),
        "first_author": first_author(m),
        "year": m.year(),
        "journal": m.journal.trim(),
        "type": m.work_type,
        "text": text,
        "fingerprints": Value::Object(fp),
        "warnings": warnings(updates),
    })
}

/// A manifest of these papers (`corpus`: what it is of, e.g. {"collection": "Rim lesions"}).
pub fn snapshot(lib: &Library, papers: &[Paper], corpus: Value, made_ms: i64) -> Value {
    let updates = lib.all_paper_updates();
    let mut entries: Vec<Value> = papers.iter().map(|p| manifest_entry(lib, p, updates.get(&p.id))).collect();
    entries.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let count = |f: &dyn Fn(&Value) -> bool| entries.iter().filter(|e| f(e)).count();
    let coverage = json!({
        "papers": entries.len(),
        "reading_view": count(&|e| e["text"] == "reading_view"),
        "full_text": count(&|e| e["text"] == "full_text"),
        "pdf_only": count(&|e| e["text"] == "pdf_only"),
        "abstract_only": count(&|e| e["text"] == "abstract_only"),
        "details_only": count(&|e| e["text"] == "details_only"),
        "with_doi": count(&|e| !e["doi"].as_str().unwrap_or("").is_empty()),
        "with_warnings": count(&|e| e["warnings"].as_array().is_some_and(|w| !w.is_empty())),
    });
    json!({
        "format": MANIFEST_FORMAT,
        "version": MANIFEST_VERSION,
        "made": crate::foryou::time::iso8601(made_ms),
        "corpus": corpus,
        "coverage": coverage,
        "papers": entries,
    })
}

fn title_key(e: &Value) -> String {
    let t = e["title"].as_str().unwrap_or("").to_lowercase();
    let t: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
    if t.is_empty() {
        return String::new();
    }
    format!("{t}|{}", e["year"].as_str().unwrap_or(""))
}

/// The keys a manifest entry is matched by, strongest first: the Lunta id, the DOI, the PubMed
/// ID, the arXiv id, the title with the year.
fn keys(e: &Value) -> Vec<String> {
    let mut k = vec![];
    for f in ["id", "doi", "pmid", "arxiv"] {
        if let Some(v) = e[f].as_str().filter(|v| !v.trim().is_empty()) {
            k.push(format!("{f}:{}", v.trim().to_lowercase()));
        }
    }
    let t = title_key(e);
    if !t.is_empty() {
        k.push(format!("title:{t}"));
    }
    k
}

/// What changed from an earlier manifest to this one: papers added, removed, and changed (the
/// fields that differ, both values), matched by id, else DOI, PubMed ID, arXiv id, or title and
/// year. Err when `previous` isn't a manifest.
pub fn diff(previous: &Value, current: &Value) -> std::result::Result<Value, String> {
    if previous["format"] != MANIFEST_FORMAT {
        return Err(format!("previous_manifest isn't a Lunta review manifest (its \"format\" should be \"{MANIFEST_FORMAT}\")"));
    }
    let old: Vec<&Value> = previous["papers"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let new: Vec<&Value> = current["papers"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let mut index: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, e) in old.iter().enumerate() {
        for k in keys(e) {
            index.entry(k).or_default().push(i);
        }
    }
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let (mut added, mut changed, mut unchanged) = (vec![], vec![], 0usize);
    for e in &new {
        let hit = keys(e).iter().find_map(|k| index.get(k).and_then(|v| v.iter().find(|i| !used.contains(i)).copied()));
        let Some(i) = hit else {
            added.push(json!({"id": e["id"], "doi": e["doi"], "title": e["title"], "year": e["year"]}));
            continue;
        };
        used.insert(i);
        let o = old[i];
        let mut fields = vec![];
        for f in ["id", "doi", "pmid", "pmcid", "arxiv", "title", "first_author", "year", "journal", "type", "text", "warnings"] {
            if o[f] != e[f] && !(o[f].is_null() && e[f].as_str() == Some("")) {
                fields.push(json!({"field": f, "before": o[f], "after": e[f]}));
            }
        }
        for k in ["pdf", "reading_view", "full_text"] {
            let (a, b) = (&o["fingerprints"][k], &e["fingerprints"][k]);
            // compared only where the file was read both times, or is there one time and not
            // at all the other (a file only in the cloud can't be compared)
            let real = |v: &Value| v.as_str().is_some_and(|s| s.starts_with("fnv1a64:"));
            if (real(a) && real(b) && a != b) || (a.is_null() != b.is_null() && (real(a) || real(b))) {
                fields.push(json!({"field": format!("fingerprints.{k}"), "before": a, "after": b}));
            }
        }
        if fields.is_empty() {
            unchanged += 1;
        } else {
            changed.push(json!({"id": e["id"], "title": e["title"], "matched_by": keys(e).iter().find(|k| index.get(*k).is_some_and(|v| v.contains(&i))).map(|k| k.split(':').next().unwrap_or("").to_string()), "changes": fields}));
        }
    }
    let removed: Vec<Value> = old
        .iter()
        .enumerate()
        .filter(|(i, _)| !used.contains(i))
        .map(|(_, e)| json!({"id": e["id"], "doi": e["doi"], "title": e["title"], "year": e["year"]}))
        .collect();
    Ok(json!({
        "since": previous["made"],
        "added": added,
        "removed": removed,
        "changed": changed,
        "unchanged": unchanged,
    }))
}
