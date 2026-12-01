//! The wide net in a few OpenAlex requests. Asked one by one, a day's searches, follows and
//! citation watches were 30 to 40 requests (and a citation watch two: its DOI, then the list),
//! and on a network that shares OpenAlex's free daily allowance (a university, a phone carrier)
//! the allowance was often used up by morning. Here they are asked together:
//!
//! - searches: up to [`SEARCHES_PER_REQUEST`] in one request ("(a) OR (b) OR (c)"), each paper
//!   given to the search whose words it has most of;
//! - authors, journals and papers cited: one list each (OpenAlex ORs up to 100 values of a
//!   filter, "cites:W1|W2|…"), each paper given to the authors, journal or cited papers it has;
//! - what a name, ISSN or DOI is on OpenAlex is kept (it doesn't change), so it is asked once.
//!
//! They are asked one after the other, and when OpenAlex refuses (its allowance used up, or too
//! many requests) the rest are not asked: they would only be refused too.
//!
//! The Apple apps use this too (`Library::foryou_gather`), so every app asks the same way.

use crate::metadata::{self, enc, author_ref, parse_works, AuthorRef, DiscoverHit, WatchKind, WORK_FIELDS};
use crate::model::{CoreError, Result};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, RwLock};

/// Searches in one request.
pub const SEARCHES_PER_REQUEST: usize = 4;
/// Values in one OpenAlex filter (its limit is 100).
const FILTER_VALUES: usize = 80;
/// OpenAlex's largest page.
const MAX_PAGE: u32 = 200;

/// One thing to look for (a search, someone you follow, a paper cited, a journal).
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct GatherJob {
    pub kind: WatchKind,
    pub value: String,
    pub limit: u32,
    /// citing: leave out papers by this author (OpenAlex author id or ORCID iD), "" for none
    pub not_by: String,
}

/// What one job found, or why it couldn't.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct JobResult {
    pub hits: Vec<DiscoverHit>,
    /// why it failed ("" when it didn't)
    pub error: String,
}

/// What the jobs found, in their order.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct Gathered {
    pub jobs: Vec<JobResult>,
    /// requests asked of OpenAlex (some may be answered from earlier today's answers)
    pub requests: u32,
}

impl Gathered {
    /// The jobs' errors.
    pub fn errors(&self) -> Vec<&str> {
        self.jobs.iter().map(|j| j.error.as_str()).filter(|e| !e.is_empty()).collect()
    }
}

/// Whether OpenAlex won't answer more today (or for a while): the rest isn't asked.
pub fn stops(error: &str) -> bool {
    error.contains(metadata::OPENALEX_ALLOWANCE) || error.contains("too many requests") || error.contains("asks to wait")
}

/// OpenAlex ids of names, ISSNs, ORCID iDs and DOIs ("doi:10.1/x" → "W123"); "" for none found
/// (kept a week: "?2026-11-23").
pub type Ids = HashMap<String, String>;

struct Asker<'a> {
    get: &'a dyn Fn(&str) -> Result<Value>,
    requests: Cell<u32>,
    stopped: RefCell<Option<String>>,
}

impl Asker<'_> {
    fn ask(&self, url: &str) -> Result<Value> {
        if let Some(why) = self.stopped.borrow().clone() {
            return Err(CoreError::Network(why));
        }
        self.requests.set(self.requests.get() + 1);
        let r = (self.get)(url);
        if let Err(e) = &r {
            let m = said(e);
            if stops(&m) {
                *self.stopped.borrow_mut() = Some(m);
            }
        }
        r
    }
}

fn said(e: &CoreError) -> String {
    match e {
        CoreError::Network(m) => m.clone(),
        e => e.to_string(),
    }
}

fn st(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}

fn short(v: &Value) -> String {
    st(v).trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

fn bare_doi(d: &str) -> String {
    d.trim().trim_start_matches("https://doi.org/").trim_start_matches("http://doi.org/").trim_start_matches("doi:").to_lowercase()
}

/// What a name, ISSN, ORCID iD or DOI is on OpenAlex, from `ids` or else asked.
fn known(ids: &Ids, key: &str, today: &str) -> Option<String> {
    match ids.get(key) {
        Some(v) if v.starts_with('?') => (v[1..] > *today).then(String::new),
        Some(v) => Some(v.clone()),
        None => None,
    }
}

fn none_until(today: &str) -> String {
    // a week on (ISO dates compare as text)
    let d = chrono_like_add_days(today, 7);
    format!("?{d}")
}

/// "2026-11-23" + n days (dates as days since 1970).
fn chrono_like_add_days(day: &str, n: i64) -> String {
    let ms = super::time::published(day, 0).unwrap_or(0);
    super::time::utc_date(ms + n * super::time::DAY_MS)
}

/// The words of a search to match papers by (lower case, stems of five letters).
fn stems(q: &str) -> Vec<String> {
    q.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !["and", "the", "for", "with", "from", "into", "not"].contains(w))
        .map(|w| w.chars().take(5).collect())
        .collect()
}

