//! Connected papers: a paper's citations followed both ways, and papers like it (OpenAlex).
//!
//! - **Cited By:** the works citing it (`cites:`), the most cited first, with no date limit.
//! - **References:** the works it cites that OpenAlex knows (`cited_by:`), the most cited first;
//!   a paper with only a PDF (no reading view, so no References panel) has them too.
//! - **Similar:** OpenAlex's related works (`related_to:`).
//!
//! The paper is looked up by its DOI, else its PubMed ID, else its arXiv id (that lookup is free
//! of OpenAlex's allowance); each non-empty list is one list request, the three asked at once.
//! Nothing is fetched until the apps ask (the panel is opened), and the answers are kept for
//! [`CACHE_MS`] in this run of the app, so opening the panel again costs nothing.
//!
//! [`Library::collection_missing`] is the same idea for a collection: the works its papers cite,
//! or that cite them, shared by several of them and not in the collection (New for You's From
//! Your Library, foryou/fromlib.rs, on one collection), ranked by how many they share and how
//! close they are to the collection's papers.
//!
//! The network comes in as a function (URL → JSON), so the tests run on recorded answers.

use crate::foryou::fromlib::{self, PAPER_TYPES};
use crate::foryou::{rank, text};
use crate::metadata::{self, DiscoverHit, WORK_FIELDS};
use crate::model::{CoreError, Paper, PaperFilter, PaperMeta, Result, SortKey};
use crate::Library;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

/// Works citing it, at most.
pub const CITED_BY: usize = 100;
/// Its references, at most (OpenAlex's largest page).
pub const REFERENCES: usize = 200;
/// How long an answer is kept (this run of the app).
pub const CACHE_MS: i64 = 6 * 3600 * 1000;
/// Papers of a collection asked about, at most.
pub const COLLECTION_PAPERS: usize = 200;
/// Missing papers listed for a collection, at most.
pub const COLLECTION_COUNT: usize = 30;

/// URL → JSON: the network ([`metadata::get_json`]) or a test's recorded answers.
pub type Get<'a> = &'a (dyn Fn(&str) -> Result<Value> + Sync);

/// A paper's connections on OpenAlex. Papers already in the library have `in_library` set.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct PaperConnections {
    /// The paper's OpenAlex id ("W2741809807"); "" when OpenAlex doesn't have it.
    pub openalex: String,
    /// How many works cite it (OpenAlex's count; `cited_by` has the most cited of them).
    pub cited_by_count: u32,
    /// How many references OpenAlex knows for it.
    pub references_count: u32,
    pub cited_by: Vec<DiscoverHit>,
    pub references: Vec<DiscoverHit>,
    pub similar: Vec<DiscoverHit>,
    /// A list that couldn't be fetched (the others are there).
    pub problem: Option<String>,
}

