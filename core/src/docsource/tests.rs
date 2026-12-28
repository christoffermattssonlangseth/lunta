//! A document's sources: the same id after a switch to the published version, edited records,
//! remapping only by identifiers that agree, the writer's decisions, and the citation API's answers.

use super::*;
use std::sync::Arc;

fn library() -> (tempfile::TempDir, Arc<Library>) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::open(d.path().join("lib").to_string_lossy().into(), d.path().join("cache").to_string_lossy().into(), "test".into()).unwrap();
    (d, l)
}

fn preprint() -> PaperMeta {
    PaperMeta {
        title: "Iron rims in chronic lesions".into(),
        authors: vec!["Ada Lee".into(), "Per Wu".into()],
        date: "2023-02".into(),
        journal: "bioRxiv".into(),
        doi: "10.1101/2023.02.01.123456".into(),
        work_type: "posted-content".into(),
        ..Default::default()
    }
}

fn published() -> PaperMeta {
    PaperMeta {
        title: "Iron rims in chronic multiple sclerosis lesions".into(),
        authors: vec!["Ada Lee".into(), "Per Wu".into(), "Kim Ng".into()],
        date: "2024-05".into(),
        journal: "Nature".into(),
        doi: "10.1038/s41586-024-00001-1".into(),
        work_type: "journal-article".into(),
        ..Default::default()
    }
}

fn q(id: &str, snap: Option<PaperMeta>, decision: &str) -> SourceQuery {
    SourceQuery { doc_id: id.into(), snapshot: snap, decision: decision.into() }
}

#[test]
fn a_switched_preprint_is_a_version_change_until_the_writer_decides() {
    let (_d, l) = library();
    let id = l.add_paper(preprint(), None, None, None).unwrap().id;
    // before the switch: the snapshot is the library's paper
    let s = l.resolve_document_source(id.clone(), Some(preprint()), String::new());
    assert_eq!((s.state, s.how.as_str(), s.target.as_deref(), s.evidence_version.as_str()), (SourceState::Resolved, "id", Some(id.as_str()), "preprint"));
    assert!(!s.flagged() && s.changed.is_empty());

    l.switch_to(&id, published()).unwrap();
    // the same id, the published details: the document still cites the preprint
    let s = l.resolve_document_source(id.clone(), Some(preprint()), String::new());
    assert_eq!((s.state, s.how.as_str()), (SourceState::VersionChanged, "switched"));
    assert_eq!(s.library_id(), None, "nothing formatted or checked from the library's paper");
    assert_eq!(s.changed, vec!["title", "authors", "year", "journal", "doi"]);
    assert_eq!(s.evidence_version, "unknown", "the reading view may still be the preprint's");
    assert!(s.switched_at > 0 && s.flagged());
    // kept: the document's copy; updated: the library's paper
    let s = l.resolve_document_source(id.clone(), Some(preprint()), "keep".into());
    assert_eq!((s.state, s.how.as_str(), s.target.as_deref()), (SourceState::FromDocument, "kept", Some(id.as_str())));
    let s = l.resolve_document_source(id.clone(), Some(preprint()), "update".into());
    assert_eq!((s.state, s.library_id()), (SourceState::Resolved, Some(id.as_str())));
    // a document whose snapshot is already the published version (rewritten after the switch): resolved, softly flagged
    let s = l.resolve_document_source(id.clone(), Some(published()), String::new());
    assert_eq!((s.state, s.how.as_str(), s.flagged()), (SourceState::Resolved, "switched", true));
    // without a snapshot there is nothing to compare: the library's paper
    let s = l.resolve_document_source(id.clone(), None, String::new());
    assert_eq!((s.state, s.how.as_str()), (SourceState::Resolved, "id"));
}

#[test]
fn edited_records_and_corrections() {
    let (_d, l) = library();
    let id = l.add_paper(published(), None, None, None).unwrap().id;
    // a corrected title or journal with the same DOI flows through
    let mut old = published();
    old.title = "Iron rims in chronic multiple-sclerosis lesions.".into();
    old.journal = "nature".into();
    let s = l.resolve_document_source(id.clone(), Some(old), String::new());
    assert_eq!((s.state, s.how.as_str()), (SourceState::Resolved, "id"));
    // a snapshot without a DOI: the DOI added since is a correction
    let mut no_doi = published();
    no_doi.doi.clear();
    assert_eq!(l.resolve_document_source(id.clone(), Some(no_doi), String::new()).state, SourceState::Resolved);
    // another DOI under the same id: the record was edited
    let mut other = published();
    other.doi = "10.1038/s41586-019-99999-9".into();
    let s = l.resolve_document_source(id.clone(), Some(other.clone()), String::new());
    assert_eq!((s.state, s.how.as_str(), s.candidates.clone()), (SourceState::IdentityChanged, "edited", vec![id.clone()]));
    assert_eq!(l.resolve_document_source(id.clone(), Some(other), "keep".into()).state, SourceState::FromDocument);
    // a preprint snapshot whose record became a published paper without a switch (edited by hand)
    let s = l.resolve_document_source(id.clone(), Some(PaperMeta { doi: String::new(), ..preprint() }), String::new());
    assert_eq!((s.state, s.how.as_str()), (SourceState::VersionChanged, "published"));
}

