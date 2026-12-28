//! The evidence tools on small fixture papers: sections and captions, quotes, a manuscript's
//! citations (Markdown, plain text with a numbered list, author–year, LaTeX, Word), and the
//! sentences that cite a paper.

use super::manuscript::{self, CiteRef, Format, Resolver, Support};
use super::quotes::{find_quote, QuoteStatus};
use super::*;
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
            &format!("<?xml version=\"1.0\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title><style>p {{ x: 1 }}</style></head><body>\n{body}\n</body></html>"),
        );
    }
    drop(add);
    zw.finish().unwrap().into_inner()
}

const RIM: &[&str] = &[
    r#"<section><h1 id="s1">Introduction</h1><p>Chronic active lesions in multiple sclerosis have a rim of iron-laden microglia.</p></section>"#,
    r#"<section><h1 id="s2">2. Materials and Methods</h1><p>We followed 120 patients for five years.</p>
       <section><h2 id="s3">2.1 Participants</h2><p>Patients were recruited at three centres between 2015 and 2018.</p></section>
       <section><h2 id="s4">2.2 Imaging</h2><p>Susceptibility-weighted images were read by two raters blinded to the clinical data.</p>
       <div class="table-wrap" id="t1"><p class="caption">Table 1. Baseline characteristics of the participants.</p><table><tr><th>Age</th><th>EDSS</th></tr><tr><td>41</td><td>2.5</td></tr></table></div></section></section>"#,
    r#"<section><h1 id="s5">Results</h1><p>Patients with four or more rim lesions had a 42% higher risk of disability progression, independent of age and lesion volume.</p>
       <figure id="f1"><img src="../images/f1.png" alt="Figure 1"/><figcaption>Figure 1. Rim lesions over five years.</figcaption></figure>
       <script>var x = "rim lesions";</script></section>"#,
    r#"<section class="references"><h1>References</h1><ol class="refs"><li>Absinta M, et al. Persistent 7-tesla phase rim predicts poor outcome. JAMA Neurol. 2019.</li></ol></section>"#,
];

/// fulltext.txt for a reading view, as the converter writes it (a line per block).
fn full_text(chapters: &[&str]) -> String {
    from_html(&chapters.join("\n")).text
}

fn lib() -> (tempfile::TempDir, Arc<Library>) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::open(d.path().join("lib").display().to_string(), d.path().join("cache").display().to_string(), "test".into()).unwrap();
    (d, l)
}

fn meta(title: &str, authors: &[&str], date: &str, doi: &str) -> PaperMeta {
    PaperMeta { title: title.into(), authors: authors.iter().map(|a| a.to_string()).collect(), date: date.into(), doi: doi.into(), journal: "Brain".into(), ..Default::default() }
}

/// The cited paper (a reading view), a paper citing it by number (a reading view), one citing it
/// by author and year (full text only), and one citing something else.
fn library() -> (tempfile::TempDir, Arc<Library>, [String; 4]) {
    let (d, l) = lib();
    let rim = l
        .add_paper(meta("Iron rim lesions predict disability progression in multiple sclerosis", &["Anna Kukanja", "Bo Lee"], "2024-03-01", "10.1234/rim.2024"), None, Some(epub(RIM)), Some(full_text(RIM)))
        .unwrap();
    let numbered_view: &[&str] = &[
        r#"<h1>Introduction</h1><p>Lesion load relates weakly to disability [1]. Rim lesions are linked to faster disability progression [2, 3]. Other markers matter too [3].</p><p>Serum neurofilament rises before relapses [1].</p>"#,
        r#"<h1>References</h1><ol class="refs"><li>Benkert P, et al. Serum neurofilament light chain. Lancet Neurol. 2022.</li><li>Kukanja A, Lee B. Iron rim lesions predict disability progression in multiple sclerosis. Brain. 2024. doi:10.1234/rim.2024</li><li>Elliott C, et al. Slowly expanding lesions. Brain. 2019.</li></ol>"#,
    ];
    let numbered = l
        .add_paper(meta("Paramagnetic rims as a biomarker", &["Cara Smith"], "2025", ""), None, Some(epub(numbered_view)), Some(full_text(numbered_view)))
        .unwrap();
    let author_year = l
        .add_paper(
            meta("A review of chronic active lesions", &["Dan Ortiz"], "2025", ""),
            None,
            None,
            Some(
                "Background\nIron rims mark chronic active lesions that expand slowly (Kukanja et al., 2024; Smith 2019).\nSmith (2019) described them first in a small cohort of patients with progressive disease.\n\
                 Discussion\nAs Kukanja et al. (2024) showed, rims predict progression over five years in a large cohort.\n\
                 References\nKukanja, A., Lee, B. (2024). Iron rim lesions predict disability progression in multiple sclerosis. Brain.\nSmith, C. (2019). Rims at 7 tesla. Ann Neurol.\n"
                    .into(),
            ),
        )
        .unwrap();
    let other = l
        .add_paper(
            meta("Neurofilament light in serum", &["Pascal Benkert"], "2022", ""),
            None,
            None,
            Some("Introduction\nKukanja and colleagues studied something else entirely in this unrelated paper (Kukanja 2018).\nReferences\nKukanja, A. (2018). Microglia in the retina of mice. Glia.\n".into()),
        )
        .unwrap();
    (d, l, [rim.id, numbered.id, author_year.id, other.id])
}

