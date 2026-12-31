//! From your library: in New for You, once a week, papers your library is built on but that aren't
//! in it, whatever their age (a user asked for recommendations from the whole library, not only
//! new papers: issue #1).
//!
//! - **Where from:** OpenAlex, about 20 list requests a week. The library's DOIs (the latest
//!   [`MAX_PAPERS`] added, 50 to a request) give each paper's OpenAlex id and its references
//!   (`referenced_works`); the works that cite them (`cites:`, 50 of yours to a request, the most
//!   cited 200 of each request) give what was built on them. A work that several of your papers
//!   cite, or that cites several of your papers, is a candidate; the details of the most shared
//!   candidates are asked for in lists of 50 ids.
//! - **Ranked by** how many of your papers it shares (cited by or citing), then how close it is to
//!   your interests paragraph, library and feedback (the feed's ranking, rank.rs).
//! - **Left out:** papers in your library, turned down here (Not for Me) or in the feed, offered in
//!   an earlier week, and works that aren't papers (editorials, errata, datasets…).
//! - **Off until turned on:** it sends your papers' DOIs to OpenAlex (the switch says so).
//! - **State:** `<library>/from-your-library.json`, shared with every device; whichever runs first
//!   in the week makes the list. A fetch that fails is said ("Couldn't get papers from your
//!   library", Retry) and the run stays due.

use super::journals::key_sentence;
use super::rank;
use super::run::{Finder, NetFinder};
use super::state::{write_atomic, FeedbackSnip, Files};
use super::text;
use super::time::{self, iso};
use crate::metadata;
use crate::model::{CoreError, PaperFilter, PaperMeta, Result, SortKey};
use crate::Library;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const FILE: &str = "from-your-library.json";
/// The library's most recently added papers with a DOI that are asked about.
pub const MAX_PAPERS: usize = 400;
/// Papers to a request (OpenAlex takes up to 100 values in an OR filter; 50 keeps the URL short).
pub const CHUNK: usize = 50;
/// Works citing yours: the most cited this many of each request.
pub const CITING_PER_REQUEST: usize = 200;
/// Candidates whose details are asked for.
pub const MAX_CANDIDATES: usize = 150;
/// Papers in the week's list.
pub const COUNT: usize = 10;
/// Reviews in it, at most.
pub const MAX_REVIEWS: usize = 3;
/// How often (a week).
pub const EVERY_MS: i64 = 7 * time::DAY_MS;
/// With fewer of your papers than this on OpenAlex, one shared paper is enough.
const SMALL_LIBRARY: usize = 15;

const SELECT: &str = "id,doi,title,authorships,publication_date,primary_location,ids,cited_by_count,open_access,abstract_inverted_index,biblio,type,type_crossref";
/// OpenAlex's types of works that are papers (and books): the rest (editorials, errata, letters,
/// datasets, paratext…) aren't recommended.
pub(crate) const PAPER_TYPES: &[&str] = &["article", "review", "preprint", "book", "book-chapter", "dissertation"];

// ---- the file ----

/// A paper in the week's list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FromLibraryRecord {
    /// its DOI (lowercase), else its OpenAlex id ("W123")
    pub key: String,
    pub openalex: String,
    pub title: String,
    pub authors: Vec<String>,
    pub date: String,
    pub journal: String,
    pub doi: String,
    pub url: String,
    pub r#abstract: String,
    pub cited_by: i64,
    /// how many of your papers cite it
    pub cited_by_yours: u32,
    /// how many of your papers it cites
    pub cites_yours: u32,
    /// titles of some of your papers it shares (up to 3)
    pub yours: Vec<String>,
    #[serde(with = "iso")]
    pub found: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_library: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// from-your-library.json.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FromLibraryState {
    pub on: bool,
    #[serde(with = "iso::opt", skip_serializing_if = "Option::is_none")]
    pub last_run: Option<i64>,
    /// how many of your papers were asked about in the last run (and found on OpenAlex)
    pub papers: u32,
    pub items: Vec<FromLibraryRecord>,
    /// keys already offered (never offered again in a later week)
    pub shown: Vec<String>,
    /// turned down here (Not for Me): papers like them come a little lower here
    pub dismissed: Vec<FeedbackSnip>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn path(files: &Files) -> PathBuf {
    files.library.join(FILE)
}

