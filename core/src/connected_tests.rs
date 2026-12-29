use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("lunta-connected-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn open() -> Arc<Library> {
    let root = tmp();
    Library::open(root.join("lib").to_string_lossy().into(), root.join("cache").to_string_lossy().into(), "test".into()).unwrap()
}

fn recorded(name: &str) -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/testdata/connected").join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn meta(title: &str, doi: &str) -> PaperMeta {
    PaperMeta { title: title.into(), doi: doi.into(), ..Default::default() }
}

/// The recorded answers for W4393185420; the Similar list fails.
fn net(calls: &AtomicUsize) -> impl Fn(&str) -> Result<Value> + Sync + '_ {
    move |url: &str| {
        calls.fetch_add(1, Ordering::SeqCst);
        if url.starts_with("https://api.openalex.org/works/doi:10.1016/j.cell.2024.02.030?") {
            Ok(recorded("work.json"))
        } else if url.contains("filter=cites:W4393185420&") {
            Ok(recorded("cited_by.json"))
        } else if url.contains("filter=cited_by:W4393185420&") {
            Ok(recorded("references.json"))
        } else if url.contains("filter=related_to:W4393185420&") {
            Err(CoreError::Network("api.openalex.org is busy (too many requests right now); try again in a minute".into()))
        } else if url.starts_with("https://api.openalex.org/works/") {
            Err(CoreError::Network("api.openalex.org answered HTTP 404".into()))
        } else {
            panic!("unexpected request {url}")
        }
    }
}

#[test]
fn the_lookup_key_is_the_doi_else_the_pubmed_id_else_the_arxiv_id() {
    assert_eq!(lookup_key(&meta("t", "https://doi.org/10.1016/J.CELL.2024.02.030")).as_deref(), Some("doi:10.1016/j.cell.2024.02.030"));
    assert_eq!(lookup_key(&PaperMeta { pmid: "38513664".into(), ..Default::default() }).as_deref(), Some("pmid:38513664"));
    assert_eq!(lookup_key(&PaperMeta { arxiv: "2401.01234v2".into(), ..Default::default() }).as_deref(), Some("doi:10.48550/arxiv.2401.01234"));
    assert_eq!(lookup_key(&PaperMeta { arxiv: "hep-th/9901001".into(), ..Default::default() }).as_deref(), Some("doi:10.48550/arxiv.hep-th/9901001"));
    assert_eq!(lookup_key(&PaperMeta::default()), None);
}

#[test]
fn a_papers_connections_mark_what_is_in_the_library_and_leave_the_paper_out() {
    let lib = open();
    let me = lib.add_paper(meta("Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology", "10.1016/j.cell.2024.02.030"), None, None, None).unwrap();
    let have = lib.add_paper(meta("Altered human oligodendrocyte heterogeneity in multiple sclerosis", "10.1038/S41586-019-0903-2"), None, None, None).unwrap();
    let calls = AtomicUsize::new(0);
    let get = net(&calls);
    let c = lib.paper_connections_with(&get, &me.id, true, 1_000).unwrap();
    assert_eq!(c.openalex, "W4393185420");
    assert_eq!((c.cited_by_count, c.references_count), (212, 97));

    assert_eq!(c.cited_by.len(), 2);
    let first = &c.cited_by[0];
    assert_eq!(first.meta.title, "Spatial transcriptomics of remyelinating lesions");
    assert_eq!(first.meta.doi, "10.1038/s41593-025-01111-1");
    assert_eq!(first.meta.authors, vec!["Ana Ruiz", "Jonas Ödman"]);
    assert_eq!(first.meta.journal, "Nature Neuroscience");
    assert_eq!(first.meta.pages, "1100-1112");
    assert!(first.open_access && first.cited_by == 40 && first.in_library.is_none());

    // its own entry (OpenAlex lists it among its references) is left out; the one you have is marked
    assert_eq!(c.references.len(), 2);
    assert!(c.references.iter().all(|h| h.in_library.as_deref() != Some(me.id.as_str())));
    let jakel = c.references.iter().find(|h| h.meta.doi == "10.1038/s41586-019-0903-2").unwrap();
    assert_eq!(jakel.in_library.as_deref(), Some(have.id.as_str()));

    // the list that failed is said; the others are there
    assert!(c.similar.is_empty());
    let p = c.problem.clone().unwrap();
    assert!(p.starts_with("Couldn't get Similar from OpenAlex: api.openalex.org is busy"), "{p}");
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[test]
fn an_answer_is_kept_for_hours_and_marked_again_each_time() {
    let lib = open();
    // (its own DOI: the kept answers are shared by the tests running alongside)
    let me = lib.add_paper(meta("Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology", "10.1016/j.cell.2024.02.031"), None, None, None).unwrap();
    let calls = AtomicUsize::new(0);
    let all_well = |url: &str| -> Result<Value> {
        calls.fetch_add(1, Ordering::SeqCst);
        if url.contains("related_to:") {
            Ok(json!({"results": []}))
        } else {
            net(&AtomicUsize::new(0))(&url.replace("02.031", "02.030"))
        }
    };
    let now = 5_000_000;
    let c = lib.paper_connections_with(&all_well, &me.id, true, now).unwrap();
    assert!(c.problem.is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    // added since: kept, and now marked
    let added = lib.add_paper(meta("Spatial transcriptomics of remyelinating lesions", "10.1038/s41593-025-01111-1"), None, None, None).unwrap();
    let again = lib.paper_connections_with(&all_well, &me.id, false, now + 60_000).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 4, "no requests the second time");
    assert_eq!(again.cited_by[0].in_library.as_deref(), Some(added.id.as_str()));
    // later than CACHE_MS, or Refresh: asked again
    lib.paper_connections_with(&all_well, &me.id, false, now + CACHE_MS + 1).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 8);
    lib.paper_connections_with(&all_well, &me.id, true, now + CACHE_MS + 2).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 12);
}