// ---------------------------------------------------------------- sections

#[test]
fn a_reading_view_in_sections_with_captions() {
    let html: String = RIM.join("\n");
    let t = from_html(&format!("<html><head><title>x</title></head><body>{html}</body></html>"));
    let titles: Vec<(&str, u32, &str)> = t.sections.iter().map(|s| (s.id.as_str(), s.level, s.title.as_str())).collect();
    assert_eq!(
        titles,
        [("s1", 1, "Introduction"), ("s2", 1, "2. Materials and Methods"), ("s3", 2, "2.1 Participants"), ("s4", 2, "2.2 Imaging"), ("s5", 1, "Results"), ("s6", 1, "References")]
    );
    assert_eq!(t.source, TextSource::ReadingView);
    assert_eq!(t.sections[3].tables, [Caption { label: "Table 1".into(), text: "Table 1. Baseline characteristics of the participants.".into() }]);
    assert_eq!(t.sections[4].figures, [Caption { label: "Figure 1".into(), text: "Figure 1. Rim lesions over five years.".into() }]);
    assert!(t.sections[3].lines.contains(&"Age | EDSS".to_string()), "{:?}", t.sections[3].lines);
    assert!(!t.text.contains("var x"), "script text isn't the paper's");
    assert_eq!(t.sections[1].words(), 7);
    assert!(t.has_reference_list() && t.sections[5].is_back_matter() && !t.sections[4].is_back_matter());

    // by id, or by title (numbering, case aside; then the title it starts with, then contains)
    assert_eq!(t.find("s5"), Some(4));
    assert_eq!(t.find("results"), Some(4));
    assert_eq!(t.find("Materials and methods"), Some(1));
    assert_eq!(t.find("Methods"), Some(1));
    assert_eq!(t.find("imaging"), Some(3));
    assert_eq!(t.find("Discussion"), None);
    // Methods with its subsections, or alone
    let m = t.section_text(1, true);
    assert!(m.starts_with("2. Materials and Methods\nWe followed 120 patients") && m.contains("### 2.1 Participants") && m.contains("blinded to the clinical data"), "{m}");
    assert!(!m.contains("42% higher"), "{m}");
    assert_eq!(t.section_text(1, false), "2. Materials and Methods\nWe followed 120 patients for five years.");
    // offsets land in their sections
    let at = t.text.find("42% higher").unwrap();
    assert_eq!(t.section_at(t.text[..at].chars().count()).unwrap().title, "Results");
}

#[test]
fn a_full_text_in_sections() {
    let t = from_plain("Abstract\nWe studied rims in a cohort of patients.\nMethods\nTwo raters read the images.\nFigure 2. Rims at baseline and after a year.\nFigure 2 shows the rims in the cohort over the year.\nTable 1: Baseline.\nReferences\nSmith J. A paper. 2019.\n");
    let titles: Vec<&str> = t.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Abstract", "Methods", "References"]);
    assert_eq!(t.source, TextSource::FullText);
    assert_eq!(t.sections[1].figures.len(), 1, "a caption, not a sentence about the figure: {:?}", t.sections[1].figures);
    assert_eq!(t.sections[1].tables[0].label, "Table 1");
    assert!(t.has_reference_list());
}

#[test]
fn caption_labels() {
    assert_eq!(caption_label("Fig. 3 | Rims"), "Figure 3");
    assert_eq!(caption_label("Supplementary Table S2. Data"), "Supplementary Table S2");
    assert_eq!(caption_label("Extended Data Fig. 4: x"), "Extended Data Figure 4");
    assert_eq!(caption_label("Rims at baseline"), "");
    assert_eq!(bare_title("II. RESULTS"), "results");
    assert_eq!(bare_title("2.1. Materials and Methods:"), "materials and methods");
}

