use super::*;
use crate::model::PaperMeta;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn open() -> Arc<Library> {
    let d: PathBuf = std::env::temp_dir().join(format!("lunta-citemap-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    Library::open(d.join("lib").to_string_lossy().into(), d.join("cache").to_string_lossy().into(), "test".into()).unwrap()
}

/// DOIs are 10.1000/<test>-<id lowercased>, made unique per test (the lookups are cached across tests).
fn doi(t: &str, id: &str) -> String {
    format!("10.1000/{t}-{}", id.to_lowercase())
}

fn work(t: &str, id: &str, cited: u64) -> Value {
    json!({
        "id": format!("https://openalex.org/{t}{id}"), "title": format!("Paper {id}"), "doi": format!("https://doi.org/{}", doi(t, id)),
        "authorships": [{"author": {"display_name": "A. Author"}}], "publication_date": "2020-01-01",
        "cited_by_count": cited, "type": "article", "type_crossref": "journal-article", "open_access": {"is_oa": false},
    })
}

/// A small citation world: `cites` lists (citing, cited); `similar` (a, b).
struct World {
    t: &'static str,
    ids: Vec<&'static str>,
    cites: Vec<(&'static str, &'static str)>,
    similar: Vec<(&'static str, &'static str)>,
    calls: AtomicUsize,
}

impl World {
    fn get(&self, url: &str) -> crate::model::Result<Value> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let u = url.to_lowercase().replace("%2f", "/").replace("%3a", ":");
        let t = self.t;
        let full = |id: &str| format!("{t}{id}").to_lowercase();
        if let Some(rest) = u.split("filter=").nth(1) {
            let (kind, who) = rest.split_once(':').unwrap();
            let who = who.split('&').next().unwrap();
            let id = *self.ids.iter().find(|i| full(i) == who).unwrap();
            let out: Vec<&str> = match kind {
                "cites" => self.cites.iter().filter(|c| c.1 == id).map(|c| c.0).collect(),
                "cited_by" => self.cites.iter().filter(|c| c.0 == id).map(|c| c.1).collect(),
                _ => self.similar.iter().filter_map(|s| if s.0 == id { Some(s.1) } else if s.1 == id { Some(s.0) } else { None }).collect(),
            };
            return Ok(json!({"results": out.iter().map(|i| work(t, i, 10)).collect::<Vec<_>>()}));
        }
        for id in &self.ids {
            if u.contains(&format!("/works/doi:{}?", doi(t, id))) {
                let cited = self.cites.iter().filter(|c| c.1 == *id).count();
                let refs = self.cites.iter().filter(|c| c.0 == *id).count();
                let rel: Vec<String> = self.similar.iter().filter(|s| s.0 == *id || s.1 == *id).map(|_| "x".to_string()).collect();
                return Ok(json!({"id": format!("https://openalex.org/{}", full(id).to_uppercase()), "cited_by_count": cited, "referenced_works_count": refs, "related_works": rel}));
            }
        }
        Err(CoreError::Network("api.openalex.org answered HTTP 404".into()))
    }
}

fn meta(t: &str, id: &str) -> PaperMeta {
    PaperMeta { title: format!("Paper {id}"), doi: doi(t, id), date: "2020".into(), ..Default::default() }
}

fn edges(m: &CitationMap) -> Vec<(String, String, MapLink)> {
    let name = |k: &str| m.nodes.iter().find(|n| n.key == k).unwrap().hit.meta.title.trim_start_matches("Paper ").to_string();
    let mut v: Vec<_> = m.edges.iter().map(|e| (name(&e.from), name(&e.to), e.link)).collect();
    v.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    v
}

#[test]
fn a_map_points_from_the_citing_paper_to_the_cited_one_and_keeps_similar_apart() {
    let w = World { t: "m1", ids: vec!["S", "A", "B", "C", "D"], cites: vec![("S", "A"), ("S", "B"), ("C", "S")], similar: vec![("S", "D")], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m1", "S"), None, None, None).unwrap();
    let saved = PaperMeta { abstract_text: "Saved abstract".into(), ..meta("m1", "B") };
    let have_b = lib.add_paper(saved, None, None, None).unwrap();
    let get = |u: &str| w.get(u);
    let m = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap();

    assert_eq!(m.nodes.len(), 5);
    let seed = m.nodes.iter().find(|n| n.seed).unwrap();
    assert!(seed.explored && seed.key == format!("lib:{}", s.id));
    assert_eq!(
        edges(&m),
        vec![
            ("C".into(), "S".into(), MapLink::Cites),
            ("S".into(), "A".into(), MapLink::Cites),
            ("S".into(), "B".into(), MapLink::Cites),
            ("S".into(), "D".into(), MapLink::Similar),
        ]
    );
    // the library's paper is marked; the similar one is shown only on asking
    let b = m.nodes.iter().find(|n| n.hit.meta.title == "Paper B").unwrap();
    assert_eq!(b.key, format!("lib:{}", have_b.id));
    assert!(b.abstract_checked);
    assert_eq!(b.hit.meta.abstract_text, "Saved abstract");
    assert!(!seed.abstract_checked);
    let d = m.nodes.iter().find(|n| n.hit.meta.title == "Paper D").unwrap();
    assert!(d.only_similar && d.explorable && !d.explored);
    assert!(m.notes.is_empty() && m.problems.is_empty());
}

#[test]
fn exploring_a_paper_not_in_the_library_links_what_is_there_without_doubling_it() {
    // A is cited by S and by C; C cites S too
    let w = World { t: "m2", ids: vec!["S", "A", "C", "E"], cites: vec![("S", "A"), ("C", "S"), ("C", "A"), ("A", "E")], similar: vec![], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m2", "S"), None, None, None).unwrap();
    let get = |u: &str| w.get(u);
    let m = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap();
    let a = m.nodes.iter().find(|n| n.hit.meta.title == "Paper A").unwrap().key.clone();
    assert_eq!(a, format!("doi:{}", doi("m2", "A")));
    let m = lib.citation_map_explore_with(&get, m, &a, true, 1_000).unwrap();

    // S, A, C once each, and E new; S → A not doubled or turned round
    assert_eq!(m.nodes.len(), 4);
    assert_eq!(
        edges(&m),
        vec![
            ("A".into(), "E".into(), MapLink::Cites),
            ("C".into(), "A".into(), MapLink::Cites),
            ("C".into(), "S".into(), MapLink::Cites),
            ("S".into(), "A".into(), MapLink::Cites),
        ]
    );
    assert!(m.nodes.iter().find(|n| n.key == a).unwrap().explored);
}

#[test]
fn a_citation_replaces_a_similar_link_between_the_same_two() {
    let w = World { t: "m3", ids: vec!["S", "A"], cites: vec![("A", "S")], similar: vec![("S", "A")], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m3", "S"), None, None, None).unwrap();
    let get = |u: &str| w.get(u);
    let m = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap();
    assert_eq!(edges(&m), vec![("A".into(), "S".into(), MapLink::Cites)]);
    assert!(!m.nodes.iter().any(|n| n.only_similar));
}

#[test]
fn long_lists_are_cut_and_said() {
    let ids: Vec<&'static str> = (0..20).map(|i| &*Box::leak(format!("R{i}").into_boxed_str())).collect();
    let mut all = vec!["S"];
    all.extend(ids.iter().copied());
    let w = World { t: "m4", ids: all, cites: ids.iter().map(|r| ("S", *r)).collect(), similar: vec![], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m4", "S"), None, None, None).unwrap();
    let get = |u: &str| w.get(u);
    let m = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap();
    assert_eq!(m.nodes.len(), 1 + PER_LIST);
    assert_eq!(m.notes, vec![format!("Showing {PER_LIST} of 20 references of “Paper S”.")]);
}

#[test]
fn a_paper_kept_from_lookups_is_on_the_map_but_cant_be_explored_and_asks_nothing() {
    let w = World { t: "m5", ids: vec!["S", "K"], cites: vec![("S", "K")], similar: vec![], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m5", "S"), None, None, None).unwrap();
    let k = lib.add_protected_paper(meta("m5", "K"), None, None, None, true, true).unwrap();
    let get = |u: &str| w.get(u);
    let m = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap();
    let node = m.nodes.iter().find(|n| n.key == format!("lib:{}", k.id)).unwrap().clone();
    assert!(!node.explorable && node.abstract_checked);
    let before = w.calls.load(Ordering::SeqCst);
    assert!(lib.citation_map_explore_with(&get, m, &node.key, true, 1_000).is_err());
    assert_eq!(w.calls.load(Ordering::SeqCst), before);

    // and a map can't start from it
    assert!(lib.citation_map_with(&get, &k.id, true, 1_000).is_err());
    assert_eq!(w.calls.load(Ordering::SeqCst), before);
}

#[test]
fn a_paper_openalex_doesnt_have_has_no_map() {
    let w = World { t: "m6", ids: vec![], cites: vec![], similar: vec![], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m6", "S"), None, None, None).unwrap();
    let get = |u: &str| w.get(u);
    let e = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap_err();
    assert!(e.to_string().contains("OpenAlex doesn't have this paper"), "{e}");
}

#[test]
fn a_paper_added_to_the_library_from_the_map_stays_one_node() {
    // A is on the map unsaved; it is added to the library; exploring C finds A again, now marked
    let w = World { t: "m7", ids: vec!["S", "A", "C"], cites: vec![("S", "A"), ("C", "S"), ("C", "A")], similar: vec![], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m7", "S"), None, None, None).unwrap();
    let get = |u: &str| w.get(u);
    let m = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap();
    let a_key = m.nodes.iter().find(|n| n.hit.meta.title == "Paper A").unwrap().key.clone();
    assert!(a_key.starts_with("doi:"));
    let a = lib.add_paper(meta("m7", "A"), None, None, None).unwrap();
    let c = m.nodes.iter().find(|n| n.hit.meta.title == "Paper C").unwrap().key.clone();
    let m = lib.citation_map_explore_with(&get, m, &c, true, 1_000).unwrap();

    assert_eq!(m.nodes.len(), 3);
    let node = m.nodes.iter().find(|n| n.key == a_key).unwrap();
    assert_eq!(node.hit.in_library.as_deref(), Some(a.id.as_str()));
    assert_eq!(edges(&m), vec![("C".into(), "A".into(), MapLink::Cites), ("C".into(), "S".into(), MapLink::Cites), ("S".into(), "A".into(), MapLink::Cites)]);
}

/// Exploring a paper OpenAlex doesn't have says so, and the paper stays unexplored (found by a Codex helper, 29 Dec).
#[test]
fn exploring_a_paper_openalex_lacks_says_so() {
    let w = World { t: "m9", ids: vec!["S", "A"], cites: vec![("S", "A")], similar: vec![], calls: AtomicUsize::new(0) };
    let lib = open();
    let s = lib.add_paper(meta("m9", "S"), None, None, None).unwrap();
    let missing = format!("/works/doi:{}?", doi("m9", "a"));
    let get = |u: &str| if u.to_lowercase().replace("%2f", "/").replace("%3a", ":").contains(&missing) { Err(CoreError::Network("api.openalex.org answered HTTP 404".into())) } else { w.get(u) };
    let m = lib.citation_map_with(&get, &s.id, true, 1_000).unwrap();
    let a = m.nodes.iter().find(|n| n.hit.meta.title == "Paper A").unwrap().key.clone();
    assert!(lib.citation_map_explore_with(&get, m.clone(), &a, true, 2_000).is_err());
    assert!(!m.nodes.iter().find(|n| n.key == a).unwrap().explored);
}

#[test]
fn abstracts_stop_at_the_first_answer_and_remember_misses_too() {
    let sources = ["api.openalex.org", "www.ebi.ac.uk", "api.crossref.org", "api.semanticscholar.org"];
    let answers = [
        json!({"abstract_inverted_index": {"answer": [1], "An": [0]}}),
        json!({"resultList": {"result": [{"abstractText": "<p>An answer</p>"}]}}),
        json!({"message": {"abstract": "<jats:title>Abstract</jats:title><jats:p>An <jats:italic>answer</jats:italic></jats:p>"}}),
        json!({"abstract": "An answer"}),
    ];
    let lib = open();
    for winner in 0..=sources.len() {
        let calls = AtomicUsize::new(0);
        let m = meta("abstract", &winner.to_string());
        let get = |url: &str| {
            let i = calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(url.split('/').nth(2), Some(sources[i]));
            assert!(url.replace("%2F", "/").contains(&m.doi));
            assert!(!url.contains("mailto") && !url.contains('@'));
            if i == winner { return Ok(answers[i].clone()); }
            if i == 0 { return Err(CoreError::Network("timeout".into())); }
            Ok(json!({}))
        };
        let expected = if winner < sources.len() { "An answer" } else { "" };
        assert_eq!(lib.map_abstract_with(&get, &m), expected);
        assert_eq!(lib.map_abstract_with(&get, &m), expected);
        assert_eq!(calls.load(Ordering::SeqCst), (winner + 1).min(sources.len()));
    }
}

#[test]
fn a_pmid_alone_skips_doi_sources() {
    let m = PaperMeta { pmid: "12345".into(), ..Default::default() };
    let calls = AtomicUsize::new(0);
    let get = |url: &str| {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            assert!(url.contains("europepmc") && url.contains("EXT_ID:12345%20AND%20SRC:MED"));
            Ok(json!({"resultList": {"result": [{"abstractText": "<p> </p>"}]}}))
        } else {
            assert!(url.contains("api.semanticscholar.org/graph/v1/paper/PMID:12345?fields=abstract"));
            Ok(json!({"abstract": "A &amp; B"}))
        }
    };
    assert_eq!(open().map_abstract_with(&get, &m), "A & B");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn saved_and_protected_papers_and_existing_abstracts_need_no_request() {
    let lib = open();
    let never = |_: &str| -> Result<Value> { panic!("should not look up an abstract") };
    let mut m = meta("local", "A");
    m.abstract_text = "From the map".into();
    assert_eq!(lib.map_abstract_with(&never, &m), "From the map");
    let mut saved = m.clone();
    saved.abstract_text = "From the library".into();
    lib.add_paper(saved, None, None, None).unwrap();
    assert_eq!(lib.map_abstract_with(&never, &m), "From the library");
    let kept = meta("local", "B");
    lib.add_protected_paper(kept.clone(), None, None, None, true, true).unwrap();
    assert_eq!(lib.map_abstract_with(&never, &kept), "");
    assert_eq!(lib.map_abstract_with(&never, &PaperMeta::default()), "");
}

#[test]
fn reopening_a_map_reuses_the_answer_without_saving_it_to_the_paper() {
    let w = World { t: "m10", ids: vec!["S", "A"], cites: vec![("S", "A")], similar: vec![], calls: AtomicUsize::new(0) };
    let lib = open();
    let seed = lib.add_paper(meta("m10", "S"), None, None, None).unwrap();
    let abstract_get = |_: &str| Ok(json!({"abstract_inverted_index": {"Preview": [0]}}));
    assert_eq!(lib.map_abstract_with(&abstract_get, &seed.meta), "Preview");
    assert_eq!(lib.map_abstract_with(&|_| Ok(json!({})), &meta("m10", "A")), "");
    let m = lib.citation_map_with(&|u| w.get(u), &seed.id, true, 1_000).unwrap();
    assert!(m.nodes.iter().all(|n| n.abstract_checked));
    assert_eq!(m.nodes[0].hit.meta.abstract_text, "Preview");
    assert!(m.nodes[1].hit.meta.abstract_text.is_empty());
    assert!(lib.paper(seed.id).unwrap().meta.abstract_text.is_empty());
}
