//! The writing tools on small fixture libraries: a draft's bibliography and its citation keys, a
//! revision's cited claims, a handout's quotations, a reading list and an import plan.

use super::bibsync::cited_keys;
use super::claimdiff::read_version;
use super::manuscript::Format;
use super::references::{plan_import, ListItem};
use crate::checks::{EditorialNotice, PaperUpdates, PublishedVersion};
use crate::model::*;
use crate::store::OpKind;
use crate::Library;
use std::cell::Cell;
use std::sync::Arc;

fn lib() -> (tempfile::TempDir, Arc<Library>) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::open(d.path().join("lib").display().to_string(), d.path().join("cache").display().to_string(), "test".into()).unwrap();
    (d, l)
}

fn meta(title: &str, authors: &[&str], date: &str, doi: &str) -> PaperMeta {
    PaperMeta { title: title.into(), authors: authors.iter().map(|a| a.to_string()).collect(), date: date.into(), doi: doi.into(), journal: "Brain".into(), ..Default::default() }
}

fn key(l: &Library, id: &str) -> String {
    l.cite_keys(vec![id.to_string()]).pop().unwrap()
}

fn set_updates(l: &Library, id: &str, u: PaperUpdates) {
    l.op(OpKind::SetUpdates { paper: id.to_string(), updates: u }).unwrap();
}

#[test]
fn keys_cited_in_latex_and_markdown() {
    assert_eq!(cited_keys("Rims grow \\citep{smith2019, lee2020}. Again \\cite{Smith2019}.", None), ["smith2019", "lee2020"]);
    assert_eq!(cited_keys("# Intro\n\nRims grow [@smith2019; @lee2020, p. 4].\n", Some(Format::Markdown)), ["smith2019", "lee2020"]);
}

#[test]
fn bibliography_for_the_cited_keys() {
    let (_d, l) = lib();
    let a = l.add_paper(meta("Deep learning of spinal circuits in mice", &["John Smith", "Ann Lee"], "2019", "10.1000/a"), None, None, None).unwrap();
    let b = l.add_paper(meta("Iron rims predict progression", &["Kim Lee"], "2020", "10.1000/b"), None, None, None).unwrap();
    l.set_tag(a.id.clone(), "weak methods".into(), true).unwrap();
    set_updates(&l, &b.id, PaperUpdates { notices: vec![EditorialNotice { kind: "retraction".into(), label: "Retraction".into(), doi: "10.1000/r".into(), date: "2023-01-02".into(), source: "publisher".into() }], ..Default::default() });
    let (ka, kb) = (key(&l, &a.id), key(&l, &b.id));
    let bib = format!(
        "@article{{{ka}, title={{Deep learning of spinal circuits in mice}}, author={{Smith, John and Lee, Ann}}, year={{2018}}, doi={{10.1000/a}}}}\n\
         @article{{jones2021, title={{A paper only in the project}}, author={{Jones, Pat}}, year={{2021}}}}\n\
         @article{{unused2000, title={{Not cited any more}}, year={{2000}}}}\n"
    );
    let keys: Vec<String> = vec![ka.clone(), kb.clone(), "jones2021".into(), "smith2019".into(), "nobody1999".into()];
    let s = l.sync_bibliography(&keys, &bib, false);
    assert_eq!(s.from_library, [ka.clone(), kb.clone()]);
    assert_eq!(s.kept_from_file, ["jones2021"]);
    assert!(s.bibliography.contains(&format!("{{{ka},")) && s.bibliography.contains(&format!("{{{kb},")), "{}", s.bibliography);
    assert!(s.bibliography.contains("@article{jones2021"), "the project's own entry is kept: {}", s.bibliography);
    assert!(!s.bibliography.contains("unused2000") && !s.bibliography.contains("weak methods"), "{}", s.bibliography);
    assert_eq!(s.unused, ["unused2000"]);
    assert!(s.changed.iter().any(|c| c.key == ka && c.field == "year" && c.in_file == "2018" && c.in_library == "2019"), "{:?}", s.changed);
    assert!(!s.changed.iter().any(|c| c.field == "title" || c.field == "author"), "{:?}", s.changed);
    assert_eq!(s.retracted.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), [kb.as_str()]);
    let missing: Vec<&str> = s.missing.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(missing, ["jones2021", "smith2019", "nobody1999"]);
    // a key spelling the author and year: the library's paper as a candidate, not used
    let smith = s.missing.iter().find(|m| m.key == "smith2019").unwrap();
    if !ka.eq_ignore_ascii_case("smith2019") {
        assert!(smith.candidates.iter().any(|c| c.paper.id == a.id), "{:?}", smith.candidates);
    }
    assert!(s.missing.iter().find(|m| m.key == "nobody1999").unwrap().candidates.is_empty());
    // CSL-JSON: the library's items and the project's own, ids the keys
    let c = l.sync_bibliography(&keys, &bib, true);
    let items: Vec<serde_json::Value> = serde_json::from_str(&c.bibliography).unwrap();
    let ids: Vec<&str> = items.iter().filter_map(|i| i["id"].as_str()).collect();
    assert_eq!(ids, [ka.as_str(), kb.as_str(), "jones2021"]);
    assert!(!c.bibliography.contains("weak methods"));
}