#[test]
fn a_paper_openalex_doesnt_have_has_no_connections_and_one_without_ids_is_said() {
    let lib = open();
    let unknown = lib.add_paper(meta("A paper OpenAlex has never heard of at all", "10.9999/nothing.here"), None, None, None).unwrap();
    let calls = AtomicUsize::new(0);
    let get = net(&calls);
    let c = lib.paper_connections_with(&get, &unknown.id, true, 1).unwrap();
    assert!(c.openalex.is_empty() && c.cited_by.is_empty() && c.references.is_empty() && c.problem.is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "no lists asked for");

    let bare = lib.add_paper(meta("A note without any identifier whatsoever", ""), None, None, None).unwrap();
    let e = lib.paper_connections_with(&get, &bare.id, true, 1).unwrap_err().to_string();
    assert!(e.contains("no DOI, PubMed ID or arXiv id"), "{e}");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_network_failure_on_the_lookup_is_an_error() {
    let lib = open();
    let p = lib.add_paper(meta("Some paper whose lookup fails here", "10.1/fails"), None, None, None).unwrap();
    let get = |_: &str| -> Result<Value> { Err(CoreError::Network("offline".into())) };
    assert!(lib.paper_connections_with(&get, &p.id, true, 1).is_err());
}

fn work(id: &str, title: &str, refs: &[&str], cited: u64) -> Value {
    json!({
        "id": format!("https://openalex.org/{id}"), "title": title, "doi": format!("https://doi.org/10.1/{}", id.to_lowercase()),
        "authorships": [{"author": {"display_name": "A. Author"}}], "publication_date": "2020-01-01",
        "cited_by_count": cited, "type": "article", "type_crossref": "journal-article", "open_access": {"is_oa": false},
        "referenced_works": refs.iter().map(|r| format!("https://openalex.org/{r}")).collect::<Vec<_>>(),
    })
}

#[test]
fn a_collection_is_missing_what_its_papers_share() {
    let lib = open();
    let col = lib.create_collection("Review".into(), None).unwrap();
    let a = lib.add_paper(meta("Remyelination in multiple sclerosis lesions", "10.1/wa"), None, None, None).unwrap();
    let b = lib.add_paper(meta("Oligodendrocyte precursor cells in lesions", "10.1/wb"), None, None, None).unwrap();
    let outside = lib.add_paper(meta("Not in the collection but in the library", "10.1/wz"), None, None, None).unwrap();
    for p in [&a, &b] {
        lib.set_membership(col.id.clone(), p.id.clone(), true).unwrap();
    }
    let get = |url: &str| -> Result<Value> {
        if url.contains("filter=doi:") {
            // both cite WX; A cites WZ (in the library, not the collection) and WY; B cites WA (in the collection)
            Ok(json!({"results": [work("WA", "Remyelination in multiple sclerosis lesions", &["WX", "WY", "WZ"], 10), work("WB", "Oligodendrocyte precursor cells in lesions", &["WX", "WA"], 5)]}))
        } else if url.contains("filter=cites:") {
            Ok(json!({"results": [work("WC", "A review citing both of the collection's papers", &["WA", "WB"], 30), {
                "id": "https://openalex.org/WE", "title": "Erratum: remyelination in lesions", "type": "erratum", "referenced_works": ["https://openalex.org/WA"]}]}))
        } else if url.contains("filter=openalex:") {
            Ok(json!({"results": [work("WX", "The work both papers cite in their references", &[], 500), work("WY", "Cited by one of them only, about lesions", &[], 50), work("WZ", "Not in the collection but in the library", &[], 5)]}))
        } else {
            panic!("unexpected {url}")
        }
    };
    let m = lib.collection_missing_with(&get, &col.id).unwrap();
    assert_eq!(m.papers, 2);
    assert!(m.problem.is_none());
    let titles: Vec<&str> = m.missing.iter().map(|x| x.hit.meta.title.as_str()).collect();
    // shared by both first; the erratum and the collection's own papers are left out
    assert_eq!(&titles[..2], &["A review citing both of the collection's papers", "The work both papers cite in their references"][..], "{titles:?}");
    assert!(!titles.iter().any(|t| t.starts_with("Erratum") || t.starts_with("Remyelination") || t.starts_with("Oligodendrocyte")));
    let x = &m.missing[1];
    assert_eq!((x.cited_by_these, x.cites_these), (2, 0));
    assert_eq!(x.shared_with.len(), 2);
    assert_eq!(m.missing[0].cites_these, 2);
    // a small collection: one shared paper is enough, and what is in the library is marked
    let z = m.missing.iter().find(|x| x.hit.meta.doi == "10.1/wz").unwrap();
    assert_eq!(z.hit.in_library.as_deref(), Some(outside.id.as_str()));
}

#[test]
fn a_collection_without_dois_asks_nothing() {
    let lib = open();
    let col = lib.create_collection("Empty".into(), None).unwrap();
    let get = |u: &str| -> Result<Value> { panic!("asked {u}") };
    let m = lib.collection_missing_with(&get, &col.id).unwrap();
    assert_eq!((m.papers, m.missing.len()), (0, 0));
}

#[test]
fn a_work_on_the_map_not_in_the_library_is_looked_up_by_its_doi() {
    let lib = open();
    let have = lib.add_paper(meta("Altered human oligodendrocyte heterogeneity in multiple sclerosis", "10.1038/S41586-019-0903-2"), None, None, None).unwrap();
    let calls = AtomicUsize::new(0);
    let get = net(&calls);
    let work = meta("Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology", "10.1016/j.cell.2024.02.030");
    let c = lib.work_connections_with(&get, &work, true, 1_000).unwrap();
    assert_eq!(c.openalex, "W4393185420");
    assert_eq!(c.cited_by.len(), 2);
    // the library's papers are marked, as for a paper in the library
    let jakel = c.references.iter().find(|h| h.meta.doi == "10.1038/s41586-019-0903-2").unwrap();
    assert_eq!(jakel.in_library.as_deref(), Some(have.id.as_str()));
    assert_eq!(calls.load(Ordering::SeqCst), 4);

    let none = lib.work_connections_with(&get, &meta("No ids", ""), true, 1_000);
    assert!(matches!(none, Err(CoreError::Invalid(_))));
}

#[test]
fn a_work_on_the_map_that_is_a_paper_kept_from_lookups_asks_nothing() {
    let lib = open();
    let work = meta("Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology", "10.1016/j.cell.2024.02.030");
    lib.add_protected_paper(work.clone(), None, None, None, true, true).unwrap();
    let calls = AtomicUsize::new(0);
    let get = net(&calls);
    assert!(lib.work_connections_with(&get, &work, true, 1_000).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