#[test]
fn other_ids_are_found_again_only_by_identifiers_that_agree() {
    let (_d, l) = library();
    let a = l.add_paper(published(), None, None, None).unwrap().id;
    let mut with_pmid = PaperMeta { title: "Another paper on lesions".into(), authors: vec!["Kim Ng".into()], date: "2020".into(), ..Default::default() };
    with_pmid.pmid = "31234567".into();
    let b = l.add_paper(with_pmid, None, None, None).unwrap().id;
    // by DOI, under the document's id: the library's paper
    let s = l.resolve_document_source("doc-1".into(), Some(PaperMeta { title: "whatever".into(), doi: published().doi.to_uppercase(), ..Default::default() }), String::new());
    assert_eq!((s.state, s.how.as_str(), s.library_id()), (SourceState::Resolved, "doi", Some(a.as_str())));
    // the DOI says one paper, the PubMed id another: not chosen
    let s = l.resolve_document_source("doc-2".into(), Some(PaperMeta { title: "x".into(), doi: published().doi, pmid: "31234567".into(), ..Default::default() }), String::new());
    assert_eq!(s.state, SourceState::Ambiguous);
    assert_eq!(s.candidates.len(), 2);
    assert!(s.candidates.contains(&a) && s.candidates.contains(&b));
    // a title alone: candidates, never an automatic remap
    let s = l.resolve_document_source("doc-3".into(), Some(PaperMeta { title: "Iron Rims in Chronic Multiple Sclerosis Lesions".into(), ..Default::default() }), String::new());
    assert_eq!((s.state, s.how.as_str(), s.candidates.clone(), s.library_id()), (SourceState::Ambiguous, "title", vec![a.clone()], None));
    // the writer's choice
    let s = l.resolve_document_source("doc-3".into(), Some(PaperMeta { title: "Iron Rims in Chronic Multiple Sclerosis Lesions".into(), ..Default::default() }), format!("use:{a}"));
    assert_eq!((s.state, s.how.as_str(), s.library_id()), (SourceState::Resolved, "decision", Some(a.as_str())));
    let s = l.resolve_document_source("doc-3".into(), Some(PaperMeta { title: "Iron Rims in Chronic Multiple Sclerosis Lesions".into(), ..Default::default() }), "keep".into());
    assert_eq!((s.state, s.how.as_str()), (SourceState::FromDocument, "kept"));
    // a title whose DOI conflicts: another paper, the document's own
    let s = l.resolve_document_source("doc-4".into(), Some(PaperMeta { title: published().title, doi: "10.9999/other".into(), ..Default::default() }), String::new());
    assert_eq!((s.state, s.how.as_str(), s.flagged()), (SourceState::FromDocument, "", false));
    // nothing to go on
    assert_eq!(l.resolve_document_source("doc-5".into(), None, String::new()).state, SourceState::Missing);
}

#[test]
fn a_preprint_cited_under_another_id_whose_library_paper_was_switched() {
    let (_d, l) = library();
    let id = l.add_paper(preprint(), None, None, None).unwrap().id;
    l.switch_to(&id, published()).unwrap();
    // a co-author's document cites the preprint under their library's id
    let s = l.resolve_document_source("theirs".into(), Some(preprint()), String::new());
    assert_eq!((s.state, s.target.as_deref(), s.library_id()), (SourceState::VersionChanged, Some(id.as_str()), None));
    let s = l.resolve_document_source("theirs".into(), Some(preprint()), "update".into());
    assert_eq!(s.library_id(), Some(id.as_str()));
}

#[test]
fn the_bibliography_keeps_the_documents_version_until_decided() {
    let (_d, l) = library();
    let id = l.add_paper(preprint(), None, None, None).unwrap().id;
    l.switch_to(&id, published()).unwrap();
    let snap = meta_json(&preprint());
    let body = json!({"style": "apa", "ids": [id, "gone"], "papers": {id.clone(): snap}}).to_string();
    let (st, v) = l.cite_bibliography_answer(&body);
    assert_eq!(st, 200, "{v}");
    let e = &v["entries"][0];
    assert_eq!(e["fromDocument"], json!(true));
    assert!(e["entry"].as_str().unwrap().contains("bioRxiv"), "the preprint, as cited: {e}");
    assert_eq!(e["meta"]["doi"], json!(preprint().doi), "the snapshot stays the document's");
    assert_eq!(e["source"]["state"], json!("version_changed"));
    assert_eq!(e["source"]["current"]["meta"]["journal"], json!("Nature"));
    assert_eq!(e["source"]["changed"][0], json!("title"));
    assert_eq!(v["entries"][1]["missing"], json!(true));
    // Cite Published Version
    let body = json!({"style": "apa", "ids": [id], "papers": {id.clone(): snap}, "decisions": {id.clone(): "update"}}).to_string();
    let e = l.cite_bibliography_answer(&body).1["entries"][0].clone();
    assert!(e["entry"].as_str().unwrap().contains("Nature") && e.get("fromDocument").is_none() && e.get("source").is_none(), "{e}");
    // Keep Cited Preprint: the copy, marked as kept
    let body = json!({"style": "apa", "ids": [id], "papers": {id.clone(): snap}, "decisions": {id.clone(): "keep"}}).to_string();
    let e = l.cite_bibliography_answer(&body).1["entries"][0].clone();
    assert!(e["entry"].as_str().unwrap().contains("bioRxiv"));
    assert_eq!((e["fromDocument"].clone(), e["source"]["state"].clone()), (json!(true), json!("from_document")));
    // errors
    assert_eq!(l.cite_bibliography_answer(r#"{"style": "nope", "ids": []}"#).0, 400);
    assert_eq!(l.cite_render_answer("", r#"{"style": 1}"#).0, 400);
}

#[test]
fn meta_round_trip() {
    let m = preprint();
    let back = meta_from_json(meta_json(&m).as_object().unwrap()).unwrap();
    assert_eq!((back.title, back.doi, back.work_type, back.date), (m.title, m.doi, m.work_type, m.date));
    assert!(meta_from_json(json!({"journal": "x"}).as_object().unwrap()).is_none());
}
