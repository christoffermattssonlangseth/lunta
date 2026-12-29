//! **The Challenge retrieval benchmark** (`#[ignore]`d; run it by hand):
//!
//! ```sh
//! cd eval/challenge && python3 fetch.py      # the open-access papers of claims.json → data/
//! cd ../../core && cargo test --lib challenge_benchmark -- --ignored --nocapture
//! ```
//!
//! The claims, their queries and the passages that support, contradict or qualify each one are in
//! `eval/challenge/claims.json` (`LUNTA_CHALLENGE_BENCH` for another folder): public claims, with
//! the relevant passages chosen by someone other than the person tuning the ranking, quoted word
//! for word from open-access papers (CC BY or CC0). `fetch.py` downloads the papers' JATS from
//! Europe PMC into `data/` (git-ignored, never committed) and checks every quote is in them.
//!
//! Four configurations on the same claims and papers, all papers in one library:
//! 1. `search`: the library's search (`Library::search`) per query, then each paper's best
//!    passages as check_citation gives them (`claim_papers`), merged by rank across queries;
//! 2. `pooled`: find_passages, pooled BM25 with its own tokeniser, no cue slots;
//! 3. `cues`: the same with cue slots;
//! 4. `cues_phrases`: 3 with the agent's filters of each claim (`agent_filters`: phrases,
//!    require_any, require_cues on its queries).
//!
//! Measured at 10 passages: contrary, supporting and qualifying recall (macro over the claims
//! that have such passages), contrary recall for passages without any recognised cue, distinct
//! papers, the share of cue-slot passages that are none of the labelled ones (misleading cues),
//! characters returned, and latency (p95).
//!
//! **The stop rule** (agreed before any run, agent-debate-1227.md): cue slots become the default
//! only if, against `pooled`, they raise macro contrary recall@10 by at least 10 points, lose at
//! most 5 points of supporting recall, stay within 25% of its p95 latency, and improve contrary
//! recall on at least 6 more claims than they worsen (scaled: a fifth of the claims). Otherwise
//! pooled BM25 ships and cue slots stay off (`CUE_SLOTS_DEFAULT`), `require_cues` an option.

use super::*;
use serde::Deserialize;
use std::time::Instant;

#[derive(Deserialize, Default)]
struct Bench {
    #[serde(default)]
    claims: Vec<BenchClaim>,
}

#[derive(Deserialize, Clone)]
struct BenchQuery {
    id: String,
    text: String,
}