// ---------------------------------------------------------------- quotes

#[test]
fn quotes_exact_near_and_not_found() {
    let text = "Results\nPatients with four or more rim lesions had a 42% higher risk of disability progression, independent of age and lesion volume.\nThe eﬀect was “robust” — in every centre.\n";
    let m = find_quote("Patients with four or more rim lesions had a 42% higher risk", text);
    assert_eq!((m.status, m.similarity, m.occurrences), (QuoteStatus::Exact, 1.0, 1));
    assert_eq!(m.actual, "Patients with four or more rim lesions had a 42% higher risk");
    // case, curly quotes, dashes and ligatures aside
    assert_eq!(find_quote("\"the effect was \"robust\" - in every centre\"", text).status, QuoteStatus::Exact);
    // punctuation differs: near, with the paper's wording
    let m = find_quote("disability progression independent of age", text);
    assert_eq!((m.status, m.differences.as_str()), (QuoteStatus::Near, "punctuation"));
    assert_eq!(m.actual, "disability progression, independent of age");
    // a word changed: near, the paper's own words given
    let m = find_quote("patients with three or more rim lesions had a 42% higher risk of disability progression", text);
    assert_eq!(m.status, QuoteStatus::Near, "{m:?}");
    assert_eq!(m.actual, "Patients with four or more rim lesions had a 42% higher risk of disability progression");
    assert!(m.similarity >= 0.9 && m.differences.contains("three → four"), "{m:?}");
    // a word left out of the quote
    let m = find_quote("rim lesions had a higher risk of disability progression, independent of age", text);
    assert_eq!(m.status, QuoteStatus::Near, "{m:?}");
    assert!(m.actual.starts_with("rim lesions had a 42% higher") && m.actual.ends_with("independent of age"), "{m:?}");
    // pieces joined with an ellipsis
    let m = find_quote("Patients with four or more rim lesions … independent of age and lesion volume", text);
    assert_eq!(m.status, QuoteStatus::Exact, "{m:?}");
    assert_eq!(m.actual, "Patients with four or more rim lesions … independent of age and lesion volume");
    // not there; too different; and a short quote is exact or nothing
    assert_eq!(find_quote("rims shrink with treatment over two decades of follow-up", text).status, QuoteStatus::NotFound);
    assert_eq!(find_quote("patients without any lesions had lower risk", text).status, QuoteStatus::NotFound);
    assert_eq!(find_quote("42% lower", text).status, QuoteStatus::NotFound);
    assert_eq!(find_quote("42% higher", text).status, QuoteStatus::Exact);
}

#[test]
fn quotes_in_the_library() {
    let (_d, l, [rim, ..]) = library();
    let c = l.verify_quote(&rim, "had a 42% higher risk of disability progression");
    assert_eq!((c.found.status, c.section.as_str(), c.section_id.as_str(), c.source), (QuoteStatus::Exact, "Results", "s5", Some("reading_view")));
    let c = l.verify_quote(&rim, "read by two raters blind to the clinical data");
    assert_eq!((c.found.status, c.section.as_str()), (QuoteStatus::Near, "2.2 Imaging"));
    assert_eq!(c.found.actual, "read by two raters blinded to the clinical data");
    // no paper given: the library's search finds it
    let _ = l.index_fulltext(100);
    let all = l.verify_quote_anywhere("rim lesions had a 42% higher risk of disability progression", 5);
    assert_eq!(all.first().map(|c| (c.paper_id.as_str(), c.found.status)), Some((rim.as_str(), QuoteStatus::Exact)), "{all:?}");
}

// ---------------------------------------------------------------- a manuscript's citations