fn short(v: &Value) -> String {
    v.as_str().unwrap_or("").trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

fn said(e: CoreError) -> String {
    match e {
        CoreError::Network(m) => m,
        e => e.to_string(),
    }
}

/// How OpenAlex is asked for the paper ("doi:10.1/x", "pmid:123"); None without an identifier.
pub fn lookup_key(m: &PaperMeta) -> Option<String> {
    let doi = text::doi_key(&m.doi);
    if !doi.is_empty() {
        return Some(format!("doi:{doi}"));
    }
    let pmid = m.pmid.trim();
    if !pmid.is_empty() && pmid.chars().all(|c| c.is_ascii_digit()) {
        return Some(format!("pmid:{pmid}"));
    }
    let arxiv = m.arxiv.trim().trim_start_matches("arXiv:").trim_start_matches("arxiv:");
    if !arxiv.is_empty() {
        // arXiv's DOIs drop the version ("2401.01234v2" → 10.48550/arxiv.2401.01234)
        let base = match arxiv.rfind('v') {
            Some(i) if i > 0 && arxiv[i + 1..].chars().all(|c| c.is_ascii_digit()) && !arxiv[i + 1..].is_empty() => &arxiv[..i],
            _ => arxiv,
        };
        return Some(format!("doi:10.48550/arxiv.{}", base.to_lowercase()));
    }
    None
}

pub fn work_url(key: &str) -> String {
    format!("https://api.openalex.org/works/{}?select=id,cited_by_count,referenced_works_count,related_works", metadata::enc(key))
}

pub fn cited_by_url(id: &str) -> String {
    format!("https://api.openalex.org/works?filter=cites:{id}&sort=cited_by_count:desc&per_page={CITED_BY}&select={WORK_FIELDS}")
}

pub fn references_url(id: &str) -> String {
    format!("https://api.openalex.org/works?filter=cited_by:{id}&sort=cited_by_count:desc&per_page={REFERENCES}&select={WORK_FIELDS}")
}

pub fn similar_url(id: &str) -> String {
    format!("https://api.openalex.org/works?filter=related_to:{id}&sort=cited_by_count:desc&per_page=50&select={WORK_FIELDS}")
}

/// The connections of the paper OpenAlex knows as `key` ([`lookup_key`]), in_library not set.
pub fn fetch(get: Get, key: &str) -> Result<PaperConnections> {
    let w = match get(&work_url(key)) {
        Ok(w) => w,
        // not on OpenAlex (yet)
        Err(CoreError::Network(m)) if m.contains("HTTP 404") => return Ok(PaperConnections::default()),
        Err(e) => return Err(e),
    };
    let id = short(&w["id"]);
    if id.is_empty() {
        return Ok(PaperConnections::default());
    }
    let mut out = PaperConnections {
        openalex: id.clone(),
        cited_by_count: w["cited_by_count"].as_u64().unwrap_or(0) as u32,
        references_count: w["referenced_works_count"].as_u64().unwrap_or(0) as u32,
        ..Default::default()
    };
    let related = w["related_works"].as_array().map_or(0, |a| a.len());
    let want = [(out.cited_by_count > 0).then(|| cited_by_url(&id)), (out.references_count > 0).then(|| references_url(&id)), (related > 0).then(|| similar_url(&id))];
    let got: Vec<Option<Result<Value>>> = std::thread::scope(|s| {
        let jobs: Vec<_> = want.iter().map(|u| u.as_ref().map(|u| s.spawn(move || get(u)))).collect();
        jobs.into_iter().map(|j| j.map(|j| j.join().unwrap_or_else(|_| Err(CoreError::Network("the request failed".into()))))).collect()
    });
    let mut lists: Vec<Vec<DiscoverHit>> = vec![];
    let mut failed: Vec<String> = vec![];
    let mut errors: Vec<String> = vec![];
    for (i, g) in got.into_iter().enumerate() {
        match g {
            None => lists.push(vec![]),
            Some(Ok(j)) => lists.push(metadata::parse_works(&j)),
            Some(Err(e)) => {
                lists.push(vec![]);
                failed.push(["Cited By", "References", "Similar"][i].to_string());
                let m = said(e);
                if !errors.contains(&m) {
                    errors.push(m);
                }
            }
        }
    }
    out.similar = lists.pop().unwrap_or_default();
    out.references = lists.pop().unwrap_or_default();
    out.cited_by = lists.pop().unwrap_or_default();
    if !failed.is_empty() {
        out.problem = Some(format!("Couldn't get {} from OpenAlex: {}", failed.join(" and "), errors.join("; ")));
    }
    Ok(out)
}

fn cache() -> &'static Mutex<HashMap<String, (i64, PaperConnections)>> {
    static C: OnceLock<Mutex<HashMap<String, (i64, PaperConnections)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// [`fetch`], kept for [`CACHE_MS`] (unless `refresh`); an answer with a problem isn't kept.
pub fn fetch_cached(get: Get, key: &str, refresh: bool, now: i64) -> Result<PaperConnections> {
    if !refresh {
        if let Some((at, c)) = cache().lock().unwrap().get(key) {
            if now >= *at && now - at < CACHE_MS {
                return Ok(c.clone());
            }
        }
    }
    let c = fetch(get, key)?;
    let mut m = cache().lock().unwrap();
    if c.problem.is_none() {
        m.insert(key.to_string(), (now, c.clone()));
    } else {
        m.remove(key);
    }
    Ok(c)
}

// ---- a collection's missing papers ----

/// A paper a collection is missing.
#[derive(uniffi::Record, Clone, Debug)]
pub struct MissingPaper {
    pub hit: DiscoverHit,
    /// How many of the collection's papers cite it.
    pub cited_by_these: u32,
    /// How many of the collection's papers it cites.
    pub cites_these: u32,
    /// Titles of some of the collection's papers it shares (up to 3).
    pub shared_with: Vec<String>,
}

/// What [`Library::collection_missing`] found.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct CollectionMissing {
    /// The collection's papers OpenAlex found (by DOI).
    pub papers: u32,
    pub missing: Vec<MissingPaper>,
    /// Something couldn't be fetched (what was found is there).
    pub problem: Option<String>,
}