#[test]
fn which_paper_each_key_means() {
    let (_d, l) = lib();
    let a = l.add_paper(meta("Deep learning of spinal circuits in mice", &["John Smith"], "2019", "10.1000/a"), None, None, None).unwrap();
    let c = l.add_paper(meta("Microglia in old lesions", &["Eva Berg"], "2021", "10.1000/c"), None, None, None).unwrap();
    let (ka, kc) = (key(&l, &a.id), key(&l, &c.id));
    let bib = format!(
        "@article{{{ka}, title={{Something else entirely}}, doi={{10.9999/other}}}}\n\
         @article{{{kc}, title={{Microglia in old lesions}}, doi={{10.1000/c}}}}\n\
         @article{{alias2021, title={{Microglia in old lesions}}, doi={{10.1000/C}}}}\n\
         @article{{ghost2019, title={{Deep learning of spinal circuits in mice}}, doi={{10.1000/a}}}}\n\
         @article{{dupkey, title={{One}}}}\n@article{{dupkey, title={{Two}}}}\n"
    );
    let keys: Vec<String> = [ka.as_str(), kc.as_str(), "alias2021", "ghost2019", "dupkey", "nowhere2000"].iter().map(|s| s.to_string()).collect();
    let r = l.audit_cite_keys(&keys, &bib);
    assert_eq!(r.matched.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), [kc.as_str()]);
    assert_eq!(r.matched[0].by, "citation key and DOI");
    // the library's key, another DOI in the .bib: both shown, not resolved
    assert_eq!(r.conflicts.len(), 1);
    assert_eq!((r.conflicts[0].key.as_str(), r.conflicts[0].library.id.as_str(), r.conflicts[0].file.doi.as_str()), (ka.as_str(), a.id.as_str(), "10.9999/other"));
    let ghost = r.missing.iter().find(|m| m.key == "ghost2019").unwrap();
    assert_eq!(ghost.in_library_as.as_ref().map(|p| p.id.as_str()), Some(a.id.as_str()));
    assert!(r.missing.iter().any(|m| m.key == "nowhere2000" && m.file.is_none()));
    assert!(r.duplicates.iter().any(|d| d.keys == ["dupkey"]), "{:?}", r.duplicates);
    assert!(r.duplicates.iter().any(|d| d.keys == [kc.clone(), "alias2021".to_string()]), "{:?}", r.duplicates);
    // no keys: every key of the .bib
    assert_eq!(l.audit_cite_keys(&[], &bib).matched.len() + l.audit_cite_keys(&[], &bib).conflicts.len() + l.audit_cite_keys(&[], &bib).missing.len(), 5);
}