#[test]
fn a_markdown_manuscript() {
    let (_d, l, [rim, numbered, ..]) = library();
    let key = l.paper(rim.clone()).unwrap().cite_key;
    let text = format!(
        "# Introduction\n\nPatients with four or more rim lesions had\na 42% higher risk of disability progression [@{key}].\nRims are seen at 7 tesla [@nokey2020; @{key}, p. 4].\n\nParamagnetic rims are a biomarker, see [Smith 2025](lunta://open?id={numbered}).\n\n```\n[@{key}] in code\n```\n"
    );
    assert_eq!(Format::guess(&text), Format::Markdown);
    let m = manuscript::parse(&text, Format::Markdown);
    // a hard-wrapped line is no heading
    assert_eq!(m.claims.len(), 3, "{:#?}", m.claims);
    assert_eq!(m.claims[0].claim, "Patients with four or more rim lesions had a 42% higher risk of disability progression.");
    assert_eq!(m.claims[0].line, 3);
    assert_eq!(m.claims[1].cites, [CiteRef::Key("nokey2020".into()), CiteRef::Key(key.clone())]);
    assert_eq!(m.claims[2].cites, [CiteRef::Id(numbered.clone())]);

    let mut r = Resolver::new(&l, &m, "");
    let checks = l.check_manuscript_claims(&mut r, &m.claims, 2);
    let c = &checks[0].cited[0];
    assert_eq!((c.resolved.paper_id.as_deref(), c.resolved.how.as_str(), c.support), (Some(rim.as_str()), "citation key", Support::Supported), "{c:#?}");
    assert!(c.paper.as_ref().unwrap().passages[0].text.contains("42% higher risk"));
    assert_eq!(c.paper.as_ref().unwrap().passages[0].section, "Results");
    let c = &checks[1].cited;
    assert_eq!((c[0].support, c[0].resolved.paper_id.is_none()), (Support::NotResolved, true));
    assert_eq!(c[1].resolved.paper_id.as_deref(), Some(rim.as_str()));
    assert_ne!(c[1].support, Support::Supported, "7 tesla isn't what the paper is about: {:#?}", c[1]);
    assert_eq!(checks[2].cited[0].resolved.how, "Lunta citation");
}

#[test]
fn numbers_the_paper_lacks_make_it_unclear() {
    let (_d, l, [rim, ..]) = library();
    let key = l.paper(rim.clone()).unwrap().cite_key;
    let m = manuscript::parse(&format!("Patients with four or more rim lesions had a 63% higher risk of disability progression [@{key}].\n"), Format::Markdown);
    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, ""), &m.claims, 3);
    assert_eq!(checks[0].cited[0].support, Support::Unclear);
    assert!(checks[0].cited[0].why.contains("63"), "{}", checks[0].cited[0].why);
}

#[test]
fn a_plain_manuscript_with_numbers_and_author_year() {
    let (_d, l, [rim, numbered, ..]) = library();
    let text = "Introduction\nIron rims are common in progressive disease [1]. Patients with four or more rim lesions progress faster (Kukanja et al., 2024). Paramagnetic rims are a biomarker of chronic activity, as Smith (2025) argued.\nNothing is cited here.\nThe fourth reference is missing [4].\n\nReferences\n1. Kukanja A, Lee B. Iron rim lesions predict disability progression in multiple sclerosis. Brain 2024;147:1-10.\n2. Someone else. A paper not in the library at all. 2001.\n";
    assert_eq!(Format::guess(text), Format::Plain);
    let m = manuscript::parse(text, Format::Plain);
    assert_eq!(m.references.len(), 2);
    assert_eq!(m.references[0].number, 1);
    let got: Vec<(String, Vec<CiteRef>)> = m.claims.iter().map(|c| (c.claim.clone(), c.cites.clone())).collect();
    assert_eq!(got.len(), 4, "{got:#?}");
    assert_eq!(got[0], ("Iron rims are common in progressive disease.".into(), vec![CiteRef::Number(1)]));
    assert!(matches!(&got[1].1[0], CiteRef::AuthorYear(c) if c.surnames == ["Kukanja"] && c.year == "2024"));
    assert!(matches!(&got[2].1[0], CiteRef::AuthorYear(c) if c.surnames == ["Smith"] && c.year == "2025"));

    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, ""), &m.claims, 2);
    let how: Vec<(Option<&str>, &str)> = checks.iter().map(|c| (c.cited[0].resolved.paper_id.as_deref(), c.cited[0].resolved.how.as_str())).collect();
    assert_eq!(how[0], (Some(rim.as_str()), "reference 1: title, first author and year"));
    assert_eq!(how[1].0, Some(rim.as_str()), "{how:?}");
    assert_eq!(how[2].0, Some(numbered.as_str()), "{how:?}");
    assert_eq!(how[3], (None, "no entry 4 in the manuscript's reference list"));
    assert_eq!(checks[1].cited[0].support, Support::Supported);
}