/// A search as one term of an OR: no quotes, brackets or operators of its own.
fn plain_search(q: &str) -> String {
    let cleaned: String = q.chars().map(|c| if "()\"'“”:|".contains(c) { ' ' } else { c }).collect();
    cleaned.split_whitespace().map(|w| if ["AND", "OR", "NOT"].contains(&w) { w.to_lowercase() } else { w.to_string() }).collect::<Vec<_>>().join(" ")
}

fn search_url(terms: &[String], since: &str, per: u32) -> String {
    let q = if terms.len() == 1 { terms[0].clone() } else { terms.iter().map(|t| format!("({t})")).collect::<Vec<_>>().join(" OR ") };
    format!(
        "https://api.openalex.org/works?search={}&filter=from_publication_date:{}&per_page={}&select={}",
        enc(&q).replace('/', "%2F"),
        since.trim(),
        per.clamp(1, MAX_PAGE),
        WORK_FIELDS
    )
}

/// The jobs' papers, asking OpenAlex as little as it can. `get` fetches an OpenAlex address
/// (the network, or recorded answers); `ids` is what is known of names and DOIs, added to.
pub fn gather(jobs: &[GatherJob], since: &str, today: &str, get: &dyn Fn(&str) -> Result<Value>, ids: &mut Ids) -> Gathered {
    let a = Asker { get, requests: Cell::new(0), stopped: RefCell::new(None) };
    let mut out: Vec<JobResult> = vec![JobResult::default(); jobs.len()];
    let fail = |out: &mut Vec<JobResult>, i: usize, e: &str| {
        if out[i].error.is_empty() {
            out[i].error = e.to_string();
        }
    };
    let give = |out: &mut Vec<JobResult>, i: usize, h: &DiscoverHit, limit: u32| {
        if out[i].hits.len() < limit as usize && !out[i].hits.iter().any(|x| x.meta.doi == h.meta.doi && x.meta.title == h.meta.title) {
            out[i].hits.push(h.clone());
        }
    };
    let one = |w: &Value| parse_works(&json!({ "results": [w] })).into_iter().next();

    // ---- searches: a few in one request ----
    let topics: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].kind == WatchKind::Topic && !jobs[i].value.trim().is_empty()).collect();
    for chunk in topics.chunks(SEARCHES_PER_REQUEST) {
        let terms: Vec<String> = chunk.iter().map(|&i| plain_search(&jobs[i].value)).collect();
        let per: u32 = chunk.iter().map(|&i| jobs[i].limit).sum();
        let together = if chunk.len() == 1 {
            // a single search as it always was
            a.ask(&search_url(&[jobs[chunk[0]].value.trim().to_string()], since, per))
        } else {
            a.ask(&search_url(&terms, since, per))
        };
        let together = match together {
            // OpenAlex couldn't read the combined search: one by one
            Err(CoreError::Network(m)) if m.contains("HTTP 400") && chunk.len() > 1 => {
                for &i in chunk {
                    match a.ask(&search_url(&[plain_search(&jobs[i].value)], since, jobs[i].limit)) {
                        Ok(j) => {
                            for w in j["results"].as_array().into_iter().flatten() {
                                if let Some(h) = one(w) {
                                    give(&mut out, i, &h, jobs[i].limit);
                                }
                            }
                        }
                        Err(e) => fail(&mut out, i, &said(&e)),
                    }
                }
                continue;
            }
            r => r,
        };
        match together {
            Ok(j) => {
                let words: Vec<Vec<String>> = chunk.iter().map(|&i| stems(&jobs[i].value)).collect();
                for w in j["results"].as_array().into_iter().flatten() {
                    let Some(h) = one(w) else { continue };
                    // the search whose words it has most of (the first on a tie)
                    let (t, ab) = (h.meta.title.to_lowercase(), h.meta.abstract_text.to_lowercase());
                    let score = |ws: &Vec<String>| -> f64 {
                        if ws.is_empty() {
                            return 0.0;
                        }
                        ws.iter().map(|s| if t.contains(s.as_str()) { 2.0 } else if ab.contains(s.as_str()) { 1.0 } else { 0.0 }).sum::<f64>() / ws.len() as f64
                    };
                    // a search already full passes the paper to the next best
                    let mut order: Vec<usize> = (0..chunk.len()).collect();
                    order.sort_by(|x, y| score(&words[*y]).partial_cmp(&score(&words[*x])).unwrap_or(std::cmp::Ordering::Equal).then(x.cmp(y)));
                    if let Some(k) = order.into_iter().find(|&k| out[chunk[k]].hits.len() < jobs[chunk[k]].limit as usize) {
                        give(&mut out, chunk[k], &h, jobs[chunk[k]].limit);
                    }
                }
            }
            Err(e) => {
                for &i in chunk {
                    fail(&mut out, i, &said(&e));
                }
            }
        }
    }

    // ---- what names, ISSNs and DOIs are on OpenAlex ----
    // papers cited: their DOIs, many in one list
    let citing: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].kind == WatchKind::Citing).collect();
    let unknown: Vec<String> = {
        let mut v: Vec<String> = citing.iter().map(|&i| bare_doi(&jobs[i].value)).filter(|d| !d.is_empty() && known(ids, &format!("doi:{d}"), today).is_none()).collect();
        v.sort();
        v.dedup();
        v
    };
    // (a DOI with a comma or bar can't be in a list of DOIs: looked up on its own)
    let (listable, odd): (Vec<String>, Vec<String>) = unknown.into_iter().partition(|d| !d.contains(',') && !d.contains('|'));
    for chunk in listable.chunks(50) {
        let url = format!(
            "https://api.openalex.org/works?filter=doi:{}&per_page={}&select=id,doi",
            chunk.iter().map(|d| enc(d)).collect::<Vec<_>>().join("|"),
            chunk.len().max(1)
        );
        match a.ask(&url) {
            Ok(j) => {
                for w in j["results"].as_array().into_iter().flatten() {
                    let d = bare_doi(&st(&w["doi"]));
                    let id = short(&w["id"]);
                    if !d.is_empty() && !id.is_empty() {
                        ids.insert(format!("doi:{d}"), id);
                    }
                }
                for d in chunk {
                    ids.entry(format!("doi:{d}")).or_insert_with(|| none_until(today));
                }
            }
            Err(e) => {
                for &i in &citing {
                    if chunk.contains(&bare_doi(&jobs[i].value)) {
                        fail(&mut out, i, &said(&e));
                    }
                }
            }
        }
    }
    for d in odd {
        match a.ask(&format!("https://api.openalex.org/works/doi:{d}?select=id")) {
            Ok(w) => {
                let id = short(&w["id"]);
                ids.insert(format!("doi:{d}"), if id.is_empty() { none_until(today) } else { id });
            }
            Err(e) if said(&e).contains("404") => {
                ids.insert(format!("doi:{d}"), none_until(today));
            }
            Err(e) => {
                for &i in &citing {
                    if bare_doi(&jobs[i].value) == d {
                        fail(&mut out, i, &said(&e));
                    }
                }
            }
        }
    }

    // authors: an OpenAlex id as it is; an ORCID iD or a name looked up once
    let authors: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].kind == WatchKind::Author && !jobs[i].value.trim().is_empty()).collect();
    let mut author_id: HashMap<usize, String> = HashMap::new();
    for &i in &authors {
        let v = jobs[i].value.trim();
        let (key, url) = match author_ref(v) {
            AuthorRef::OpenAlex(id) => {
                author_id.insert(i, id);
                continue;
            }
            AuthorRef::Orcid(o) => (format!("orcid:{o}"), format!("https://api.openalex.org/authors/orcid:{o}?select=id")),
            AuthorRef::Name(n) => (format!("author:{}", n.to_lowercase()), format!("https://api.openalex.org/authors?search={}&per_page=1&select=id", enc(&n))),
        };
        if let Some(id) = known(ids, &key, today) {
            author_id.insert(i, id);
            continue;
        }
        match a.ask(&url) {
            Ok(j) => {
                let id = if j["results"].is_array() { short(&j["results"][0]["id"]) } else { short(&j["id"]) };
                ids.insert(key, if id.is_empty() { none_until(today) } else { id.clone() });
                author_id.insert(i, id);
            }
            Err(e) => fail(&mut out, i, &said(&e)),
        }
    }

    // journals: by ISSN or name, looked up once
    let journals: Vec<usize> = (0..jobs.len()).filter(|&i| jobs[i].kind == WatchKind::Journal && !jobs[i].value.trim().is_empty()).collect();
    let mut journal_id: HashMap<usize, String> = HashMap::new();
    for &i in &journals {
        let v = jobs[i].value.trim();
        let issn = v.len() == 9 && v.as_bytes()[4] == b'-';
        let key = format!("journal:{}", v.to_lowercase());
        if let Some(id) = known(ids, &key, today) {
            journal_id.insert(i, id);
            continue;
        }
        let url = if issn {
            format!("https://api.openalex.org/sources/issn:{}?select=id", enc(v))
        } else {
            format!("https://api.openalex.org/sources?search={}&filter=type:journal&per_page=10&select=id,display_name,works_count", enc(v))
        };
        match a.ask(&url) {
            Ok(j) => {
                let id = if issn {
                    short(&j["id"])
                } else {
                    let list = j["results"].as_array().cloned().unwrap_or_default();
                    let exact = list.iter().find(|x| st(&x["display_name"]).eq_ignore_ascii_case(v));
                    exact.or(list.first()).map(|x| short(&x["id"])).unwrap_or_default()
                };
                ids.insert(key, if id.is_empty() { none_until(today) } else { id.clone() });
                journal_id.insert(i, id);
            }
            Err(e) => fail(&mut out, i, &said(&e)),
        }
    }

    // ---- the lists: one request for each kind (and each author left out) ----
    let date = format!("from_publication_date:{}", since.trim());
    // papers citing, grouped by whose papers are left out
    let mut groups: Vec<(String, Vec<(usize, String)>)> = vec![];
    for &i in &citing {
        if !out[i].error.is_empty() {
            continue;
        }
        let Some(id) = known(ids, &format!("doi:{}", bare_doi(&jobs[i].value)), today).filter(|id| !id.is_empty()) else { continue };
        let not_by = jobs[i].not_by.trim().to_string();
        match groups.iter_mut().find(|g| g.0 == not_by) {
            Some(g) => g.1.push((i, id)),
            None => groups.push((not_by, vec![(i, id)])),
        }
    }
    for (not_by, members) in groups {
        let not = match author_ref(&not_by) {
            AuthorRef::OpenAlex(x) => format!(",authorships.author.id:!{x}"),
            AuthorRef::Orcid(o) => format!(",authorships.author.orcid:!{o}"),
            AuthorRef::Name(_) => String::new(),
        };
        for chunk in members.chunks(FILTER_VALUES) {
            let mut wids: Vec<&str> = chunk.iter().map(|(_, w)| w.as_str()).collect();
            wids.sort();
            wids.dedup();
            let per: u32 = chunk.iter().map(|(i, _)| jobs[*i].limit).sum();
            let url = format!(
                "https://api.openalex.org/works?filter=cites:{}{not},{date}&sort=publication_date:desc&per_page={}&select={WORK_FIELDS},referenced_works",
                wids.join("|"),
                per.clamp(1, MAX_PAGE)
            );
            match a.ask(&url) {
                Ok(j) => {
                    for w in j["results"].as_array().into_iter().flatten() {
                        let Some(h) = one(w) else { continue };
                        let refs: Vec<String> = w["referenced_works"].as_array().into_iter().flatten().map(short).collect();
                        for (i, wid) in chunk {
                            if refs.iter().any(|r| r == wid) {
                                give(&mut out, *i, &h, jobs[*i].limit);
                            }
                        }
                    }
                }
                Err(e) => {
                    for (i, _) in chunk {
                        fail(&mut out, *i, &said(&e));
                    }
                }
            }
        }
    }

    // authors
    let with_id: Vec<(usize, String)> = authors.iter().filter_map(|i| author_id.get(i).filter(|x| !x.is_empty()).map(|x| (*i, x.clone()))).collect();
    for chunk in with_id.chunks(FILTER_VALUES) {
        let mut aids: Vec<&str> = chunk.iter().map(|(_, x)| x.as_str()).collect();
        aids.sort();
        aids.dedup();
        let per: u32 = chunk.iter().map(|(i, _)| jobs[*i].limit).sum();
        let url = format!(
            "https://api.openalex.org/works?filter=authorships.author.id:{},{date}&sort=publication_date:desc&per_page={}&select={WORK_FIELDS}",
            aids.join("|"),
            per.clamp(1, MAX_PAGE)
        );
        match a.ask(&url) {
            Ok(j) => {
                for w in j["results"].as_array().into_iter().flatten() {
                    let Some(h) = one(w) else { continue };
                    let by: Vec<String> = w["authorships"].as_array().into_iter().flatten().map(|x| short(&x["author"]["id"])).collect();
                    for (i, aid) in chunk {
                        if by.iter().any(|b| b.eq_ignore_ascii_case(aid)) {
                            give(&mut out, *i, &h, jobs[*i].limit);
                        }
                    }
                }
            }
            Err(e) => {
                for (i, _) in chunk {
                    fail(&mut out, *i, &said(&e));
                }
            }
        }
    }

    // journals
    let with_id: Vec<(usize, String)> = journals.iter().filter_map(|i| journal_id.get(i).filter(|x| !x.is_empty()).map(|x| (*i, x.clone()))).collect();
    for chunk in with_id.chunks(FILTER_VALUES) {
        let mut sids: Vec<&str> = chunk.iter().map(|(_, x)| x.as_str()).collect();
        sids.sort();
        sids.dedup();
        let per: u32 = chunk.iter().map(|(i, _)| jobs[*i].limit).sum();
        let url = format!(
            "https://api.openalex.org/works?filter=primary_location.source.id:{},type:article|review,{date}&sort=publication_date:desc&per_page={}&select={WORK_FIELDS}",
            sids.join("|"),
            per.clamp(1, MAX_PAGE)
        );
        match a.ask(&url) {
            Ok(j) => {
                for w in j["results"].as_array().into_iter().flatten() {
                    let Some(h) = one(w) else { continue };
                    let src = short(&w["primary_location"]["source"]["id"]);
                    for (i, sid) in chunk {
                        if src.eq_ignore_ascii_case(sid) {
                            give(&mut out, *i, &h, jobs[*i].limit);
                        }
                    }
                }
            }
            Err(e) => {
                for (i, _) in chunk {
                    fail(&mut out, *i, &said(&e));
                }
            }
        }
    }

    Gathered { jobs: out, requests: a.requests.get() }
}