#[test]
fn a_revisions_cited_claims() {
    let (_d, l) = lib();
    let before = "# Results\n\nRim lesions are associated with disability [@k1].\n\nIron is high in old lesions [@k2].\n\nSmoking may increase the risk by 42% [@k3].\n\nNothing changes here at all [@k4].\n";
    let after = "# Results\n\nRim lesions caused disability [@k1].\n\nIron is high in old lesions.\n\nSmoking may increase the risk by 24% [@k3].\n\nNothing changes here at all [@k4].\n\nAge matters for every lesion we saw [@k2].\n";
    let d = l.diff_cited_claims(before, after, None, "");
    assert_eq!(d.format, "markdown");
    assert_eq!(d.unchanged, 1);
    let rim = d.changed.iter().find(|c| c.before.sentence.starts_with("Rim")).expect("rim changed");
    assert!(rim.flags.iter().any(|f| f == "causal wording added: caused"), "{:?}", rim.flags);
    assert!(rim.flags.iter().any(|f| f.starts_with("hedge removed: associated")), "{:?}", rim.flags);
    assert_eq!(rim.edits.len(), 1, "{:?}", rim.edits);
    assert_eq!((rim.edits[0].before.as_str(), rim.edits[0].after.as_str()), ("are associated with", "caused"));
    let smoking = d.changed.iter().find(|c| c.before.sentence.starts_with("Smoking")).unwrap();
    assert!(smoking.flags.iter().any(|f| f == "numbers changed: 42% → 24%"), "{:?}", smoking.flags);
    assert_eq!(d.removed.len(), 1, "the iron sentence no longer cites: {:?}", d.removed);
    assert_eq!(d.added.len(), 1);
    let moved: Vec<_> = d.citation_changes.iter().filter(|c| c.change == "moved").collect();
    assert_eq!(moved.len(), 1, "{:?}", d.citation_changes);
    assert_eq!(moved[0].work.cited_as, "k2");
    assert!(moved[0].to.as_ref().unwrap().sentence.starts_with("Age matters"));
    // a key renamed for the same paper (found by the .bib's DOI) is the same citation
    let a = l.add_paper(meta("Rim lesions predict disability progression", &["Anna Kukanja"], "2024", "10.1000/rim"), None, None, None).unwrap();
    let ka = key(&l, &a.id);
    let bib = "@article{old2024, title={Rim lesions predict disability progression}, doi={10.1000/rim}}";
    let d = l.diff_cited_claims("Rim lesions predict disability \\cite{old2024}.\n", &format!("Rim lesions predict disability \\cite{{{ka}}}.\n"), None, bib);
    assert_eq!((d.format.as_str(), d.unchanged, d.changed.len(), d.citation_changes.len()), ("latex", 1, 0, 0), "{d:?}");
    // a Word file's paragraphs read as plain text
    assert_eq!(read_version("One. Two.", Format::Docx).format, Format::Plain);
}