#[test]
fn a_latex_manuscript() {
    let (_d, l, [rim, ..]) = library();
    let src = "\\documentclass{article}\n\\begin{document}\nPatients with four or more rim lesions had a 42\\% higher risk of disability progression~\\cite{kukanja_rims}.\n% a comment \\cite{nothing}\n\\bibliography{refs}\n\\end{document}\n";
    let bib = "@article{kukanja_rims, title={Iron rim lesions predict disability progression in multiple sclerosis}, doi={10.1234/rim.2024}, year={2024}}";
    assert_eq!(Format::guess(src), Format::Latex);
    let m = manuscript::parse(src, Format::Latex);
    assert_eq!(m.claims.len(), 1);
    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, bib), &m.claims, 2);
    assert_eq!(checks[0].cited[0].resolved.paper_id.as_deref(), Some(rim.as_str()));
    assert_eq!(checks[0].cited[0].support, Support::Supported);
    // without the .bib the key isn't the library's
    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, ""), &m.claims, 2);
    assert!(checks[0].cited[0].resolved.paper_id.is_none() && checks[0].cited[0].resolved.how.contains("pass the .bib"));
}

/// A Word file: a paragraph with a citation made with Lunta, one with a Zotero citation, a deleted
/// (tracked) passage, and a reference list.
fn docx(rim: &str) -> Vec<u8> {
    docx_with(rim, None, "10.1234/rim.2024")
}

/// The Word file with the Word add-in's store (`store`: its JSON, in a custom XML part) and the
/// Zotero citation's DOI.
fn docx_with(rim: &str, store: Option<&str>, zotero_doi: &str) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let zotero = format!(r#"ADDIN ZOTERO_ITEM CSL_CITATION {{&quot;citationItems&quot;:[{{&quot;itemData&quot;:{{&quot;DOI&quot;:&quot;{zotero_doi}&quot;,&quot;title&quot;:&quot;Iron rim lesions predict disability progression in multiple sclerosis&quot;}}}}]}}"#);
    let doc = format!(
        r#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Introduction</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Patients with four or more rim lesions had a 42% higher risk of disability progression </w:t></w:r><w:sdt><w:sdtPr><w:tag w:val="margins:{rim}"/></w:sdtPr><w:sdtContent><w:r><w:t>(Kukanja et al., 2024)</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t>.</w:t></w:r><w:del><w:r><w:delText>Deleted words.</w:delText></w:r></w:del></w:p>
<w:p><w:r><w:t xml:space="preserve">Rims predict progression over five years </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>{zotero}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>[1]</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t>.</w:t></w:r></w:p>
<w:p><w:r><w:t>References</w:t></w:r></w:p>
<w:p><w:r><w:t>1. Kukanja A, Lee B. Iron rim lesions predict disability progression in multiple sclerosis. Brain. 2024.</w:t></w:r></w:p>
</w:body></w:document>"#
    );
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zw.start_file("word/document.xml", SimpleFileOptions::default()).unwrap();
    zw.write_all(doc.as_bytes()).unwrap();
    if let Some(st) = store {
        let esc = st.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        zw.start_file("customXml/item1.xml", SimpleFileOptions::default()).unwrap();
        zw.write_all(format!(r#"<lunta xmlns="https://lunta.app/ns/word-citations/1">{esc}</lunta>"#).as_bytes()).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

#[test]
fn a_word_manuscript_citing_another_version() {
    let (_d, l, [rim, ..]) = library();
    // the document's copy has another DOI than the library's paper under the same id (a preprint
    // since switched, or an edited record): candidates, not a support level
    let store = serde_json::json!({"saved": 2, "papers": {rim.clone(): {"m": {"title": "Iron rims (preprint)", "authors": ["Anna Kukanja"], "doi": "10.1101/2023.01.01.000001"}}}}).to_string();
    let m = manuscript::parse_docx(&docx_with(&rim, Some(&store), "")).unwrap();
    assert!(m.sources.contains_key(&rim));
    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, ""), &m.claims, 1);
    let c = &checks[0].cited[0];
    assert_eq!((c.support, c.resolved.paper_id.as_deref(), c.resolved.candidates.clone()), (Support::Unconfirmed, None, vec![rim.clone()]));
    assert!(c.resolved.how.contains("other identifiers"), "{}", c.resolved.how);
    assert!(c.paper.is_none());
    // the Zotero citation by its title only (no DOI): a candidate, not a verdict
    let z = &checks[1].cited[0];
    assert_eq!((z.support, z.resolved.candidates.clone()), (Support::Unconfirmed, vec![rim.clone()]));
    assert!(z.resolved.how.contains("title only"));
    // the writer kept the document's copy: still no verdict
    let store = serde_json::json!({"saved": 2, "papers": {rim.clone(): {"m": {"title": "Iron rims (preprint)", "doi": "10.1101/2023.01.01.000001"}}}, "links": {rim.clone(): {"decision": "keep"}}}).to_string();
    let m = manuscript::parse_docx(&docx_with(&rim, Some(&store), "10.1234/rim.2024")).unwrap();
    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, ""), &m.claims, 1);
    assert_eq!(checks[0].cited[0].support, Support::Unconfirmed);
    assert!(checks[0].cited[0].resolved.how.contains("kept"));
    assert_eq!(checks[1].cited[0].resolved.paper_id.as_deref(), Some(rim.as_str()), "by DOI: resolved");
    // the same copy as the library's: resolved as before
    let store = serde_json::json!({"saved": 2, "papers": {rim.clone(): {"m": {"title": "Iron rim lesions", "doi": "10.1234/RIM.2024"}}}}).to_string();
    let m = manuscript::parse_docx(&docx_with(&rim, Some(&store), "10.1234/rim.2024")).unwrap();
    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, ""), &m.claims, 1);
    assert_eq!(checks[0].cited[0].resolved.paper_id.as_deref(), Some(rim.as_str()));
}

