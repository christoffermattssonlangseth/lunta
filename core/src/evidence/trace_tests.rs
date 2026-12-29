//! `cited_references` and the walk it reads the reading view with (`highlight::dom_walk`).

use super::*;
use crate::highlight::dom_walk;
use std::sync::Arc;

/// An EPUB like the converter's: one XHTML file per chapter (body markup given).
fn epub(chapters: &[&str]) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut add = |name: &str, data: &str| {
        zw.start_file(name, o).unwrap();
        zw.write_all(data.as_bytes()).unwrap();
    };
    add("mimetype", "application/epub+zip");
    add("META-INF/container.xml", r#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="EPUB/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#);
    let items: String = (0..chapters.len()).map(|i| format!(r#"<item id="c{i}" href="text/ch{i}.xhtml" media-type="application/xhtml+xml"/>"#)).collect();
    let spine: String = (0..chapters.len()).map(|i| format!(r#"<itemref idref="c{i}"/>"#)).collect();
    add("EPUB/content.opf", &format!("<package><manifest>{items}</manifest><spine>{spine}</spine></package>"));
    for (i, body) in chapters.iter().enumerate() {
        add(
            &format!("EPUB/text/ch{i}.xhtml"),
            &format!("<?xml version=\"1.0\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body>\n{body}\n</body></html>"),
        );
    }
    drop(add);
    zw.finish().unwrap().into_inner()
}

fn meta(title: &str, authors: &[&str], date: &str, doi: &str) -> PaperMeta {
    PaperMeta { title: title.into(), authors: authors.iter().map(|a| a.to_string()).collect(), date: date.into(), doi: doi.into(), journal: "Brain".into(), ..Default::default() }
}

fn open(root: &std::path::Path, device: &str) -> Arc<Library> {
    Library::open(root.join("lib").display().to_string(), root.join(format!("cache-{device}")).display().to_string(), device.into()).unwrap()
}

const REVIEW: &[&str] = &[
    r##"<section><h1>Introduction</h1>
       <p>Lesion load relates weakly to disability.<sup><a href="#r1">1</a></sup> Rim lesions are linked to faster disability progression.<sup><a href="#r2">2</a></sup> Slowly expanding lesions grow in older patients [<a href="#r3">3</a>–<a href="#r5">5</a>].</p>
       <p>Iron is held in microglia at the rim (<a href="#r6">6, 7</a>). Serum neurofilament rises before relapses.</p>
       <p>Serum neurofilament rises before relapses.</p>
       <figure id="f1"><figcaption>Figure 1. Lesions <a href="#f1">(see)</a>.</figcaption></figure></section>"##,
    r##"<section><h1>References</h1><ol class="refs">
       <li id="r1">Benkert P, et al. Serum neurofilament light chain. Lancet Neurol. 2022.</li>
       <li><span id="r2"></span>Kukanja A, Lee B. Iron rim lesions predict disability progression in multiple sclerosis. Brain. 2024. <a href="https://doi.org/10.1234/rim.2024">doi:10.1234/rim.2024</a></li>
       <li id="r3">Elliott C, et al. Slowly expanding lesions in multiple sclerosis. Brain. 2019. doi:10.1234/sel.2019</li>
       <li id="r4">Calvi A, Tur C. Slowly expanding lesions relate to persisting black holes. Mult Scler. 2022.</li>
       <li id="r5">Preziosa P, Pagani E. Slowly expanding lesions predict progression. Neurology. 2022.</li>
       <li id="r6">Dal-Bianco A, Grabner G. Iron rims in multiple sclerosis lesions. Acta Neuropathol. 2017.</li>
       <li id="r7">Absinta M, Sati P. Iron at the edge of chronic lesions. JCI. 2016. OpenUrl CrossRef PubMed</li>
       </ol></section>"##,
];

/// A review (reading view with links) and some of the papers it cites.
fn library() -> (tempfile::TempDir, Arc<Library>, String, String, String) {
    let d = tempfile::tempdir().unwrap();
    let l = open(d.path(), "mac");
    let review = l.add_paper(meta("Chronic active lesions: a review", &["Dan Ortiz"], "2025", "10.1234/review.2025"), None, Some(epub(REVIEW)), None).unwrap();
    let rim = l
        .add_paper(meta("Iron rim lesions predict disability progression in multiple sclerosis", &["Anna Kukanja", "Bo Lee"], "2024-03-01", "10.1234/rim.2024"), None, None, Some("Results\nPatients with four or more rim lesions progressed faster.\n".into()))
        .unwrap();
    // no DOI in the library: found by title, first author and year
    let sel = l.add_paper(meta("Slowly expanding lesions relate to persisting black holes", &["Alberto Calvi", "Carmen Tur"], "2022", ""), None, None, None).unwrap();
    (d, l, review.id, rim.id, sel.id)
}

#[test]
fn the_walk_keeps_dom_text_and_finds_links_and_entries() {
    let x = "<html><body class=\"c\"><p a=\"1>2\">A<!-- no --><b>B</b>&lt;&#x41;&unknown;</p><style>s{}</style><br/>C\
             <p>Seen <a href=\"#ref%2D1\">1</a> and <a href=\"#fig1\">Fig. 1</a>.</p><figure id=\"fig1\">F</figure>\
             <section><h2>References</h2><p id=\"ref-1\">Smith J. A paper. 2020.</p></section>\
             <ol class=\"refs\"><li>Lee K. <span id=\"ref-2\"></span>Another. 2021.</li><li id=\"ref-3\">Third. 2022.</li></ol></body></html>";
    let d = dom_walk(x, true);
    assert_eq!(d.text, crate::highlight::dom_text(x));
    assert!(d.text.starts_with("AB<A&unknown;C"), "{}", d.text);
    assert_eq!(d.links.iter().map(|l| (&d.text[l.start..l.end], l.target.as_str())).collect::<Vec<_>>(), vec![("1", "ref-1"), ("Fig. 1", "fig1")]);
    // the figure isn't a reference; the <p> under a References heading is, and an id inside an <li> is its <li>'s
    assert!(!d.ref_ids.contains_key("fig1"));
    let entry = |id: &str| d.ref_ids.get(id).map(|&i| (&d.text[d.refs[i].start..d.refs[i].end], d.refs[i].ordinal));
    assert_eq!(entry("ref-1"), Some(("Smith J. A paper. 2020.", 0)));
    assert_eq!(entry("ref-2"), Some(("Lee K. Another. 2021.", 0)));
    assert_eq!(entry("ref-3"), Some(("Third. 2022.", 1)));
    // blocks: the paragraph's text is between two edges
    let p = d.text.find("Seen").unwrap();
    assert!(d.blocks.contains(&p));
    assert!(dom_walk(x, false).links.is_empty());
}

#[test]
fn a_trailing_marker_the_selection_left_out() {
    let (_d, l, review, rim, _) = library();
    // the selection stops before the full stop and its superscript
    let r = l.cited_references(&review, "Rim lesions are linked to faster disability progression", None).unwrap();
    assert_eq!(r.text, "reading_view");
    assert_eq!(r.sentence, "Rim lesions are linked to faster disability progression.2");
    assert_eq!(r.markers.len(), 1, "{r:?}");
    let m = &r.markers[0];
    assert_eq!((m.text.as_str(), m.in_selection, m.resolved_by), ("2", false, "link"));
    assert_eq!(&r.sentence.chars().collect::<Vec<_>>()[m.start..m.end].iter().collect::<String>(), "2");
    assert_eq!(m.references.len(), 1);
    let x = &m.references[0];
    assert_eq!((x.number, x.library_id.as_deref(), x.matched_by.as_deref(), x.doi.as_deref()), (Some(2), Some(rim.as_str()), Some("DOI"), Some("10.1234/rim.2024")));
    assert_eq!(r.library.len(), 1);
    assert_eq!((r.library[0].id.as_str(), r.library[0].text), (rim.as_str(), "full_text"));
    assert!(r.missing.is_empty() && r.unresolved.is_empty());
    assert_eq!(r.reference_list, 7);
    // the citation of the sentence before isn't this one's
    assert!(!r.markers.iter().any(|m| m.text == "1"));
}

#[test]
fn a_range_of_links_and_a_grouped_link() {
    let (_d, l, review, _, sel) = library();
    let r = l.cited_references(&review, "Slowly expanding lesions grow in older patients", None).unwrap();
    assert_eq!(r.markers.len(), 1, "{r:?}");
    let m = &r.markers[0];
    assert_eq!(m.resolved_by, "link and number");
    assert_eq!(m.references.iter().map(|x| x.number.unwrap()).collect::<Vec<_>>(), vec![3, 4, 5]);
    assert_eq!(m.text, "3–5");
    // 4 is in the library without a DOI: by title, first author and year
    assert_eq!(m.references[1].library_id.as_deref(), Some(sel.as_str()));
    assert_eq!(m.references[1].matched_by.as_deref(), Some("title, first author and year"));
    // 3 and 5 aren't: one list to add, with the DOI where the entry has one
    assert_eq!(r.missing.iter().map(|x| (x.number, x.doi.clone())).collect::<Vec<_>>(), vec![(Some(3), Some("10.1234/sel.2019".into())), (Some(5), None)]);

    // one link for "6, 7" (JATS keeps only the first target): 7 by its number, its link labels gone
    let r = l.cited_references(&review, "Iron is held in microglia at the rim", None).unwrap();
    let m = &r.markers[0];
    assert_eq!((m.text.as_str(), m.in_selection), ("6, 7", false));
    assert_eq!(m.references.iter().map(|x| x.number.unwrap()).collect::<Vec<_>>(), vec![6, 7]);
    assert_eq!(m.references[1].entry, "Absinta M, Sati P. Iron at the edge of chronic lesions. JCI. 2016.");
    // a selection that holds the marker
    let r = l.cited_references(&review, "at the rim (6, 7).", None).unwrap();
    assert!(r.markers[0].in_selection);
    assert_eq!(r.sentence, "Iron is held in microglia at the rim (6, 7).");
}

#[test]
fn the_passage_must_be_one_place() {
    let (_d, l, review, _, _) = library();
    let e = l.cited_references(&review, "Serum neurofilament rises before relapses.", None).unwrap_err().to_string();
    assert!(e.contains("occurs 2 times"), "{e}");
    let r = l.cited_references(&review, "Serum neurofilament rises before relapses.", Some("at the rim (6, 7).")).unwrap();
    assert!(r.markers.is_empty(), "{r:?}");
    assert_eq!(r.sentence, "Serum neurofilament rises before relapses.");
    let e = l.cited_references(&review, "Rim lesions are linked … progression", None).unwrap_err().to_string();
    assert!(e.contains("contiguous"), "{e}");
    assert!(l.cited_references(&review, "not in this paper at all, anywhere", None).is_err());
    assert!(l.cited_references("nope", "Rim lesions are linked", None).is_err());
}

#[test]
fn full_text_numbers_and_author_year() {
    let d = tempfile::tempdir().unwrap();
    let l = open(d.path(), "mac");
    let ft = "Introduction\nLesion load relates weakly to disability [1]. Rim lesions are linked to faster progression [2, 3]. Other markers matter [3].\n\
              Microglia hold iron (Dal-Bianco et al., 2017; Absinta and Sati 2016). Nothing cited here.\n\
              References\n1. Benkert P, et al. Serum neurofilament light chain. Lancet Neurol. 2022.\n\
              2. Kukanja A, Lee B. Iron rim lesions predict disability progression in multiple sclerosis. Brain. 2024. doi:10.1234/rim.2024\n\
              3. Elliott C, et al. Slowly expanding lesions. Brain. 2019.\n\
              4. Dal-Bianco A, Grabner G. Iron rims in multiple sclerosis lesions. Acta Neuropathol. 2017.\n";
    let review = l.add_paper(meta("A review from a PDF", &["Dan Ortiz"], "2025", ""), None, None, Some(ft.into())).unwrap();
    let rim = l.add_paper(meta("Iron rim lesions predict disability progression in multiple sclerosis", &["Anna Kukanja"], "2024", "10.1234/rim.2024"), None, None, None).unwrap();
    // two papers fit entry 4: candidates, not a choice
    let a = l.add_paper(meta("Iron rims in multiple sclerosis lesions", &["Assunta Dal-Bianco"], "2017", ""), None, None, None).unwrap();
    let mut m2 = meta("Iron rims in multiple sclerosis lesions", &["Assunta Dal-Bianco"], "2017", "");
    m2.journal = "Another journal".into();
    let b = l.add_paper(m2, None, None, None).unwrap();
    let r = l.cited_references(&review.id, "Rim lesions are linked to faster progression", None).unwrap();
    assert_eq!(r.text, "full_text");
    assert!(!r.needs_download);
    assert_eq!(r.reference_list, 4);
    assert_eq!(r.markers.len(), 1, "{r:?}");
    let m = &r.markers[0];
    assert_eq!((m.text.as_str(), m.resolved_by, m.in_selection), ("[2, 3]", "number", false));
    assert_eq!(m.references[0].library_id.as_deref(), Some(rim.id.as_str()));
    assert_eq!(r.missing.len(), 1);

    let r = l.cited_references(&review.id, "Microglia hold iron", None).unwrap();
    assert_eq!(r.markers.len(), 1, "{r:?}");
    let m = &r.markers[0];
    assert_eq!(m.resolved_by, "author and year");
    assert_eq!(m.text, "(Dal-Bianco et al., 2017; Absinta and Sati 2016)");
    assert_eq!(m.references.len(), 1);
    let mut c = m.references[0].candidates.clone();
    c.sort();
    let mut want = vec![a.id.clone(), b.id.clone()];
    want.sort();
    assert_eq!(c, want);
    assert!(m.references[0].library_id.is_none());
    // Absinta isn't in the reference list
    assert_eq!(r.unresolved.len(), 1, "{r:?}");
    assert!(r.unresolved[0].marker.contains("Absinta"));
    // candidates aren't missing sources
    assert!(r.missing.is_empty());
}

#[test]
fn another_doi_is_a_candidate_not_a_match() {
    let (_d, l, review, _, _) = library();
    // entry 3 has doi:10.1234/sel.2019; this paper fits its title but has another DOI (a preprint?)
    let pre = l.add_paper(meta("Slowly expanding lesions in multiple sclerosis", &["Colm Elliott"], "2019", "10.1101/preprint.2019"), None, None, None).unwrap();
    let r = l.cited_references(&review, "Slowly expanding lesions grow in older patients", None).unwrap();
    let three = &r.markers[0].references[0];
    assert_eq!(three.library_id, None);
    assert_eq!(three.candidates, vec![pre.id.clone()]);
    assert!(three.matched_by.as_deref().unwrap().contains("another DOI"));
}

#[test]
fn papers_kept_away_from_ai_are_never_there() {
    let (d, mac, review, rim, _) = library();
    mac.set_keep_from_ai(rim.clone(), true).unwrap();
    let agent = Library::open_for_agent(d.path().join("lib").display().to_string(), d.path().join("cache-agent").display().to_string(), "agent-x".into()).unwrap();
    let r = agent.cited_references(&review, "Rim lesions are linked to faster disability progression", None).unwrap();
    let x = &r.markers[0].references[0];
    assert_eq!((x.library_id.clone(), x.candidates.len()), (None, 0));
    assert!(r.library.is_empty());
    assert_eq!(r.missing.len(), 1);
    // nor traced from
    mac.set_keep_from_ai(review.clone(), true).unwrap();
    let _ = agent.refresh();
    assert!(agent.cited_references(&review, "Rim lesions are linked", None).is_err());
}

#[test]
fn a_pdfs_reference_list_wrapped_over_lines() {
    let lines: Vec<String> = ["1. Benkert P, Meier S. Serum neurofilament", "light chain. Lancet Neurol. 2022.", "2. Kukanja A, Lee B. Iron rim lesions. Brain. 2024. 3. Elliott C. Slowly", "expanding lesions. Brain 2019; 12(3): 4–5."]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let e = numbered_entries(&lines);
    assert_eq!(e, vec!["1. Benkert P, Meier S. Serum neurofilament light chain. Lancet Neurol. 2022.", "2. Kukanja A, Lee B. Iron rim lesions. Brain. 2024.", "3. Elliott C. Slowly expanding lesions. Brain 2019; 12(3): 4–5."]);
    // one entry a line already: as it is
    let one: Vec<String> = e.clone();
    assert_eq!(numbered_entries(&one), e);
}