#[derive(Default)]
struct Shared {
    cited_by: Vec<String>,
    cites: Vec<String>,
    work: Option<Value>,
}

impl Shared {
    fn count(&self) -> usize {
        let mut all: HashSet<&str> = self.cited_by.iter().map(String::as_str).collect();
        all.extend(self.cites.iter().map(String::as_str));
        all.len()
    }
}

/// The works shared by several of `papers` (their references, and the most cited works citing
/// them) that aren't among them, best first. `in_library` is set by the caller.
pub fn missing_for(get: Get, papers: &[Paper]) -> Result<CollectionMissing> {
    let mut by_doi: HashMap<String, (String, String)> = HashMap::new();
    let mut dois: Vec<String> = vec![];
    for p in papers {
        let d = text::doi_key(&p.meta.doi);
        if d.is_empty() || d.contains(',') || d.contains('|') || by_doi.contains_key(&d) {
            continue;
        }
        by_doi.insert(d.clone(), (p.id.clone(), p.meta.title.clone()));
        dois.push(d);
        if dois.len() >= COLLECTION_PAPERS {
            break;
        }
    }
    let mut out = CollectionMissing::default();
    if dois.is_empty() {
        return Ok(out);
    }

    // 1. their OpenAlex ids and references
    let mut mine: HashMap<String, String> = HashMap::new(); // OpenAlex id -> library id
    let mut shared: HashMap<String, Shared> = HashMap::new();
    for (i, chunk) in dois.chunks(fromlib::CHUNK).enumerate() {
        let j = match get(&fromlib::references_url(chunk)) {
            Ok(j) => j,
            Err(e) if i == 0 => return Err(e),
            Err(e) => {
                out.problem = Some(format!("OpenAlex: {}", said(e)));
                break;
            }
        };
        for w in j["results"].as_array().into_iter().flatten() {
            let d = text::doi_key(w["doi"].as_str().unwrap_or(""));
            let id = short(&w["id"]);
            let Some((lib_id, _)) = by_doi.get(&d) else { continue };
            if id.is_empty() {
                continue;
            }
            mine.insert(id, lib_id.clone());
            for r in w["referenced_works"].as_array().into_iter().flatten() {
                let r = short(r);
                if !r.is_empty() {
                    let e = shared.entry(r).or_default();
                    if !e.cited_by.contains(lib_id) {
                        e.cited_by.push(lib_id.clone());
                    }
                }
            }
        }
    }
    out.papers = mine.len() as u32;

    // 2. the most cited works citing them
    let mut ids: Vec<String> = mine.keys().cloned().collect();
    ids.sort();
    if out.problem.is_none() {
        for chunk in ids.chunks(fromlib::CHUNK) {
            let j = match get(&fromlib::citing_url(chunk)) {
                Ok(j) => j,
                Err(e) => {
                    out.problem = Some(format!("OpenAlex: {}", said(e)));
                    break;
                }
            };
            for w in j["results"].as_array().into_iter().flatten() {
                let id = short(&w["id"]);
                if id.is_empty() || mine.contains_key(&id) {
                    continue;
                }
                let cites: Vec<String> = w["referenced_works"].as_array().into_iter().flatten().filter_map(|r| mine.get(&short(r)).cloned()).collect();
                let e = shared.entry(id).or_default();
                for c in cites {
                    if !e.cites.contains(&c) {
                        e.cites.push(c);
                    }
                }
                e.work = Some(w.clone());
            }
        }
    }

    // 3. the most shared (with a small collection one paper is enough)
    for id in mine.keys() {
        shared.remove(id);
    }
    let least = if mine.len() < 8 { 1 } else { 2 };
    let mut ranked: Vec<(String, Shared)> = shared.into_iter().filter(|(_, x)| x.count() >= least).collect();
    ranked.sort_by(|a, b| b.1.count().cmp(&a.1.count()).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(fromlib::MAX_CANDIDATES);

    // 4. the details of those that came without them
    let without: Vec<String> = ranked.iter().filter(|(_, x)| x.work.is_none()).map(|(id, _)| id.clone()).collect();
    let mut details: HashMap<String, Value> = HashMap::new();
    for chunk in without.chunks(fromlib::CHUNK) {
        match get(&fromlib::details_url(chunk)) {
            Ok(j) => {
                for w in j["results"].as_array().into_iter().flatten() {
                    details.insert(short(&w["id"]), w.clone());
                }
            }
            Err(e) => {
                out.problem = Some(format!("OpenAlex: {}", said(e)));
                break;
            }
        }
    }

    // 5. papers (not editorials or errata), not in the collection
    let in_collection: HashSet<String> = papers.iter().map(|p| text::doi_key(&p.meta.doi)).filter(|d| !d.is_empty()).collect();
    let titles: HashMap<&str, &str> = papers.iter().map(|p| (p.id.as_str(), p.meta.title.as_str())).collect();
    let mut cands: Vec<(DiscoverHit, &Shared)> = vec![];
    for (id, x) in &ranked {
        let Some(w) = x.work.as_ref().or_else(|| details.get(id)) else { continue };
        if !PAPER_TYPES.contains(&w["type"].as_str().unwrap_or("")) {
            continue;
        }
        let Some(hit) = metadata::parse_works(&json!({ "results": [w] })).into_iter().next() else { continue };
        if hit.meta.title.chars().count() <= 10 || in_collection.contains(&text::doi_key(&hit.meta.doi)) {
            continue;
        }
        cands.push((hit, x));
    }

    // 6. ranked: shared with the collection most, then close to its papers (a collection is one
    //    topic already, so sharing counts for more than in From Your Library)
    let these: Vec<String> = papers.iter().map(|p| text::snip(&p.meta.title, &p.meta.abstract_text)).collect();
    let texts: Vec<String> = cands.iter().map(|c| text::snip(&c.0.meta.title, &c.0.meta.abstract_text)).collect();
    let close = rank::score(&texts, "", &these, &[], &[], &[]);
    let top_count = cands.iter().map(|c| c.1.count()).max().unwrap_or(1).max(1) as f64;
    let top_close = close.iter().cloned().fold(0.0_f64, f64::max).max(1e-9);
    let mut scored: Vec<(usize, f64)> =
        cands.iter().enumerate().map(|(i, c)| (i, 0.8 * (c.1.count() as f64).ln_1p() / top_count.ln_1p() + 0.2 * close[i] / top_close)).collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
    out.missing = scored
        .into_iter()
        .take(COLLECTION_COUNT)
        .map(|(i, _)| {
            let (hit, x) = &cands[i];
            let mut shared_with: Vec<String> = vec![];
            for lid in x.cited_by.iter().chain(&x.cites) {
                if let Some(t) = titles.get(lid.as_str()) {
                    let t = t.trim().to_string();
                    if !t.is_empty() && !shared_with.contains(&t) && shared_with.len() < 3 {
                        shared_with.push(t);
                    }
                }
            }
            MissingPaper { hit: hit.clone(), cited_by_these: x.cited_by.len() as u32, cites_these: x.cites.len() as u32, shared_with }
        })
        .collect();
    Ok(out)
}

// ---- the library's side ----

impl Library {
    fn mark(&self, hits: &mut [DiscoverHit]) {
        for h in hits.iter_mut() {
            h.in_library = self.find_by_doi(h.meta.doi.clone()).or_else(|| self.find_by_title(&h.meta)).map(|p| p.id);
        }
    }

    /// `paper_connections` with `get` doing the fetching (a test's network).
    pub(crate) fn paper_connections_with(&self, get: Get, id: &str, refresh: bool, now: i64) -> Result<PaperConnections> {
        let p = self.paper(id.to_string()).ok_or_else(|| CoreError::NotFound(id.to_string()))?;
        if p.no_lookups {
            return Err(crate::no_lookups_error());
        }
        let key = lookup_key(&p.meta).ok_or_else(|| CoreError::Invalid("This paper has no DOI, PubMed ID or arXiv id to look it up by on OpenAlex.".into()))?;
        let mut c = fetch_cached(get, &key, refresh, now)?;
        for list in [&mut c.cited_by, &mut c.references, &mut c.similar] {
            self.mark(list);
            list.retain(|h| h.in_library.as_deref() != Some(id));
        }
        Ok(c)
    }

    /// `work_connections` with `get` doing the fetching (a test's network).
    pub(crate) fn work_connections_with(&self, get: Get, work: &PaperMeta, refresh: bool, now: i64) -> Result<PaperConnections> {
        // a work that is a paper in the library is looked up as that paper (so its no-lookups setting holds)
        let mut one = [DiscoverHit { meta: work.clone(), cited_by: 0, open_access: false, in_library: None }];
        self.mark(&mut one);
        if let Some(id) = one[0].in_library.take() {
            return self.paper_connections_with(get, &id, refresh, now);
        }
        let key = lookup_key(work).ok_or_else(|| CoreError::Invalid("This paper has no DOI, PubMed ID or arXiv id to look it up by on OpenAlex.".into()))?;
        let mut c = fetch_cached(get, &key, refresh, now)?;
        for list in [&mut c.cited_by, &mut c.references, &mut c.similar] {
            self.mark(list);
        }
        Ok(c)
    }

    /// `collection_missing` with `get` doing the fetching (a test's network).
    pub(crate) fn collection_missing_with(&self, get: Get, collection: &str) -> Result<CollectionMissing> {
        let mut papers = self.full_papers(PaperFilter { collection: Some(collection.to_string()), ..Default::default() }, SortKey::Added);
        // nothing is asked about a paper added without online lookups
        papers.retain(|p| !p.no_lookups);
        let mut m = missing_for(get, &papers)?;
        for x in m.missing.iter_mut() {
            self.mark(std::slice::from_mut(&mut x.hit));
        }
        Ok(m)
    }
}

#[uniffi::export]
impl Library {
    /// The paper's connections on OpenAlex (blocking: up to four requests, fewer when kept from
    /// earlier): the works citing it, its references and similar papers, those in the library
    /// marked. Looked up by DOI, else PubMed ID, else arXiv id (an error without any). `refresh`
    /// asks again rather than using what was fetched in the last hours.
    pub fn paper_connections(&self, id: String, refresh: bool) -> Result<PaperConnections> {
        self.paper_connections_with(&metadata::get_json, &id, refresh, now_ms())
    }

    /// The connections of a work found on OpenAlex (a hit in another paper's connections, for the
    /// citation map), as `paper_connections`: by its DOI, else PubMed ID, else arXiv id. A work that
    /// is a paper in the library is looked up as that paper, so a paper kept from online lookups is
    /// refused here too, and is left out of its own lists.
    pub fn work_connections(&self, work: PaperMeta, refresh: bool) -> Result<PaperConnections> {
        self.work_connections_with(&metadata::get_json, &work, refresh, now_ms())
    }

    /// Papers a collection is missing (blocking: OpenAlex, a few requests per 50 of its papers
    /// with a DOI): works several of its papers cite or that cite several of them, not in the
    /// collection, ranked by how many they share and how close they are to its papers. Those in
    /// the library (outside the collection) are marked.
    pub fn collection_missing(&self, collection: String) -> Result<CollectionMissing> {
        self.collection_missing_with(&metadata::get_json, &collection)
    }
}

#[cfg(test)]
#[path = "connected_tests.rs"]
mod tests;