#[test]
fn a_handouts_quotations() {
    let (_d, l) = lib();
    let a = l.add_paper(meta("Spinal circuits", &["John Smith"], "2019", "10.1000/a"), None, None, Some("Spinal circuits recover after injury in mice within weeks.\n".into())).unwrap();
    let b = l.add_paper(meta("Iron rims", &["Kim Lee"], "2020", "10.1000/b"), None, None, Some("Iron rims predict progression over five years.\n".into())).unwrap();
    let ha = l.add_highlight(a.id.clone(), "Spinal circuits recover after injury in mice".into(), None, "yellow".into(), "I think this needs a bigger cohort to hold".into()).unwrap();
    let hb = l.add_highlight(b.id.clone(), "Iron rims predict progression over five years".into(), None, "yellow".into(), String::new()).unwrap();
    let link = |id: &str| format!("[Smith 2019](lunta://open?id={id})");
    let md = format!(
        "# Journal club\n\n\
         - “Spinal circuits recover after injury in mice” ({})\n\
         - “Iron rims predict progression over five years” ({})\n\
         - “Spinal circuits recovered after injury in mice” ({})\n\
         - “I think this needs a bigger cohort to hold” ({})\n\
         - “Iron rims predict progression over five years”\n\
         - “Words nobody ever highlighted anywhere” ({})\n\n\
         In short, I think this needs a bigger cohort to hold.\n\n\
         - “Iron rims predict progression over five years” ([Lee 2020](lunta://open?id={}&highlight={}))\n",
        link(&a.id), link(&a.id), link(&a.id), link(&a.id), link(&a.id), b.id, ha.id
    );
    let r = l.audit_handout(&md, &[]);
    assert_eq!(r.quotes_checked, 7, "{r:?}");
    assert_eq!(r.verified.iter().map(|v| v.highlight_id.as_str()).collect::<Vec<_>>(), [ha.id.as_str()], "{r:?}");
    let wrong: Vec<&str> = r.wrong_sources.iter().map(|w| w.highlight_id.as_str()).collect();
    assert_eq!(wrong, [hb.id.as_str(), hb.id.as_str()], "credited to A, and linked to A's highlight: {:?}", r.wrong_sources);
    assert_eq!(r.altered_quotes.len(), 1, "{:?}", r.altered_quotes);
    assert_eq!(r.altered_quotes[0].highlight_text, "Spinal circuits recover after injury in mice");
    assert!(r.unmarked_notes.iter().any(|n| n.how == "quoted" && n.highlight_id == ha.id), "{:?}", r.unmarked_notes);
    assert!(r.unmarked_notes.iter().any(|n| n.how == "unmarked" && n.highlight_id == ha.id), "{:?}", r.unmarked_notes);
    assert_eq!(r.missing_sources.len(), 1);
    assert_eq!(r.missing_sources[0].paper_id.as_deref(), Some(b.id.as_str()), "the paper to credit: {:?}", r.missing_sources);
    assert_eq!(r.not_in_highlights.len(), 1);
    // marked as a note, the note is fine
    let ok = l.audit_handout("- *Note:* I think this needs a bigger cohort to hold\n", &[]);
    assert!(ok.unmarked_notes.is_empty(), "{ok:?}");
    // only some highlights allowed
    let r = l.audit_handout(&format!("- “Iron rims predict progression over five years” ([Lee 2020](lunta://open?id={}))\n", b.id), &[ha.id.clone(), "nope".into()]);
    assert_eq!((r.not_in_highlights.len(), r.highlights_compared), (1, 1));
    assert_eq!(r.unknown_highlight_ids, ["nope"]);
}

#[test]
fn a_reading_list_against_the_library() {
    let (_d, l) = lib();
    let a = l.add_paper(PaperMeta { pmid: "31112222".into(), ..meta("Spinal circuits", &["John Smith"], "2019", "10.1000/a") }, None, None, None).unwrap();
    let c = l.add_paper(meta("Microglia in old lesions", &["Eva Berg"], "2021", "10.1000/c"), None, None, None).unwrap();
    let pre = l.add_paper(meta("A preprint of iron rims", &["Kim Lee"], "2020", "10.1101/2020.01.01.000001"), None, None, None).unwrap();
    set_updates(&l, &pre.id, PaperUpdates { published: Some(PublishedVersion { doi: "10.1000/pub".into(), ..Default::default() }), ..Default::default() });
    let d1 = l.add_paper(meta("Duplicated once", &["Ann Dup"], "2018", "10.1000/dup"), None, None, None).unwrap();
    // adding merges a DOI the library has: a duplicate made by editing one's details
    let d2 = l.add_paper(meta("Duplicated once (copy)", &["Ann Dup"], "2018", "10.1000/dup2"), None, None, None).unwrap();
    l.update_meta(d2.id.clone(), meta("Duplicated once (copy)", &["Ann Dup"], "2018", "10.1000/dup")).unwrap();
    let _other = l.add_paper(meta("A private side project nobody listed", &["Me"], "2022", "10.1000/private"), None, None, None).unwrap();
    let course = l.create_collection("Course".into(), None).unwrap();
    l.set_membership(course.id.clone(), a.id.clone(), true).unwrap();
    let items: Vec<ListItem> = ["https://doi.org/10.1000/A", "PMID: 31112222", "10.1000/pub", "10.1000/dup", "10.1000/none", "10.1000/c"].iter().map(|s| ListItem::parse(s)).collect();
    assert_eq!(items[1].pmid, "31112222");
    let r = l.reconcile_reading_list(&items, None);
    assert_eq!(r.present.iter().map(|p| p.paper.id.as_str()).collect::<Vec<_>>(), [a.id.as_str(), a.id.as_str(), c.id.as_str()]);
    assert_eq!(r.alternate_versions.len(), 1);
    assert_eq!((r.alternate_versions[0].paper.id.as_str(), r.alternate_versions[0].relation.as_str()), (pre.id.as_str(), "preprint of the assigned paper"));
    assert_eq!(r.ambiguous.len(), 1);
    let mut amb: Vec<&str> = r.ambiguous[0].papers.iter().map(|p| p.id.as_str()).collect();
    amb.sort();
    let mut want = vec![d1.id.as_str(), d2.id.as_str()];
    want.sort();
    assert_eq!(amb, want);
    assert_eq!(r.missing.iter().map(|m| m.input.as_str()).collect::<Vec<_>>(), ["10.1000/none"]);
    // never anything not on the list
    let all = serde_json::to_string(&r).unwrap();
    assert!(!all.contains("private side project") && !all.contains("10.1000/private"), "{all}");
    // against a collection
    let r = l.reconcile_reading_list(&items, Some(&course));
    assert_eq!(r.present.len(), 2);
    assert_eq!(r.not_in_collection.iter().map(|p| p.paper.id.as_str()).collect::<Vec<_>>(), [c.id.as_str()]);
    assert_eq!(r.alternate_versions[0].in_collection, Some(false));
}