// ---- on this device: the ids, and today's answers ----

static IDS_FILE: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Where the ids are kept (the library's cache folder; set when a library is opened).
pub fn use_cache_dir(dir: &std::path::Path) {
    *IDS_FILE.write().unwrap() = Some(dir.join("openalex-ids.json"));
}

fn load_ids() -> Ids {
    let Some(p) = IDS_FILE.read().unwrap().clone() else { return Ids::new() };
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_ids(ids: &Ids) {
    let Some(p) = IDS_FILE.read().unwrap().clone() else { return };
    if let Ok(data) = serde_json::to_vec(ids) {
        let _ = super::state::write_atomic(&p, &data);
    }
}

/// OpenAlex's answers from earlier today (UTC), by address: a second run the same day (Look Now,
/// Retry, a run after the settings change) asks again only what didn't come.
static TODAY: Mutex<Option<(String, HashMap<String, Value>)>> = Mutex::new(None);

/// `metadata::get_json`, with today's answers kept.
pub fn cached_get(url: &str) -> Result<Value> {
    let day = super::time::utc_date(metadata::unix_now() as i64 * 1000);
    {
        let t = TODAY.lock().unwrap();
        if let Some((d, m)) = t.as_ref() {
            if *d == day {
                if let Some(v) = m.get(url) {
                    return Ok(v.clone());
                }
            }
        }
    }
    let v = metadata::get_json(url)?;
    let mut t = TODAY.lock().unwrap();
    if t.as_ref().is_none_or(|(d, _)| *d != day) {
        *t = Some((day, HashMap::new()));
    }
    if let Some((_, m)) = t.as_mut() {
        if m.len() >= 40 {
            m.clear();
        }
        m.insert(url.to_string(), v.clone());
    }
    Ok(v)
}

/// The jobs' papers from OpenAlex (blocking), the ids kept on this device.
pub fn gather_net(jobs: &[GatherJob], since: &str) -> Gathered {
    static ONE: Mutex<()> = Mutex::new(());
    let _g = ONE.lock().unwrap();
    let mut ids = load_ids();
    let before = ids.clone();
    let today = super::time::utc_date(metadata::unix_now() as i64 * 1000);
    let out = gather(jobs, since, &today, &cached_get, &mut ids);
    if ids != before {
        save_ids(&ids);
    }
    out
}