#[derive(Deserialize, Clone, Default)]
struct AgentFilter {
    /// The query it applies to; a new query when no query has this id (then `text` is needed).
    query: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    phrases: Vec<String>,
    #[serde(default)]
    require_any: Vec<String>,
    #[serde(default)]
    require_cues: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
struct Gold {
    /// The paper's key (its PMCID).
    paper: String,
    quote: String,
    /// Contrary without any word of the cue lists (to see what cues cannot find).
    #[serde(default)]
    cue_free: bool,
}

#[derive(Deserialize, Clone)]
struct BenchClaim {
    id: String,
    #[allow(dead_code)]
    claim: String,
    queries: Vec<BenchQuery>,
    #[serde(default)]
    agent_filters: Vec<AgentFilter>,
    /// Papers left out (the one the claim is from).
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    supporting: Vec<Gold>,
    #[serde(default)]
    contrary: Vec<Gold>,
    #[serde(default)]
    qualifying: Vec<Gold>,
}

/// A paper as fetch.py writes it (data/<key>.json).
#[derive(Deserialize)]
struct Fetched {
    key: String,
    title: String,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    year: String,
    #[serde(default)]
    abstract_text: String,
    text: String,
    license: String,
}

/// A returned passage: its paper's key, text, and whether a cue slot chose it.
#[derive(Clone, Debug)]
struct Returned {
    paper: String,
    text: String,
    cue_slot: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct ClaimScore {
    contrary: Option<f64>,
    supporting: Option<f64>,
    qualifying: Option<f64>,
    cue_free_contrary: Option<f64>,
    distinct_papers: usize,
    cue_slot_hits: usize,
    misleading_cue_hits: usize,
    chars: usize,
    ms: f64,
}

const AT: usize = 10;

fn norm(s: &str) -> String {
    s.chars()
        .map(|c| if matches!(c, '\u{2010}' | '\u{2011}' | '\u{2212}' | '\u{2013}') { '-' } else { c })
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn found(g: &Gold, list: &[Returned]) -> bool {
    let q = norm(&g.quote);
    list.iter().take(AT).any(|r| r.paper == g.paper && norm(&r.text).contains(&q))
}

fn recall(gold: &[&Gold], list: &[Returned]) -> Option<f64> {
    (!gold.is_empty()).then(|| gold.iter().filter(|g| found(g, list)).count() as f64 / gold.len() as f64)
}

fn score(c: &BenchClaim, list: &[Returned], ms: f64) -> ClaimScore {
    let top: Vec<Returned> = list.iter().take(AT).cloned().collect();
    let all: Vec<&Gold> = c.supporting.iter().chain(&c.contrary).chain(&c.qualifying).collect();
    let labelled = |r: &Returned| all.iter().any(|g| found(g, std::slice::from_ref(r)));
    let cue_slot: Vec<&Returned> = top.iter().filter(|r| r.cue_slot).collect();
    ClaimScore {
        contrary: recall(&c.contrary.iter().collect::<Vec<_>>(), &top),
        supporting: recall(&c.supporting.iter().collect::<Vec<_>>(), &top),
        qualifying: recall(&c.qualifying.iter().collect::<Vec<_>>(), &top),
        cue_free_contrary: recall(&c.contrary.iter().filter(|g| g.cue_free).collect::<Vec<_>>(), &top),
        distinct_papers: top.iter().map(|r| r.paper.as_str()).collect::<HashSet<_>>().len(),
        cue_slot_hits: cue_slot.len(),
        misleading_cue_hits: cue_slot.iter().filter(|r| !labelled(r)).count(),
        chars: top.iter().map(|r| r.text.chars().count()).sum(),
        ms,
    }
}

fn macro_avg(s: &[ClaimScore], f: impl Fn(&ClaimScore) -> Option<f64>) -> f64 {
    let v: Vec<f64> = s.iter().filter_map(f).collect();
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

fn p95(s: &[ClaimScore]) -> f64 {
    let mut v: Vec<f64> = s.iter().map(|x| x.ms).collect();
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f64 * 0.95).ceil() as usize).clamp(1, v.len()) - 1]
}

/// Does cue diversity earn its place (see the module's docs)? And why, in a line.
fn stop_rule(pooled: &[ClaimScore], cues: &[ClaimScore]) -> (bool, String) {
    let gain = macro_avg(cues, |s| s.contrary) - macro_avg(pooled, |s| s.contrary);
    let loss = macro_avg(pooled, |s| s.supporting) - macro_avg(cues, |s| s.supporting);
    let (lp, lc) = (p95(pooled), p95(cues));
    let (mut wins, mut losses) = (0usize, 0usize);
    for (a, b) in pooled.iter().zip(cues) {
        if let (Some(x), Some(y)) = (a.contrary, b.contrary) {
            if y > x {
                wins += 1;
            } else if y < x {
                losses += 1;
            }
        }
    }
    let with_contrary = pooled.iter().filter(|s| s.contrary.is_some()).count();
    let margin = ((with_contrary as f64) / 5.0).ceil() as usize; // 6 of 30
    let keep = gain >= 0.10 && loss <= 0.05 && lc <= lp * 1.25 + 1e-9 && wins >= losses + margin.max(1);
    let why = format!(
        "contrary recall@10 {:+.1} points (need +10), supporting {:+.1} (need ≥ −5), p95 {:.0} ms vs {:.0} ms (need ≤ +25%), {wins} claims better and {losses} worse (need {} more better)",
        gain * 100.0,
        -loss * 100.0,
        lc,
        lp,
        margin.max(1)
    );
    (keep, why)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Config {
    Search,
    Pooled,
    Cues,
    CuesPhrases,
}

impl Config {
    const ALL: [Config; 4] = [Config::Search, Config::Pooled, Config::Cues, Config::CuesPhrases];
    fn key(self) -> &'static str {
        match self {
            Config::Search => "search",
            Config::Pooled => "pooled",
            Config::Cues => "cues",
            Config::CuesPhrases => "cues_phrases",
        }
    }
}

/// A claim's queries, with its agent filters for `cues_phrases`.
fn bench_queries(c: &BenchClaim, filters: bool) -> Vec<PassageQuery> {
    let mut qs: Vec<PassageQuery> = c.queries.iter().map(|q| PassageQuery { id: q.id.clone(), text: q.text.clone(), ..Default::default() }).collect();
    if filters {
        for f in &c.agent_filters {
            let cues: Vec<CueKind> = f.require_cues.iter().filter_map(|k| CueKind::parse(k)).collect();
            match qs.iter_mut().find(|q| q.id == f.query) {
                Some(q) => {
                    q.phrases.extend(f.phrases.iter().cloned());
                    q.require_any.extend(f.require_any.iter().cloned());
                    q.require_cues.extend(cues);
                }
                None => qs.push(PassageQuery { id: f.query.clone(), text: f.text.clone().unwrap_or_default(), phrases: f.phrases.clone(), require_any: f.require_any.clone(), require_cues: cues }),
            }
        }
    }
    qs
}

fn run(lib: &Library, cfg: Config, c: &BenchClaim, scope: &[String], key_of: &HashMap<String, String>, id_of: &HashMap<String, String>) -> (Vec<Returned>, f64) {
    let exclude: Vec<String> = c.exclude.iter().filter_map(|k| id_of.get(k).cloned()).collect();
    let t = Instant::now();
    let list: Vec<Returned> = match cfg {
        Config::Search => {
            // per query: the search's papers, each paper's best passages; then by rank across queries
            let per_query: Vec<Vec<Returned>> = c
                .queries
                .iter()
                .map(|q| {
                    let ids: Vec<String> = lib.search(q.text.clone(), 10).unwrap_or_default().into_iter().map(|h| h.paper.id).filter(|id| !exclude.contains(id)).collect();
                    lib.claim_papers(q.text.clone(), String::new(), ids)
                        .into_iter()
                        .flat_map(|p| {
                            let key = key_of.get(&p.paper_id).cloned().unwrap_or_default();
                            p.passages.into_iter().map(move |x| Returned { paper: key.clone(), text: x.text, cue_slot: false })
                        })
                        .collect()
                })
                .collect();
            let mut out: Vec<Returned> = vec![];
            let depth = per_query.iter().map(Vec::len).max().unwrap_or(0);
            for d in 0..depth {
                for l in &per_query {
                    if let Some(r) = l.get(d) {
                        if !out.iter().any(|o| o.paper == r.paper && o.text == r.text) {
                            out.push(r.clone());
                        }
                    }
                }
            }
            out.truncate(AT);
            out
        }
        _ => {
            let opts = PassageOptions { exclude_ids: exclude, limit: AT, cue_slots: cfg != Config::Pooled, ..Default::default() };
            let r = lib.find_passages(scope, &bench_queries(c, cfg == Config::CuesPhrases), &opts).expect("find_passages");
            r.hits.into_iter().map(|h| Returned { paper: key_of.get(&h.paper_id).cloned().unwrap_or_default(), text: h.text, cue_slot: h.selected_by == "cue_slot" }).collect()
        }
    };
    (list, t.elapsed().as_secs_f64() * 1000.0)
}

#[test]
#[ignore] // the benchmark: fetch the papers first (eval/challenge/fetch.py); see the module's docs
fn challenge_benchmark() {
    let dir = std::env::var("LUNTA_CHALLENGE_BENCH").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../eval/challenge"));
    let bench: Bench = serde_json::from_str(&std::fs::read_to_string(dir.join("claims.json")).expect("eval/challenge/claims.json")).expect("claims.json is JSON");
    assert!(!bench.claims.is_empty(), "claims.json has no claims yet: add them (public claims, passages chosen independently), then run fetch.py");
    let data = dir.join("data");
    let mut papers: Vec<Fetched> = vec![];
    for e in std::fs::read_dir(&data).unwrap_or_else(|_| panic!("no {}: run fetch.py first", data.display())) {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "json") && !p.file_name().unwrap().to_string_lossy().starts_with("results") {
            papers.push(serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", p.display())));
        }
    }
    for p in &papers {
        let l = p.license.to_lowercase();
        assert!(l.contains("creativecommons.org/licenses/by") || l.contains("publicdomain/zero") || l.contains("cc by") || l.contains("cc0"), "{} is not CC BY or CC0 ({}): leave it out", p.key, p.license);
    }
    // every labelled passage is in its paper, word for word
    let text_of: HashMap<&str, String> = papers.iter().map(|p| (p.key.as_str(), norm(&format!("{}\n{}", p.abstract_text, p.text)))).collect();
    let mut missing = vec![];
    for c in &bench.claims {
        for g in c.supporting.iter().chain(&c.contrary).chain(&c.qualifying) {
            if !text_of.get(g.paper.as_str()).is_some_and(|t| t.contains(&norm(&g.quote))) {
                missing.push(format!("{}: {} “{}”", c.id, g.paper, g.quote));
            }
        }
    }
    assert!(missing.is_empty(), "labelled passages not in their papers' text:\n{}", missing.join("\n"));

    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::open(tmp.path().join("lib").display().to_string(), tmp.path().join("cache").display().to_string(), "bench".into()).unwrap();
    let mut key_of = HashMap::new();
    let mut id_of = HashMap::new();
    for p in &papers {
        let meta = PaperMeta { title: p.title.clone(), authors: p.authors.clone(), date: p.year.clone(), abstract_text: p.abstract_text.clone(), ..Default::default() };
        let id = lib.add_paper(meta, None, None, Some(p.text.clone())).unwrap().id;
        key_of.insert(id.clone(), p.key.clone());
        id_of.insert(p.key.clone(), id);
    }
    while matches!(lib.index_fulltext(200), Ok(n) if n > 0) {}
    let scope: Vec<String> = id_of.values().cloned().collect();
    assert!(scope.len() <= MAX_PAPERS, "{} papers: at most {MAX_PAPERS} in one search", scope.len());

    let mut scores: HashMap<&'static str, Vec<ClaimScore>> = HashMap::new();
    let mut per_claim = vec![];
    for c in &bench.claims {
        let mut row = serde_json::Map::new();
        for cfg in Config::ALL {
            let (list, ms) = run(&lib, cfg, c, &scope, &key_of, &id_of);
            let s = score(c, &list, ms);
            row.insert(cfg.key().into(), serde_json::json!({"contrary": s.contrary, "supporting": s.supporting, "qualifying": s.qualifying, "cue_free_contrary": s.cue_free_contrary, "distinct_papers": s.distinct_papers, "cue_slot_hits": s.cue_slot_hits, "misleading_cue_hits": s.misleading_cue_hits, "chars": s.chars, "ms": s.ms}));
            scores.entry(cfg.key()).or_default().push(s);
        }
        per_claim.push(serde_json::json!({"claim": c.id, "results": row}));
    }

    println!("\nChallenge benchmark: {} claims, {} papers, recall at {AT}\n", bench.claims.len(), papers.len());
    println!("{:<13} {:>9} {:>11} {:>11} {:>9} {:>8} {:>11} {:>8} {:>8}", "config", "contrary", "supporting", "qualifying", "cue-free", "papers", "misleading", "chars", "p95 ms");
    let mut summary = serde_json::Map::new();
    for cfg in Config::ALL {
        let s = &scores[cfg.key()];
        let slots: usize = s.iter().map(|x| x.cue_slot_hits).sum();
        let mis: usize = s.iter().map(|x| x.misleading_cue_hits).sum();
        let misleading = if slots > 0 { mis as f64 / slots as f64 } else { 0.0 };
        let papers_avg = s.iter().map(|x| x.distinct_papers as f64).sum::<f64>() / s.len() as f64;
        let chars_avg = s.iter().map(|x| x.chars as f64).sum::<f64>() / s.len() as f64;
        println!(
            "{:<13} {:>9.2} {:>11.2} {:>11.2} {:>9.2} {:>8.1} {:>11.2} {:>8.0} {:>8.0}",
            cfg.key(),
            macro_avg(s, |x| x.contrary),
            macro_avg(s, |x| x.supporting),
            macro_avg(s, |x| x.qualifying),
            macro_avg(s, |x| x.cue_free_contrary),
            papers_avg,
            misleading,
            chars_avg,
            p95(s)
        );
        summary.insert(cfg.key().into(), serde_json::json!({"contrary": macro_avg(s, |x| x.contrary), "supporting": macro_avg(s, |x| x.supporting), "qualifying": macro_avg(s, |x| x.qualifying), "cue_free_contrary": macro_avg(s, |x| x.cue_free_contrary), "distinct_papers": papers_avg, "misleading_cue_rate": misleading, "chars": chars_avg, "p95_ms": p95(s)}));
    }
    let (keep, why) = stop_rule(&scores["pooled"], &scores["cues"]);
    println!("\nStop rule: {}. {why}\n", if keep { "cue slots earn their place: CUE_SLOTS_DEFAULT may be turned on" } else { "pooled BM25 ships; cue slots stay off" });
    let out = serde_json::json!({"claims": bench.claims.len(), "papers": papers.len(), "summary": summary, "stop_rule": {"keep_cue_slots": keep, "why": why}, "per_claim": per_claim});
    let path = data.join(format!("results-{}.json", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()));
    std::fs::write(&path, serde_json::to_string_pretty(&out).unwrap()).unwrap();
    println!("Per claim: {}", path.display());
}

// ---------------------------------------------------------------- the scoring itself

fn g(paper: &str, quote: &str) -> Gold {
    Gold { paper: paper.into(), quote: quote.into(), cue_free: false }
}

fn r(paper: &str, text: &str, cue_slot: bool) -> Returned {
    Returned { paper: paper.into(), text: text.into(), cue_slot }
}

#[test]
fn bench_scoring() {
    let c = BenchClaim {
        id: "c".into(),
        claim: "X precedes Y.".into(),
        queries: vec![],
        agent_filters: vec![],
        exclude: vec![],
        supporting: vec![g("A", "X came first"), g("B", "X before Y")],
        contrary: vec![g("C", "Y came first"), Gold { cue_free: true, ..g("D", "Y led") }],
        qualifying: vec![],
    };
    let list = vec![r("A", "In mice, X came first – then Y.", false), r("C", "Here  Y came\nfirst.", true), r("E", "Unrelated, but cued.", true), r("B", "x before y", false)];
    let s = score(&c, &list, 12.0);
    assert_eq!((s.supporting, s.contrary, s.qualifying, s.cue_free_contrary), (Some(1.0), Some(0.5), None, Some(0.0)));
    assert_eq!((s.distinct_papers, s.cue_slot_hits, s.misleading_cue_hits), (4, 2, 1));
    // the quote must be in a passage of its own paper
    assert_eq!(score(&c, &[r("Z", "X came first", false)], 1.0).supporting, Some(0.0));
}

#[test]
fn bench_stop_rule() {
    let s = |contrary: f64, supporting: f64, ms: f64| ClaimScore { contrary: Some(contrary), supporting: Some(supporting), ms, ..Default::default() };
    let pooled: Vec<ClaimScore> = (0..30).map(|_| s(0.4, 0.8, 100.0)).collect();
    // better on 10 claims by a full point: +33 points, nothing lost
    let better: Vec<ClaimScore> = (0..30).map(|i| s(if i < 10 { 1.0 } else { 0.4 }, 0.8, 110.0)).collect();
    assert!(stop_rule(&pooled, &better).0);
    // the same gain, but slower by half
    let slow: Vec<ClaimScore> = (0..30).map(|i| s(if i < 10 { 1.0 } else { 0.4 }, 0.8, 150.0)).collect();
    assert!(!stop_rule(&pooled, &slow).0);
    // a large gain on 3 claims only: not enough claims better
    let few: Vec<ClaimScore> = (0..30).map(|i| s(if i < 3 { 1.0 } else { 0.4 }, 0.8, 100.0)).collect();
    let (keep, why) = stop_rule(&pooled, &few);
    assert!(!keep, "{why}");
    // supporting recall lost
    let lossy: Vec<ClaimScore> = (0..30).map(|i| s(if i < 10 { 1.0 } else { 0.4 }, 0.7, 100.0)).collect();
    assert!(!stop_rule(&pooled, &lossy).0);
    // the agent's filters reach a query
    let c = BenchClaim {
        id: "c".into(),
        claim: String::new(),
        queries: vec![BenchQuery { id: "q1".into(), text: "x y".into() }],
        agent_filters: vec![
            AgentFilter { query: "q1".into(), require_cues: vec!["negation".into()], ..Default::default() },
            AgentFilter { query: "extra".into(), text: Some("z".into()), phrases: vec!["did not".into()], ..Default::default() },
        ],
        exclude: vec![],
        supporting: vec![],
        contrary: vec![],
        qualifying: vec![],
    };
    assert!(bench_queries(&c, false)[0].require_cues.is_empty());
    let qs = bench_queries(&c, true);
    assert_eq!((qs.len(), qs[0].require_cues.clone(), qs[1].phrases.clone()), (2, vec![CueKind::Negation], vec!["did not".to_string()]));
}