#[test]
fn import_plan_looks_in_the_library_first() {
    let (_d, l) = lib();
    let a = l.add_paper(meta("Deep learning of spinal circuits in mice", &["John Smith"], "2019", "10.1000/a"), None, None, None).unwrap();
    let asked = Cell::new(0);
    let lookup = |t: &str| -> std::result::Result<Option<PaperMeta>, String> {
        asked.set(asked.get() + 1);
        Ok(t.contains("Findable").then(|| meta("Findable on Crossref", &["Pat Found"], "2015", "10.1000/found")))
    };
    let bib = "@article{x, title={Deep learning of spinal circuits in mice}, doi={10.1000/a}}\n\
               @article{y, title={A new paper for the review}, author={Lee, Kim}, year={2022}, doi={10.1000/new}}\n\
               @article{z, title={A new paper for the review (again)}, doi={10.1000/NEW}}\n";
    let p = plan_import(&l, bib, 0, 50, &lookup);
    assert_eq!((p.total, p.already_in_library.len(), p.would_add.len(), p.duplicates_merged.len(), p.looked_up), (3, 1, 1, 1, 0), "{p:?}");
    assert_eq!(p.already_in_library[0].paper.id, a.id);
    assert_eq!((p.would_add[0].doi.as_str(), p.would_add[0].found_by.as_str()), ("10.1000/new", "the file's details"));
    assert_eq!(asked.get(), 0, "BibTeX entries aren't looked up");
    let pasted = "1. Smith J. Deep learning of spinal circuits in mice. Brain 2019;3:1-9.\n\
                  2. Found P. Findable on Crossref. Nature 2015.\n\
                  3. Nobody A. Something not there at all here. 2001.\n";
    let p = plan_import(&l, pasted, 0, 50, &lookup);
    assert_eq!((p.already_in_library.len(), p.would_add.len(), p.not_found.len(), p.looked_up), (1, 1, 1, 2), "{p:?}");
    assert_eq!(p.would_add[0].found_by, "Crossref");
    assert_eq!(asked.get(), 2, "the reference in the library isn't sent anywhere");
    // a page of the list
    let p = plan_import(&l, pasted, 0, 2, &lookup);
    assert_eq!((p.next_offset, p.already_in_library.len() + p.would_add.len() + p.not_found.len()), (Some(2), 2));
    // nothing was added
    assert_eq!(l.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
}

#[test]
fn reading_list_items() {
    let it = ListItem::parse("arXiv:2301.01234v2");
    assert_eq!(it.arxiv, "2301.01234");
    assert_eq!(ListItem::parse("PMC1234567").pmcid, "PMC1234567");
    assert_eq!(ListItem::parse("12345678").pmid, "12345678");
    let r = ListItem::parse("Smith J. Deep learning of spinal circuits in mice. Brain 2019.");
    assert!(r.doi.is_empty() && r.pmid.is_empty() && r.arxiv.is_empty());
    assert_eq!(ListItem::from_fields("https://doi.org/10.1000/X", "", "", "", "", "").doi, "10.1000/x");
}