#[test]
fn a_word_manuscript() {
    let (_d, l, [rim, ..]) = library();
    let m = manuscript::parse_docx(&docx(&rim)).unwrap();
    assert_eq!(m.references.len(), 1);
    assert_eq!(m.claims.len(), 2, "{:#?}", m.claims);
    assert_eq!(m.claims[0].sentence, "Patients with four or more rim lesions had a 42% higher risk of disability progression (Kukanja et al., 2024).");
    assert_eq!(m.claims[0].cites, [CiteRef::Id(rim.clone())], "Lunta's citation, not the text read as author and year");
    assert_eq!(m.claims[0].line, 2);
    assert!(matches!(&m.claims[1].cites[0], CiteRef::Work { doi, .. } if doi == "10.1234/rim.2024"));
    let checks = l.check_manuscript_claims(&mut Resolver::new(&l, &m, ""), &m.claims, 1);
    assert_eq!(checks[0].cited[0].resolved.how, "Lunta citation");
    assert_eq!(checks[1].cited[0].resolved.how, "citation data: DOI");
    assert!(checks.iter().all(|c| c.cited[0].resolved.paper_id.as_deref() == Some(rim.as_str())));
    assert!(manuscript::parse_docx(b"not a zip").is_err());
}

// ---------------------------------------------------------------- citing sentences

#[test]
fn sentences_that_cite_a_paper() {
    let (_d, l, [rim, numbered, author_year, other]) = library();
    let r = l.citing_sentences(&rim, None, 50).unwrap();
    assert_eq!(r.searched, 3);
    let ids: Vec<&str> = r.papers.iter().map(|p| p.paper_id.as_str()).collect();
    assert!(ids.contains(&numbered.as_str()) && ids.contains(&author_year.as_str()) && !ids.contains(&other.as_str()), "{r:#?}");

    let n = r.papers.iter().find(|p| p.paper_id == numbered).unwrap();
    assert_eq!((n.reference_number, n.matched_by), (Some(2), "DOI"));
    let s: Vec<&str> = n.sentences.iter().map(|s| s.sentence.as_str()).collect();
    assert_eq!(s, ["Rim lesions are linked to faster disability progression [2, 3]."], "not [1] or [3] alone, nor the reference list");
    assert_eq!((n.sentences[0].section.as_str(), n.sentences[0].marker.as_str()), ("Introduction", "[2, 3]"));
    assert!(n.sentences[0].link.starts_with(&format!("lunta://open?id={numbered}&find=Rim")));

    let a = r.papers.iter().find(|p| p.paper_id == author_year).unwrap();
    assert_eq!(a.matched_by, "title and year");
    let s: Vec<(&str, &str)> = a.sentences.iter().map(|s| (s.sentence.as_str(), s.section.as_str())).collect();
    assert_eq!(
        s,
        [
            ("Iron rims mark chronic active lesions that expand slowly (Kukanja et al., 2024; Smith 2019).", "Background"),
            ("As Kukanja et al. (2024) showed, rims predict progression over five years in a large cohort.", "Discussion"),
        ]
    );
    // only these papers
    let r = l.citing_sentences(&rim, Some(vec![other.clone()]), 50).unwrap();
    assert!(r.papers.is_empty() && r.searched == 1);
    assert!(l.citing_sentences("nope", None, 5).is_err());
}