pub fn read(files: &Files) -> FromLibraryState {
    std::fs::read_to_string(path(files)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn change<T>(files: &Files, f: impl FnOnce(&mut FromLibraryState) -> T) -> Result<T> {
    let mut s = read(files);
    let out = f(&mut s);
    let data = serde_json::to_vec_pretty(&s).map_err(|e| CoreError::Invalid(e.to_string()))?;
    write_atomic(&path(files), &data)?;
    Ok(out)
}

// ---- the requests ----

/// Your papers (by DOI) with their OpenAlex ids and references.
pub fn references_url(dois: &[String]) -> String {
    format!(
        "https://api.openalex.org/works?filter=doi:{}&per_page={}&select=id,doi,referenced_works",
        dois.iter().map(|d| metadata::enc(d)).collect::<Vec<_>>().join("|"),
        dois.len().max(1)
    )
}

/// The most cited works citing any of these (OpenAlex ids), with their references.
pub fn citing_url(ids: &[String]) -> String {
    format!(
        "https://api.openalex.org/works?filter=cites:{}&sort=cited_by_count:desc&per_page={CITING_PER_REQUEST}&select={SELECT},referenced_works",
        ids.join("|")
    )
}

/// These works' details (OpenAlex ids).
pub fn details_url(ids: &[String]) -> String {
    format!("https://api.openalex.org/works?filter=openalex:{}&per_page={}&select={SELECT}", ids.join("|"), ids.len().max(1))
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

// ---- a run ----

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct FromLibraryReport {
    /// false when a run was already going on, or the section is off
    pub ran: bool,
    /// papers in the list
    pub found: u32,
    /// your papers found on OpenAlex
    pub papers: u32,
    /// works shared with your papers (before the details were asked for)
    pub candidates: u32,
    /// OpenAlex requests made
    pub requests: u32,
    pub problem: Option<String>,
    /// nothing could be fetched: the list is as it was and the run is still due
    pub failed: bool,
}

/// A shared work, as it is counted.
#[derive(Default)]
struct Shared {
    /// your papers (library ids) citing it
    cited_by: Vec<String>,
    /// your papers (library ids) it cites
    cites: Vec<String>,
    /// its details, when they came with it (the works citing yours)
    work: Option<Value>,
}

impl Shared {
    fn count(&self) -> usize {
        let mut all: HashSet<&str> = self.cited_by.iter().map(String::as_str).collect();
        all.extend(self.cites.iter().map(String::as_str));
        all.len()
    }
}

/// Looks for the week's papers and puts them in place of last week's.
pub fn run(lib: &Library, files: &Files, finder: &dyn Finder, now: i64) -> Result<FromLibraryReport> {
    let s = read(files);
    if !s.on {
        return Ok(FromLibraryReport::default());
    }
    let mut report = FromLibraryReport { ran: true, ..Default::default() };
    let fail = |report: &mut FromLibraryReport, e: String| -> Result<FromLibraryReport> {
        let why = if e.contains(metadata::OPENALEX_ALLOWANCE) { e } else { format!("Couldn't reach OpenAlex. {e}") };
        note_problem(files, &why)?;
        report.problem = Some(why);
        report.failed = true;
        Ok(report.clone())
    };

    // your papers with a DOI, the latest added first
    let every = lib.full_papers(PaperFilter::default(), SortKey::Added);
    let mut by_doi: HashMap<String, (String, String)> = HashMap::new();
    let mut dois: Vec<String> = vec![];
    // (never one added without online lookups: its DOI would be asked about)
    for p in every.iter().filter(|p| !p.no_lookups) {
        let d = text::doi_key(&p.meta.doi);
        if d.is_empty() || d.contains(',') || d.contains('|') || by_doi.contains_key(&d) {
            continue;
        }
        by_doi.insert(d.clone(), (p.id.clone(), p.meta.title.clone()));
        dois.push(d);
        if dois.len() >= MAX_PAPERS {
            break;
        }
    }
    if dois.is_empty() {
        change(files, |a| {
            a.items.clear();
            a.papers = 0;
            a.last_run = Some(now / 1000 * 1000);
        })?;
        note_problem(files, "")?;
        return Ok(report);
    }

    // 1. their OpenAlex ids and references
    let mut mine: HashMap<String, String> = HashMap::new(); // OpenAlex id -> library id
    let mut shared: HashMap<String, Shared> = HashMap::new();
    for (i, chunk) in dois.chunks(CHUNK).enumerate() {
        report.requests += 1;
        let j = match finder.get_json(&references_url(chunk)) {
            Ok(j) => j,
            Err(e) if i == 0 => return fail(&mut report, said(e)),
            Err(e) => {
                report.problem = Some(format!("OpenAlex: {}", said(e)));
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
    report.papers = mine.len() as u32;

    // 2. the works citing them (the most cited of each request)
    let mut ids: Vec<String> = mine.keys().cloned().collect();
    ids.sort();
    if report.problem.is_none() {
        for chunk in ids.chunks(CHUNK) {
            report.requests += 1;
            let j = match finder.get_json(&citing_url(chunk)) {
                Ok(j) => j,
                Err(e) => {
                    report.problem = Some(format!("OpenAlex: {}", said(e)));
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

    // 3. the most shared, not yours
    for id in mine.keys() {
        shared.remove(id);
    }
    let least = if mine.len() < SMALL_LIBRARY { 1 } else { 2 };
    let mut ranked: Vec<(String, Shared)> = shared.into_iter().filter(|(_, x)| x.count() >= least).collect();
    ranked.sort_by(|a, b| b.1.count().cmp(&a.1.count()).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(MAX_CANDIDATES);
    report.candidates = ranked.len() as u32;

    // 4. the details of those that came without them
    let missing: Vec<String> = ranked.iter().filter(|(_, x)| x.work.is_none()).map(|(id, _)| id.clone()).collect();
    let mut details: HashMap<String, Value> = HashMap::new();
    for chunk in missing.chunks(CHUNK) {
        report.requests += 1;
        match finder.get_json(&details_url(chunk)) {
            Ok(j) => {
                for w in j["results"].as_array().into_iter().flatten() {
                    details.insert(short(&w["id"]), w.clone());
                }
            }
            Err(e) => {
                report.problem = Some(format!("OpenAlex: {}", said(e)));
                break;
            }
        }
    }

    // 5. papers new to you, not turned down or offered before
    let fy = files.state();
    // (run again within the week, the week's list may come again; a new week's is new)
    let same_week = s.last_run.is_some_and(|l| now >= l && now - l < EVERY_MS);
    let current: HashSet<&str> = s.items.iter().filter(|_| same_week).map(|r| r.key.as_str()).collect();
    let offered: HashSet<&str> = s.shown.iter().map(String::as_str).filter(|k| !current.contains(k)).chain(s.dismissed.iter().map(|d| d.key.as_str())).collect();
    let feed_down: HashSet<&str> = fy.disliked.iter().map(|d| d.key.as_str()).collect();
    let titles: HashMap<&str, &str> = every.iter().map(|p| (p.id.as_str(), p.meta.title.as_str())).collect();
    let mut cands: Vec<(PaperMeta, String, u32, &Shared, String, bool)> = vec![]; // meta, OpenAlex id, cited_by, shared, key, a review
    for (id, x) in &ranked {
        let Some(w) = x.work.as_ref().or_else(|| details.get(id)) else { continue };
        if !PAPER_TYPES.contains(&w["type"].as_str().unwrap_or("")) {
            continue;
        }
        let Some(hit) = metadata::parse_works(&json!({ "results": [w] })).into_iter().next() else { continue };
        if hit.meta.title.chars().count() <= 10 {
            continue;
        }
        let key = { let d = text::doi_key(&hit.meta.doi); if d.is_empty() { id.clone() } else { d } };
        if offered.contains(key.as_str()) || feed_down.contains(key.as_str()) {
            continue;
        }
        if !hit.meta.doi.is_empty() && lib.find_by_doi(hit.meta.doi.clone()).is_some() {
            continue;
        }
        cands.push((hit.meta, id.clone(), hit.cited_by, x, key, w["type"].as_str() == Some("review")));
    }

    // 6. ranked: shared with your papers, then close to you
    let mut library: Vec<String> = every.iter().take(400).map(|p| text::snip(&p.meta.title, &p.meta.abstract_text)).collect();
    if let Some(me) = &fy.orcid {
        library.extend(me.papers.iter().map(|p| text::snip(&p.title, &p.r#abstract)));
    }
    let texts: Vec<String> = cands.iter().map(|c| text::snip(&c.0.title, &c.0.abstract_text)).collect();
    let snips = |l: &[FeedbackSnip]| l.iter().map(|x| x.text.clone()).collect::<Vec<_>>();
    let closeness = rank::score(&texts, &fy.interests, &library, &snips(&fy.liked), &snips(&fy.disliked), &snips(&fy.boosted));
    let turned_down = rank::score(&texts, "", &snips(&s.dismissed), &[], &[], &[]);
    let top_count = cands.iter().map(|c| c.3.count()).max().unwrap_or(1).max(1) as f64;
    let top_close = closeness.iter().cloned().fold(0.0_f64, f64::max).max(1e-9);
    let mut scored: Vec<(usize, f64)> = cands
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let share = (c.3.count() as f64).ln_1p() / top_count.ln_1p();
            (i, 0.65 * share + 0.35 * (closeness[i] / top_close) - 0.15 * turned_down[i])
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));

    // reviews cite many of your papers at once: at most MAX_REVIEWS of them, so the list is
    // mostly the papers themselves
    let mut reviews = 0;
    let picked: Vec<usize> = scored
        .iter()
        .map(|&(i, _)| i)
        .filter(|&i| {
            if !cands[i].5 {
                return true;
            }
            reviews += 1;
            reviews <= MAX_REVIEWS
        })
        .take(COUNT)
        .collect();
    let records: Vec<FromLibraryRecord> = picked
        .iter()
        .map(|&i| {
            let (m, id, cited_by, x, key, _) = &cands[i];
            let mut yours: Vec<String> = vec![];
            for lid in x.cited_by.iter().chain(&x.cites) {
                if let Some(t) = titles.get(lid.as_str()) {
                    let t = t.trim().to_string();
                    if !t.is_empty() && !yours.contains(&t) && yours.len() < 3 {
                        yours.push(t);
                    }
                }
            }
            FromLibraryRecord {
                key: key.clone(),
                openalex: id.clone(),
                title: m.title.clone(),
                authors: m.authors.clone(),
                date: m.date.clone(),
                journal: m.journal.clone(),
                doi: m.doi.clone(),
                url: if !m.doi.is_empty() { format!("https://doi.org/{}", m.doi) } else if !m.url.is_empty() { m.url.clone() } else { format!("https://openalex.org/{id}") },
                r#abstract: m.abstract_text.chars().take(3000).collect(),
                cited_by: *cited_by as i64,
                cited_by_yours: x.cited_by.len() as u32,
                cites_yours: x.cites.len() as u32,
                yours,
                found: now / 1000 * 1000,
                in_library: None,
                extra: Map::new(),
            }
        })
        .collect();
    report.found = records.len() as u32;
    let papers = report.papers;
    change(files, |a| {
        for r in &records {
            if !a.shown.contains(&r.key) {
                a.shown.push(r.key.clone());
            }
        }
        let excess = a.shown.len().saturating_sub(3000);
        a.shown.drain(..excess);
        a.items = records;
        a.papers = papers;
        a.last_run = Some(now / 1000 * 1000);
    })?;
    note_problem(files, "")?;
    Ok(report)
}

/// What went wrong in this device's latest run, kept on this device ("" for nothing).
fn note_problem(files: &Files, problem: &str) -> Result<()> {
    let mut l = files.local();
    if l.from_library_problem == problem {
        return Ok(());
    }
    l.from_library_problem = problem.to_string();
    files.save_local(&l)
}

/// Whether the week's papers are due: on, and no run in the last week (a phone leaves the first
/// two hours to a computer, unless it never ran).
pub fn is_due(files: &Files, now: i64, phone: bool) -> bool {
    let s = read(files);
    if !s.on {
        return false;
    }
    let Some(last) = s.last_run else { return true };
    let due = last + EVERY_MS;
    now >= due && !(phone && now < due + 2 * time::HOUR_MS)
}

// ---- feedback ----

/// Not for Me: off the list, never offered again, and papers like it a little lower here.
pub fn dismiss(files: &Files, key: &str) -> Result<()> {
    change(files, |s| {
        let Some(i) = s.items.iter().position(|r| r.key == key) else { return };
        let r = s.items.remove(i);
        s.dismissed.retain(|d| d.key != key);
        s.dismissed.push(FeedbackSnip { key: key.to_string(), text: text::snip(&r.title, &r.r#abstract) });
        let excess = s.dismissed.len().saturating_sub(200);
        s.dismissed.drain(..excess);
    })
}

pub fn added(files: &Files, key: &str, id: &str) -> Result<()> {
    change(files, |s| {
        if let Some(r) = s.items.iter_mut().find(|r| r.key == key) {
            r.in_library = Some(id.to_string());
        }
    })
}

// ---- what the apps show ----

/// A paper in the section.
#[derive(Serialize, Clone, Debug, PartialEq, uniffi::Record)]
pub struct FromLibraryPaper {
    pub key: String,
    pub title: String,
    pub authors: Vec<String>,
    /// "Jane Doe et al. · Nature · 2009"
    pub byline: String,
    pub journal: String,
    pub date: String,
    pub doi: String,
    pub link: String,
    pub abstract_text: String,
    /// the abstract's "Here we show…" sentence, else its first
    pub line: String,
    /// why: "Cited by 4 of your papers, including “…”"
    pub reason: String,
    pub cited_by_yours: u32,
    pub cites_yours: u32,
    pub in_library: Option<String>,
}

/// "From your library".
#[derive(Serialize, Clone, Debug, PartialEq, uniffi::Record)]
pub struct FromLibraryView {
    pub on: bool,
    /// "From 212 of your papers · 22 Dec"
    pub subtitle: String,
    pub papers: Vec<FromLibraryPaper>,
    pub last_run: Option<i64>,
    pub next_run: i64,
    /// what went wrong in this device's latest run
    pub problem: Option<String>,
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn of_yours(n: u32) -> String {
    if n == 1 { "1 of your papers".into() } else { format!("{n} of your papers") }
}

/// Why a paper is in the list.
pub fn reason(r: &FromLibraryRecord) -> String {
    let what = match (r.cited_by_yours, r.cites_yours) {
        (0, 0) => return String::new(),
        (a, 0) => format!("Cited by {}", of_yours(a)),
        (0, b) => format!("Cites {}", of_yours(b)),
        (a, b) => format!("Cited by {a} and cites {} of your papers", b),
    };
    match r.yours.first() {
        Some(t) if r.cited_by_yours + r.cites_yours > 1 => format!("{what}, including “{}”", t.trim_end_matches('.')),
        Some(t) => format!("{what}: “{}”", t.trim_end_matches('.')),
        None => what,
    }
}

pub fn view(s: &FromLibraryState, local_problem: Option<&str>, now: i64, tz_min: i32) -> FromLibraryView {
    let papers = s
        .items
        .iter()
        .map(|r| {
            let who = match r.authors.first() {
                Some(a) if r.authors.len() > 1 => format!("{a} et al."),
                Some(a) => a.clone(),
                None => String::new(),
            };
            let year = r.date.get(..4).unwrap_or("").to_string();
            FromLibraryPaper {
                key: r.key.clone(),
                title: r.title.clone(),
                authors: r.authors.clone(),
                byline: [who, r.journal.clone(), year].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
                journal: r.journal.clone(),
                date: r.date.clone(),
                doi: r.doi.clone(),
                link: r.url.clone(),
                abstract_text: r.r#abstract.clone(),
                line: key_sentence(&r.r#abstract),
                reason: reason(r),
                cited_by_yours: r.cited_by_yours,
                cites_yours: r.cites_yours,
                in_library: r.in_library.clone(),
            }
        })
        .collect();
    let day = s.last_run.map(|r| {
        let (_, m, d) = time::civil(time::local_day(r, tz_min));
        format!("{d} {}", MONTHS[m as usize - 1])
    });
    let from = (s.last_run.is_some() && s.papers > 0).then(|| format!("From {}", of_yours(s.papers)));
    FromLibraryView {
        on: s.on,
        subtitle: [from, day].into_iter().flatten().collect::<Vec<_>>().join(" · "),
        papers,
        last_run: s.last_run,
        next_run: s.last_run.map_or(now, |l| l + EVERY_MS),
        problem: local_problem.filter(|p| !p.is_empty()).map(str::to_string),
    }
}

// ---- the handle ----

/// From your library on one library (all apps: UniFFI for Apple and Android, directly from the
/// desktop app's Rust).
#[derive(uniffi::Object)]
pub struct FromYourLibrary {
    lib: Arc<Library>,
    files: Files,
    lock: Mutex<()>,
    running: AtomicBool,
}

impl FromYourLibrary {
    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn state(&self) -> FromLibraryState {
        read(&self.files)
    }

    /// Runs with this finder (the tests' recorded answers).
    pub fn run_with(&self, finder: &dyn Finder, now_ms: i64) -> Result<FromLibraryReport> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(FromLibraryReport::default());
        }
        crate::metadata::set_openalex_key(self.files.state().openalex_key.as_deref().unwrap_or(""));
        let r = run(&self.lib, &self.files, finder, now_ms);
        self.running.store(false, Ordering::SeqCst);
        r
    }
}

#[uniffi::export]
impl FromYourLibrary {
    /// `library_dir`: the library folder; `local_dir`: this app's own folder (as for NewForYou).
    #[uniffi::constructor]
    pub fn new(library: Arc<Library>, library_dir: String, local_dir: String) -> Arc<Self> {
        Arc::new(FromYourLibrary { lib: library, files: Files::new(library_dir, local_dir), lock: Mutex::new(()), running: AtomicBool::new(false) })
    }

    pub fn view(&self, now_ms: i64, tz_min: i32) -> FromLibraryView {
        let local = self.files.local();
        view(&self.state(), Some(local.from_library_problem.as_str()), now_ms, tz_min)
    }

    /// On (due at once) or off.
    pub fn set_on(&self, on: bool) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        change(&self.files, |s| {
            if s.on != on {
                s.on = on;
                s.last_run = None;
            }
        })
    }

    /// `phone`: leave the first two hours after it's due to a computer.
    pub fn is_due(&self, now_ms: i64, phone: bool) -> bool {
        is_due(&self.files, now_ms, phone)
    }

    /// Looks for the week's papers now (blocking: about 20 OpenAlex requests, some seconds).
    pub fn run(&self, now_ms: i64) -> Result<FromLibraryReport> {
        self.run_with(&NetFinder, now_ms)
    }

    pub fn dismiss(&self, key: String) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        dismiss(&self.files, &key)
    }

    pub fn added(&self, key: String, id: String) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        added(&self.files, &key, &id)
    }

    /// The paper's details, to add it.
    pub fn find_meta(&self, key: String) -> Option<PaperMeta> {
        self.state().items.into_iter().find(|r| r.key == key).map(|r| PaperMeta {
            title: r.title,
            authors: r.authors,
            date: r.date,
            journal: r.journal,
            doi: r.doi,
            url: r.url,
            abstract_text: r.r#abstract,
            work_type: "journal-article".into(),
            ..Default::default()
        })
    }
}
