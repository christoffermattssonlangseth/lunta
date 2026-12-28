//! **A document's own sources**: which library paper a citation in a document means, worked out
//! the same way for the reference list (`/api/bibliography`), journal styles (`/api/render`) and
//! Check Citations (`/api/claims`, the agent's manuscript check).
//!
//! A document keeps a snapshot of each paper it cites (the add-ins' store: its details as they were
//! when the document was last updated). A library id still being there doesn't mean the document
//! still cites the same version: "Switch to the Published Version" puts the published details
//! under the preprint's id (`checks/updates.rs` `switch_to`), and someone may edit a record's DOI.
//! So the snapshot is compared with the library even when the id resolves:
//!
//! - same identifiers (DOI, PubMed id, PMCID, arXiv id): **resolved**; corrections to the details
//!   flow through;
//! - the snapshot is the preprint the paper was switched from, or a preprint whose record is now a
//!   published paper: **version_changed**;
//! - the identifiers differ otherwise: **identity_changed** (the record was edited);
//! - the snapshot is the current version of a switched paper: resolved, `how` "switched" (an
//!   older add-in may have rewritten the snapshot after the switch: the panels may say so softly).
//!
//! An id the library doesn't have is found again only by identifiers that point to one paper and
//! don't conflict with any other identifier of the snapshot; a title alone, or identifiers that
//! point to several papers, give **ambiguous** with candidates, never an automatic remap. Until the
//! writer decides, the document keeps citing its own snapshot (**from_document**), in both
//! directions. The decisions: `keep` (the document's copy), `update` (the library's paper) and
//! `use:<paper id>` (that paper, for an ambiguous one).

use crate::checks::{is_preprint, PaperUpdates};
use crate::metadata::{self, normalize_doi};
use crate::model::*;
use crate::store::State;
use crate::Library;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// What a document's citation of a paper means in this library.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceState {
    /// The library's paper (`target`) is the one the document cites.
    Resolved,
    /// The document's own copy (not in the library, or kept by the writer).
    FromDocument,
    /// The library's paper (`target`) is another version of the one cited (a preprint since published).
    VersionChanged,
    /// The library's paper under this id has other identifiers now (its record was edited).
    IdentityChanged,
    /// Several library papers, or one by its title only, may be it (`candidates`).
    Ambiguous,
    /// Nothing to go on: not in the library, and no copy in the document.
    Missing,
}

impl SourceState {
    pub fn key(self) -> &'static str {
        match self {
            SourceState::Resolved => "resolved",
            SourceState::FromDocument => "from_document",
            SourceState::VersionChanged => "version_changed",
            SourceState::IdentityChanged => "identity_changed",
            SourceState::Ambiguous => "ambiguous",
            SourceState::Missing => "missing",
        }
    }
}

/// A cited source as the document has it: its id, its snapshot (None: the document has none) and
/// the writer's decision about it ("", "keep", "update" or "use:<paper id>").
#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct SourceQuery {
    pub doc_id: String,
    pub snapshot: Option<PaperMeta>,
    pub decision: String,
}

/// `resolve_document_source`'s answer.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct DocumentSource {
    pub doc_id: String,
    pub state: SourceState,
    /// How: "id", "doi", "pmid", "pmcid", "arxiv", "switched", "published", "edited", "title",
    /// "conflict", "kept", "decision" ("" for a paper only the document has).
    pub how: String,
    /// The library paper meant (resolved) or the one that changed (version or identity changed).
    pub target: Option<String>,
    /// Library papers it may be (ambiguous; for a changed one, its target).
    pub candidates: Vec<String>,
    /// Which version the library's text of the target is: "preprint", "published" or "unknown"
    /// (a switched paper may keep the preprint's reading view, `Checks.swift`), "" without a target.
    pub evidence_version: String,
    /// What differs between the snapshot and the target: "title", "authors", "year", "journal", "doi".
    pub changed: Vec<String>,
    /// When the target was switched to its published version (Unix ms), or 0.
    pub switched_at: i64,
}

impl DocumentSource {
    /// The library paper to format and check: only a resolved source has one.
    pub fn library_id(&self) -> Option<&str> {
        if self.state == SourceState::Resolved {
            self.target.as_deref()
        } else {
            None
        }
    }

    /// The panels should show it (a marker, a choice or a soft notice).
    pub fn flagged(&self) -> bool {
        match self.state {
            SourceState::Resolved => self.how == "switched",
            SourceState::FromDocument => self.how == "kept",
            SourceState::Missing => false,
            _ => true,
        }
    }
}

pub const KEEP: &str = "keep";
pub const UPDATE: &str = "update";
pub const USE: &str = "use:";

// ---------------------------------------------------------------- identifiers

fn pmid(m: &PaperMeta) -> String {
    m.pmid.trim().trim_start_matches("PMID:").trim().to_string()
}
fn pmcid(m: &PaperMeta) -> String {
    m.pmcid.trim().to_lowercase().trim_start_matches("pmc").to_string()
}
fn arxiv(m: &PaperMeta) -> String {
    metadata::arxiv_in(&m.arxiv).or_else(|| metadata::arxiv_in(&m.doi)).unwrap_or_default().to_lowercase()
}
fn title_key(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// The snapshot is this version: the same DOI (or both without one, then the same arXiv id, or
/// without either the same title).
fn same_version(s: &PaperMeta, v: &PaperMeta) -> bool {
    let (a, b) = (normalize_doi(&s.doi), normalize_doi(&v.doi));
    if a != b {
        return false;
    }
    if !a.is_empty() {
        return true;
    }
    let (x, y) = (arxiv(s), arxiv(v));
    if !x.is_empty() || !y.is_empty() {
        return x == y;
    }
    let t = title_key(&s.title);
    !t.is_empty() && t == title_key(&v.title)
}

enum Compared {
    Same,
    /// The current version of a switched paper.
    Switched,
    Version(&'static str),
    Identity,
}

fn compare(s: &PaperMeta, cur: &PaperMeta, u: Option<&PaperUpdates>) -> Compared {
    if let Some(pre) = u.and_then(|u| u.preprint.as_ref()) {
        if same_version(s, pre) && !same_version(s, cur) {
            return Compared::Version("switched");
        }
        if same_version(s, cur) {
            return Compared::Switched;
        }
    }
    if metadata::ids_conflict(s, cur) {
        return Compared::Identity;
    }
    // a preprint whose record is now a published paper (edited, or merged into it)
    if is_preprint(s) && !is_preprint(cur) && !cur.title.is_empty() {
        return Compared::Version("published");
    }
    Compared::Same
}

/// What differs between the document's snapshot and the library's paper.
pub fn changed_fields(s: &PaperMeta, cur: &PaperMeta) -> Vec<String> {
    let fam = |m: &PaperMeta| m.authors.iter().map(|a| crate::family_name(a.clone()).to_lowercase()).collect::<Vec<_>>();
    let low = |x: &str| x.trim().to_lowercase();
    let mut out = vec![];
    if title_key(&s.title) != title_key(&cur.title) {
        out.push("title");
    }
    if fam(s) != fam(cur) {
        out.push("authors");
    }
    if s.year() != cur.year() {
        out.push("year");
    }
    if low(&s.journal) != low(&cur.journal) {
        out.push("journal");
    }
    if normalize_doi(&s.doi) != normalize_doi(&cur.doi) {
        out.push("doi");
    }
    out.into_iter().map(str::to_string).collect()
}

fn evidence(m: &PaperMeta, u: Option<&PaperUpdates>) -> &'static str {
    if u.is_some_and(|u| u.preprint.is_some()) {
        "unknown"
    } else if is_preprint(m) {
        "preprint"
    } else {
        "published"
    }
}

fn has_details(m: &PaperMeta) -> bool {
    !m.title.trim().is_empty() || !m.authors.is_empty() || !m.doi.trim().is_empty() || !m.pmid.trim().is_empty()
}

/// The library's papers by identifier, title and the preprint they were switched from.
#[derive(Default)]
struct Index {
    ids: HashMap<(&'static str, String), Vec<String>>,
    titles: HashMap<String, Vec<String>>,
    preprints: HashMap<(&'static str, String), Vec<String>>,
}

fn keys(m: &PaperMeta) -> Vec<(&'static str, String)> {
    [("doi", normalize_doi(&m.doi)), ("pmid", pmid(m)), ("pmcid", pmcid(m)), ("arxiv", arxiv(m))].into_iter().filter(|(_, v)| !v.is_empty()).collect()
}

impl Index {
    fn of(st: &State) -> Index {
        let mut x = Index::default();
        for (id, p) in &st.papers {
            for k in keys(&p.meta) {
                x.ids.entry(k).or_default().push(id.clone());
            }
            let t = title_key(&p.meta.title);
            if t.chars().count() >= 12 {
                x.titles.entry(t).or_default().push(id.clone());
            }
        }
        for (id, u) in &st.updates {
            if let (Some(pre), true) = (&u.preprint, st.papers.contains_key(id)) {
                for k in keys(pre) {
                    x.preprints.entry(k).or_default().push(id.clone());
                }
            }
        }
        x
    }
}

fn push_unique(v: &mut Vec<String>, more: &[String]) {
    for m in more {
        if !v.contains(m) {
            v.push(m.clone());
        }
    }
}

fn source(doc_id: &str, state: SourceState, how: &str) -> DocumentSource {
    DocumentSource { doc_id: doc_id.to_string(), state, how: how.to_string(), target: None, candidates: vec![], evidence_version: String::new(), changed: vec![], switched_at: 0 }
}

/// A source whose id is the library's.
fn resolve_in_library(st: &State, q: &SourceQuery, id: &str, how_found: &str) -> DocumentSource {
    let p = &st.papers[id];
    let u = st.updates.get(id);
    let mut out = source(&q.doc_id, SourceState::Resolved, how_found);
    out.target = Some(id.to_string());
    out.evidence_version = evidence(&p.meta, u).to_string();
    out.switched_at = u.map(|u| u.switched_at).unwrap_or(0);
    let Some(s) = q.snapshot.as_ref().filter(|s| has_details(s)) else { return out };
    out.changed = changed_fields(s, &p.meta);
    match compare(s, &p.meta, u) {
        Compared::Same => {}
        Compared::Switched => out.how = "switched".into(),
        Compared::Version(how) => {
            out.state = SourceState::VersionChanged;
            out.how = how.into();
        }
        Compared::Identity => {
            out.state = SourceState::IdentityChanged;
            out.how = "edited".into();
        }
    }
    if matches!(out.state, SourceState::VersionChanged | SourceState::IdentityChanged) {
        out.candidates = vec![id.to_string()];
        match q.decision.trim() {
            UPDATE => {
                out.state = SourceState::Resolved;
                out.how = "decision".into();
            }
            KEEP => {
                out.state = SourceState::FromDocument;
                out.how = "kept".into();
            }
            _ => {}
        }
    }
    out
}

fn resolve_elsewhere(st: &State, idx: &Index, q: &SourceQuery) -> DocumentSource {
    let decision = q.decision.trim();
    if let Some(t) = decision.strip_prefix(USE).map(str::trim).filter(|t| st.papers.contains_key(*t)) {
        let mut out = resolve_in_library(st, &SourceQuery { snapshot: None, ..q.clone() }, t, "decision");
        if let Some(s) = q.snapshot.as_ref() {
            out.changed = changed_fields(s, &st.papers[t].meta);
        }
        return out;
    }
    let Some(s) = q.snapshot.as_ref().filter(|s| has_details(s)) else { return source(&q.doc_id, SourceState::Missing, "") };
    // by identifiers: one paper, none of whose identifiers conflict with the snapshot's
    let mut found: Vec<String> = vec![];
    let mut how = "";
    for k in keys(s) {
        if let Some(v) = idx.ids.get(&k) {
            if found.is_empty() {
                how = k.0;
            }
            push_unique(&mut found, v);
        }
    }
    let mut out = if found.len() == 1 && !metadata::ids_conflict(s, &st.papers[&found[0]].meta) {
        resolve_in_library(st, q, &found[0].clone(), how)
    } else if !found.is_empty() {
        let mut o = source(&q.doc_id, SourceState::Ambiguous, "conflict");
        o.candidates = found;
        o
    } else {
        // the preprint a library paper was switched from
        let mut pre: Vec<String> = vec![];
        for k in keys(s) {
            if let Some(v) = idx.preprints.get(&k) {
                push_unique(&mut pre, v);
            }
        }
        if pre.len() == 1 {
            let t = pre[0].clone();
            let u = st.updates.get(&t);
            let mut o = source(&q.doc_id, SourceState::VersionChanged, "switched");
            o.target = Some(t.clone());
            o.candidates = vec![t.clone()];
            o.evidence_version = evidence(&st.papers[&t].meta, u).to_string();
            o.switched_at = u.map(|u| u.switched_at).unwrap_or(0);
            o.changed = changed_fields(s, &st.papers[&t].meta);
            o
        } else if !pre.is_empty() {
            let mut o = source(&q.doc_id, SourceState::Ambiguous, "switched");
            o.candidates = pre;
            o
        } else {
            let t = title_key(&s.title);
            let by_title: Vec<String> =
                idx.titles.get(&t).into_iter().flatten().filter(|id| !metadata::ids_conflict(s, &st.papers[*id].meta)).cloned().collect();
            if by_title.is_empty() {
                source(&q.doc_id, SourceState::FromDocument, "")
            } else {
                let mut o = source(&q.doc_id, SourceState::Ambiguous, "title");
                o.candidates = by_title;
                o
            }
        }
    };
    out.candidates.truncate(5);
    match (out.state, decision) {
        (SourceState::VersionChanged, UPDATE) => {
            out.state = SourceState::Resolved;
            out.how = "decision".into();
        }
        (SourceState::VersionChanged | SourceState::Ambiguous | SourceState::IdentityChanged, KEEP) => {
            out.state = SourceState::FromDocument;
            out.how = "kept".into();
        }
        _ => {}
    }
    out
}

impl Library {
    /// Each source of a document resolved (see the module's notes). Local only.
    pub fn resolve_document_sources(&self, queries: &[SourceQuery]) -> Vec<DocumentSource> {
        // ids the papers don't have may still be the library's: a software version (`software::citable`)
        let known: Vec<bool> = {
            let g = self.inner.lock().unwrap();
            queries.iter().map(|q| g.state.papers.contains_key(&q.doc_id)).collect()
        };
        let software: Vec<bool> = queries.iter().zip(&known).map(|(q, k)| !k && !q.doc_id.trim().is_empty() && self.paper(q.doc_id.clone()).is_some()).collect();
        let g = self.inner.lock().unwrap();
        let st = &g.state;
        let mut idx: Option<Index> = None;
        queries
            .iter()
            .enumerate()
            .map(|(i, q)| {
                if st.papers.contains_key(&q.doc_id) {
                    resolve_in_library(st, q, &q.doc_id, "id")
                } else if software[i] {
                    let mut o = source(&q.doc_id, SourceState::Resolved, "id");
                    o.target = Some(q.doc_id.clone());
                    o.evidence_version = "published".into();
                    o
                } else {
                    resolve_elsewhere(st, idx.get_or_insert_with(|| Index::of(st)), q)
                }
            })
            .collect()
    }

    /// The sources a request names (`ids`, with `papers`: {id: details} and `decisions`: {id: decision}).
    pub(crate) fn sources_of(&self, ids: &[String], j: &Map<String, Value>) -> Vec<DocumentSource> {
        let given = j.get("papers").and_then(Value::as_object);
        let decisions = j.get("decisions").and_then(Value::as_object);
        let queries: Vec<SourceQuery> = ids
            .iter()
            .map(|id| SourceQuery {
                doc_id: id.clone(),
                snapshot: given.and_then(|g| g.get(id)).and_then(Value::as_object).and_then(meta_from_json),
                decision: decisions.and_then(|d| d.get(id)).and_then(Value::as_str).map(|s| cap(s, 200)).unwrap_or_default(),
            })
            .collect();
        self.resolve_document_sources(&queries)
    }

    /// What the add-ins get about a source the panels show (`DocumentSource::flagged`):
    /// {state, how, changed, switchedAt, evidenceVersion, current?: item, candidates: [item]}.
    pub fn source_json(&self, s: &DocumentSource) -> Value {
        let mut d = json!({"state": s.state.key(), "how": s.how, "changed": s.changed, "switchedAt": s.switched_at, "evidenceVersion": s.evidence_version});
        if let Some(p) = s.target.as_ref().and_then(|t| self.paper(t.clone())) {
            d["current"] = item(&p);
        }
        d["candidates"] = json!(s.candidates.iter().filter_map(|c| self.paper(c.clone())).map(|p| item(&p)).collect::<Vec<_>>());
        d
    }

    /// The citation API's POST /api/bibliography (/cite/bibliography on Windows and Linux):
    ///   {style, ids, papers?: {id: details}, decisions?: {id: "keep" | "update" | "use:<id>"}}
    ///   → {entries: [item + entry]}: the library's paper (`libraryId` when found under another
    ///   id), the document's copy ({fromDocument: true}: not in the library, or a version the writer
    ///   hasn't decided about), or {missing: true}; `source` on those the panels mark.
    pub fn cite_bibliography_answer(&self, body: &str) -> (u16, Value) {
        let Some(j) = object(body) else { return error(400, "Expected {style, ids}.") };
        let Some(ids) = strings(j.get("ids")).filter(|v| v.len() <= 10_000) else { return error(400, "Expected {style, ids}.") };
        let key = j.get("style").and_then(Value::as_str).unwrap_or("apa").trim().to_lowercase();
        let Some(style) = CitationStyle::from_key(&key) else { return error(400, &format!("Unknown citation style “{key}”.")) };
        let ids = unique(&ids);
        let sources = self.sources_of(&ids, &j);
        let given = j.get("papers").and_then(Value::as_object);
        let mut entries = vec![];
        for (id, s) in ids.iter().zip(&sources) {
            let snap = given.and_then(|g| g.get(id)).and_then(Value::as_object).and_then(meta_from_json);
            let mut d = match (s.library_id(), &snap) {
                (Some(t), _) => match self.paper(t.to_string()) {
                    Some(p) => {
                        let mut d = item(&p);
                        if t != id {
                            d["id"] = json!(id);
                            d["libraryId"] = json!(t);
                        }
                        d["entry"] = json!(self.citation(t.to_string(), style).unwrap_or_default());
                        d
                    }
                    None => json!({"id": id, "missing": true, "entry": ""}),
                },
                (None, Some(m)) => {
                    let mut d = item_of(id, m);
                    d["fromDocument"] = json!(true);
                    d["entry"] = json!(crate::format_citation(m.clone(), style));
                    d
                }
                (None, None) => json!({"id": id, "missing": true, "entry": ""}),
            };
            if s.flagged() {
                d["source"] = self.source_json(s);
            }
            entries.push(d);
        }
        (200, json!({"entries": entries}))
    }

    /// The citation API's POST /api/render (/cite/render): a journal style.
    ///   {style, citations, papers?, decisions?, options?} → {title, citations: [{text, superscript,
    ///   before, after}], bibliography: [{id, text}], items: [item (+ source)], missing: [id]}
    pub fn cite_render_answer(&self, cache_dir: &str, body: &str) -> (u16, Value) {
        let j = object(body);
        let style = j.as_ref().and_then(|j| j.get("style")).and_then(Value::as_str).map(str::to_string);
        let cites: Option<Vec<Vec<String>>> = j.as_ref().and_then(|j| j.get("citations")).and_then(Value::as_array).map(|a| a.iter().filter_map(|c| strings(Some(c))).collect());
        let (Some(j), Some(style), Some(cites)) = (j, style, cites) else { return error(400, "Expected {style, citations}.") };
        let ids = unique(&cites.iter().flatten().cloned().collect::<Vec<_>>());
        let sources = self.sources_of(&ids, &j);
        let given = j.get("papers").and_then(Value::as_object);
        let mut swap: HashMap<String, String> = HashMap::new(); // document id → the library's id
        let (mut extra, mut missing, mut items) = (vec![], vec![], vec![]);
        for (id, s) in ids.iter().zip(&sources) {
            let snap = given.and_then(|g| g.get(id)).and_then(Value::as_object).and_then(meta_from_json);
            let mut d = match (s.library_id().and_then(|t| self.paper(t.to_string())), snap) {
                (Some(p), _) => {
                    let mut d = item(&p);
                    if p.id != *id {
                        d["id"] = json!(id);
                        d["libraryId"] = json!(p.id);
                        swap.insert(id.clone(), p.id.clone());
                    }
                    d
                }
                (None, Some(m)) => {
                    let mut d = item_of(id, &m);
                    d["fromDocument"] = json!(true);
                    extra.push(CitedPaper { id: id.clone(), meta: m });
                    d
                }
                (None, None) => {
                    missing.push(id.clone());
                    continue;
                }
            };
            if s.flagged() {
                d["source"] = self.source_json(s);
            }
            items.push(d);
        }
        let options = j.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
        let mapped: Vec<Vec<crate::csl::CslCiteItem>> = cites
            .iter()
            .enumerate()
            .map(|(n, l)| l.iter().map(|id| cite_item(swap.get(id).cloned().unwrap_or_else(|| id.clone()), options.get(n).and_then(|o| o.get(id)).and_then(Value::as_object))).collect())
            .collect();
        let back: HashMap<&String, &String> = swap.iter().map(|(doc, lib_id)| (lib_id, doc)).collect();
        match self.cite_csl_items(cache_dir.to_string(), style, mapped, extra) {
            Ok(out) => (
                200,
                json!({
                    "title": out.style_title,
                    "citations": out.citations.iter().map(|c| json!({"text": c.text, "superscript": c.superscript, "before": c.before, "after": c.after})).collect::<Vec<_>>(),
                    "bibliography": out.bibliography.iter().map(|e| json!({"id": back.get(&e.id).map(|s| s.as_str()).unwrap_or(&e.id), "text": e.text})).collect::<Vec<_>>(),
                    "items": items,
                    "missing": missing,
                }),
            ),
            Err(e) => error(502, &format!("Couldn’t format in this journal style ({}). The first time a style is used it is downloaded: check the internet connection.", describe(&e))),
        }
    }
}

#[uniffi::export]
impl Library {
    /// Which library paper a document's citation means (see the module's notes): `snapshot`, the
    /// details the document keeps of it; `decision`, the writer's ("", "keep", "update", "use:<id>").
    pub fn resolve_document_source(&self, doc_id: String, snapshot: Option<PaperMeta>, decision: String) -> DocumentSource {
        self.resolve_document_sources(&[SourceQuery { doc_id, snapshot, decision }]).remove(0)
    }

    /// The citation API's /api/bibliography (see `cite_bibliography_answer`).
    pub fn cite_bibliography_request(&self, body: String) -> crate::claims::ClaimsAnswer {
        let (status, v) = self.cite_bibliography_answer(&body);
        crate::claims::ClaimsAnswer { status, body: v.to_string() }
    }

    /// The citation API's /api/render (see `cite_render_answer`).
    pub fn cite_render_request(&self, cache_dir: String, body: String) -> crate::claims::ClaimsAnswer {
        let (status, v) = self.cite_render_answer(&cache_dir, &body);
        crate::claims::ClaimsAnswer { status, body: v.to_string() }
    }
}

// ---------------------------------------------------------------- JSON, as the add-ins send and get it

fn describe(e: &CoreError) -> String {
    match e {
        CoreError::Io(m) | CoreError::Db(m) | CoreError::Network(m) | CoreError::NotFound(m) | CoreError::Invalid(m) => m.clone(),
    }
}

fn error(status: u16, message: &str) -> (u16, Value) {
    (status, json!({"error": message}))
}

fn object(body: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    v?.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
}

fn unique(ids: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && seen.insert(s.clone())).collect()
}

fn cap(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// The first 20 authors and the last: all any style shows (a consortium paper has thousands).
fn short_list(a: &[String]) -> Vec<String> {
    if a.len() > 21 {
        a[..20].iter().chain(a.last()).cloned().collect()
    } else {
        a.to_vec()
    }
}

/// One cited paper with the options a document keeps for it (`/api/render`'s `options`).
fn cite_item(id: String, o: Option<&Map<String, Value>>) -> crate::csl::CslCiteItem {
    let s = |k: &str, n: usize| o.and_then(|o| o.get(k)).and_then(Value::as_str).map(|v| cap(v, n)).unwrap_or_default();
    let mode = s("mode", 20);
    crate::csl::CslCiteItem {
        id,
        locator: s("locator", 200),
        label: s("label", 40),
        prefix: s("prefix", 500),
        suffix: s("suffix", 500),
        mode: if mode == "suppress" || mode == "narrative" { mode } else { String::new() },
    }
}

/// What the add-ins get for a paper (as `CitationAPI.item` on the Mac). `meta` is what a document
/// keeps of the papers it cites.
pub fn item(p: &Paper) -> Value {
    item_of(&p.id, &p.meta)
}

pub fn item_of(id: &str, m: &PaperMeta) -> Value {
    let authors = short_list(&m.authors);
    let families: Vec<String> = authors.iter().map(|a| crate::family_name(a.clone())).collect();
    // a software version shows as such in the add-ins' lists (it has no journal)
    let journal = if m.work_type == "software" {
        if m.volume.is_empty() {
            "Software".to_string()
        } else {
            format!("Software, version {}", m.volume)
        }
    } else {
        m.journal.clone()
    };
    json!({"id": id, "title": m.title, "authors": authors, "families": families, "year": m.year(),
           "journal": journal, "doi": m.doi, "meta": meta_json(m)})
}

pub fn meta_json(m: &PaperMeta) -> Value {
    let mut d = Map::new();
    d.insert("title".into(), json!(cap(&m.title, 2000)));
    d.insert("authors".into(), json!(short_list(&m.authors).iter().map(|a| cap(a, 2000)).collect::<Vec<_>>()));
    for (k, v) in [
        ("date", &m.date),
        ("journal", &m.journal),
        ("volume", &m.volume),
        ("issue", &m.issue),
        ("pages", &m.pages),
        ("publisher", &m.publisher),
        ("doi", &m.doi),
        ("pmid", &m.pmid),
        ("pmcid", &m.pmcid),
        ("arxiv", &m.arxiv),
        ("url", &m.url),
        ("work_type", &m.work_type),
        ("accessed", &m.accessed),
    ] {
        if !v.is_empty() {
            d.insert(k.into(), json!(cap(v, 2000)));
        }
    }
    Value::Object(d)
}

/// A paper's details as a document sent them (None without a title, authors, DOI or PubMed id to
/// find it by: ReadCube Papers' citations may have only a DOI).
pub fn meta_from_json(d: &Map<String, Value>) -> Option<PaperMeta> {
    let s = |k: &str| match d.get(k) {
        Some(Value::String(v)) => cap(v, 2000),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let authors: Vec<String> = d.get("authors").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).take(200).map(|x| cap(x, 500)).collect()).unwrap_or_default();
    let date = if s("date").is_empty() { s("year") } else { s("date") };
    let m = PaperMeta {
        title: s("title"),
        authors,
        date,
        journal: s("journal"),
        volume: s("volume"),
        issue: s("issue"),
        pages: s("pages"),
        publisher: s("publisher"),
        doi: s("doi"),
        pmid: s("pmid"),
        pmcid: s("pmcid"),
        arxiv: s("arxiv"),
        url: s("url"),
        work_type: s("work_type"),
        accessed: s("accessed"),
        ..Default::default()
    };
    has_details(&m).then_some(m)
}

#[cfg(test)]
mod tests;
