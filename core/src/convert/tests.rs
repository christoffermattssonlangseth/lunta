//! Offline tests: JATS → XHTML on a small fixture (checked against the Swift converter's output),
//! EPUB packaging validity, and a few helpers. Network tests are `#[ignore]`d.

use super::*;
use std::collections::BTreeSet;
use std::io::Read;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/convert/testdata/sample-jats.xml");
/// `<body>` of every chapter file the Swift Paper2EpubKit wrote for the fixture, one per line.
const SWIFT_CHAPTERS: &str = include_str!("testdata/sample-jats.swift-chapters.html");
const SWIFT_NAV: &str = include_str!("testdata/sample-jats.swift-nav.html");

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("p2e-test-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn unzip(path: &Path) -> zip::ZipArchive<std::fs::File> {
    zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap()
}

fn read(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> String {
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn body(xhtml: &str) -> &str {
    let a = xhtml.find("\n<body").unwrap();
    let a = a + xhtml[a..].find('>').unwrap() + 1;
    let b = xhtml.rfind("</body>").unwrap();
    &xhtml[a..b]
}

fn fixture_book() -> Book {
    let data = std::fs::read(FIXTURE).unwrap();
    let doc = xml::parse(&data).unwrap();
    let images = std::collections::HashMap::new();
    let mut conv = jats::JatsConverter::new(doc.root(), &images);
    let meta = conv.meta();
    let chapters = conv.chapters();
    Book { meta, chapters, images: vec![], source_label: "JATS file".into(), notes: vec![], ..Default::default() }
}

#[test]
fn jats_metadata() {
    let m = fixture_book().meta;
    assert_eq!(m.title, "A small sample article & its figures");
    assert_eq!(m.authors, vec!["Ada Lovelace", "Alan Turing", "The Fixture Consortium"]);
    assert_eq!(m.doi, "10.1234/fixture.2024.001");
    assert_eq!(m.journal, "Journal of Test Fixtures");
    assert_eq!(m.date, "2024-02-03");
    assert_eq!(m.license, "https://creativecommons.org/licenses/by/4.0/");
    assert_eq!(m.keywords, vec!["testing", "EPUB"]);
    assert!(m.abstract_text.starts_with("We test the converter with “quotes”"));
    assert_eq!(m.affiliations_html, "Department of Engines, Analytical University, London");
}

#[test]
fn jats_chapters_and_headings() {
    let b = fixture_book();
    let titles: Vec<&str> = b.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, vec!["Abstract", "Author summary", "Introduction", "Results", "Acknowledgements", "References"]);
    let intro = &b.chapters[2];
    assert_eq!(
        intro.headings,
        vec![
            Heading { level: 1, id: "s1".into(), title: "Introduction".into() },
            Heading { level: 2, id: "s1-1".into(), title: "Background".into() },
        ]
    );
    // MathML is re-serialised without prefixes and ids; TeX-only formulas are kept as code
    assert!(intro.html.contains(r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mrow><mi>E</mi>"#));
    assert!(intro.html.contains(r#"<code class="tex">\alpha + \beta</code>"#));
    let results = &b.chapters[3].html;
    assert!(results.contains(r#"<figure id="F1"><span class="missing">[Figure image not available]</span><figcaption><strong>Figure 1</strong> <strong>An engine.</strong>"#));
    assert!(results.contains(r#"<td colspan="2">1 &lt; 2</td>"#));
    assert!(b.chapters[5].html.contains(r#"<em>Phil Trans</em> <strong>1</strong>:10–20."#));
}

/// The whole EPUB for the fixture: chapter XHTML and nav must equal what Swift's Paper2EpubKit
/// produced for the same file (see testdata/*.swift-*.html).
#[test]
fn jats_file_matches_swift_output() {
    let dir = tmp("fixture");
    let r = convert_file(Path::new(FIXTURE), &dir).unwrap();
    assert_eq!(r.source, "JATS file");
    assert_eq!(r.words, 98);
    assert_eq!(
        r.notes,
        vec![
            "1 figure image(s) could not be downloaded; captions are kept.",
            "1 formula(s) only exist as TeX and are shown as source code."
        ]
    );
    assert_eq!(r.file.file_name().unwrap().to_str().unwrap(), "a-small-sample-article-its-figures.epub");
    let mut z = unzip(&r.file);
    let expected: Vec<&str> = SWIFT_CHAPTERS.lines().collect();
    for (i, exp) in expected.iter().enumerate() {
        let x = read(&mut z, &format!("EPUB/text/ch{:02}.xhtml", i + 1));
        assert_eq!(body(&x), *exp, "chapter {}", i + 1);
    }
    assert!(z.by_name(&format!("EPUB/text/ch{:02}.xhtml", expected.len() + 1)).is_err());
    assert_eq!(body(&read(&mut z, "EPUB/nav.xhtml")), SWIFT_NAV.trim_end());
    assert!(r.fulltext.contains("Thanks to Charles."));
    std::fs::remove_dir_all(dir).ok();
}

/// Structural EPUB checks: mimetype first and stored, container.xml → OPF, manifest == files,
/// spine → manifest, every XHTML well-formed.
#[test]
fn epub_packaging_is_valid() {
    let mut book = fixture_book();
    // a referenced image, so the manifest has one
    book.chapters[3].html = book.chapters[3].html.replace(
        "<span class=\"missing\">[Figure image not available]</span>",
        "<img src=\"../images/fig1.png\" alt=\"Figure 1\"/>",
    );
    let png = {
        let mut v = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(4, 4))
            .write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png)
            .unwrap();
        v
    };
    book.images = vec![BookImage { file_name: "fig1.png".into(), data: png, media_type: "image/png".into() }];
    for cover in [None, Some(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3])] {
        let dir = tmp("pkg");
        let path = dir.join("book.epub");
        epub::write(&book, cover.as_deref(), &path).unwrap();
        let mut z = unzip(&path);

        // mimetype: first entry, stored, exact content, no extra field
        {
            let m = z.by_index(0).unwrap();
            assert_eq!(m.name().unwrap(), "mimetype");
            assert_eq!(m.compression(), zip::CompressionMethod::Stored);
        }
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(&raw[30..38], b"mimetype");
        assert_eq!(&raw[38..58], b"application/epub+zip");
        assert_eq!(read(&mut z, "mimetype"), "application/epub+zip");

        let container = read(&mut z, "META-INF/container.xml");
        assert!(container.contains(r#"full-path="EPUB/content.opf""#));
        let opf = read(&mut z, "EPUB/content.opf");
        let opf_doc = xml::parse(opf.as_bytes()).expect("OPF is well-formed");
        let manifest = opf_doc.root().child("manifest").unwrap();
        let items: Vec<(String, String)> = manifest
            .children_named("item")
            .map(|i| (i.attr("id").unwrap().to_string(), i.attr("href").unwrap().to_string()))
            .collect();
        let hrefs: BTreeSet<String> = items.iter().map(|(_, h)| format!("EPUB/{h}")).collect();
        let files: BTreeSet<String> = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().unwrap().to_string())
            .filter(|n| n != "mimetype" && !n.starts_with("META-INF/") && n != "EPUB/content.opf")
            .collect();
        assert_eq!(hrefs, files, "manifest must list exactly the files in the container");
        let ids: BTreeSet<&str> = items.iter().map(|(i, _)| i.as_str()).collect();
        assert_eq!(ids.len(), items.len(), "manifest ids are unique");
        for r in opf_doc.root().child("spine").unwrap().children_named("itemref") {
            assert!(ids.contains(r.attr("idref").unwrap()));
        }
        assert!(opf.contains(r#"properties="nav""#));
        assert!(opf.contains(r#"<dc:identifier id="pub-id">doi:10.1234/fixture.2024.001</dc:identifier>"#));
        assert!(opf.contains(r#"href="text/ch03.xhtml" media-type="application/xhtml+xml" properties="mathml""#));
        assert!(opf.contains(r#"<item id="img0" href="images/fig1.png" media-type="image/png"/>"#));
        assert_eq!(cover.is_some(), opf.contains(r#"properties="cover-image""#));
        let modified =
            Regex::new(r#"<meta property="dcterms:modified">\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z</meta>"#).unwrap();
        assert!(modified.is_match(&opf));

        for n in files.iter().filter(|n| n.ends_with(".xhtml") || n.ends_with(".ncx")) {
            let x = read(&mut z, n);
            xml::parse(x.as_bytes()).unwrap_or_else(|e| panic!("{n} is not well-formed: {e}"));
        }
        // cross-file links are rewritten
        assert!(read(&mut z, "EPUB/text/ch03.xhtml").contains(r#"<a href="ch06.xhtml#B1">1</a>"#));
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn fix_links_rewrites_and_unwraps() {
    let files = vec![
        epub::XFile {
            name: "a.xhtml".into(),
            title: "A".into(),
            html: r##"<p><a href="#x">x</a> <a href="#nope">gone</a> <a href="#y">y</a></p>"##.into(),
        },
        epub::XFile {
            name: "b.xhtml".into(),
            title: "B".into(),
            html: r#"<p id="x">X</p><p><span id="y">Y</span></p>"#.into(),
        },
    ];
    let out = epub::fix_links(files);
    assert_eq!(out[0].html, r#"<p><a href="b.xhtml#x">x</a> gone <a href="b.xhtml#y">y</a></p>"#);
}

#[test]
fn helpers() {
    assert_eq!(slug("A  Small: sample — article!", 70), "a-small-sample-article");
    assert_eq!(slug("10.1234/ABC.def", 60), "10-1234-abc-def");
    assert_eq!(capitalized("author summary"), "Author Summary");
    assert_eq!(epub::valid_date("2024-02-03T00:00"), Some("2024-02-03".into()));
    assert_eq!(epub::valid_date("2024-2"), None);
    assert_eq!(esc("a<b & \"c\"\u{1}"), "a&lt;b &amp; &quot;c&quot;");
    assert_eq!(net::sniff(b"%PDF-1.7"), "pdf");
    assert_eq!(net::sniff(b"<?xml version='1.0'?><!DOCTYPE article><article>"), "jats");
    assert!(epub::utc_now().ends_with('Z'));
}

#[test]
#[cfg(not(feature = "pdf"))]
fn pdf_input_is_reported_as_unsupported() {
    let dir = tmp("pdf");
    let pdf = dir.join("paper.pdf");
    std::fs::write(&pdf, b"%PDF-1.4\n%nothing here\n").unwrap();
    let opts = Options { offline: true, ..Default::default() };
    match convert_file_with(&pdf, &dir, &opts) {
        Err(ConvertError::PdfNotSupported(m)) => assert!(m.contains("PDF file")),
        other => panic!("expected PdfNotSupported, got {:?}", other.map(|r| r.file)),
    }
    std::fs::remove_dir_all(dir).ok();
}

/// With PDF support, a broken PDF fails with a message (it can't be opened, or PDFium is
/// missing) instead of `PdfNotSupported`.
#[test]
#[cfg(feature = "pdf")]
fn broken_pdf_is_an_error_not_unsupported() {
    let dir = tmp("pdf");
    let pdf = dir.join("paper.pdf");
    std::fs::write(&pdf, b"%PDF-1.4\n%nothing here\n").unwrap();
    let opts = Options { offline: true, ..Default::default() };
    match convert_file_with(&pdf, &dir, &opts) {
        Err(ConvertError::Message(m)) => assert!(m == "Could not open the PDF." || m.contains("PDFium"), "{m}"),
        other => panic!("expected an error message, got {:?}", other.map(|r| r.file)),
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn arxiv_html_to_chapters() {
    let html = r##"<!DOCTYPE html><html><head><title>x</title></head><body><article class="ltx_document">
<h1 class="ltx_title ltx_title_document">A Paper</h1>
<div class="ltx_authors"><span>Someone</span></div>
<div class="ltx_abstract"><h6 class="ltx_title ltx_title_abstract">Abstract</h6><p class="ltx_p">We do <span class="ltx_font_italic">things</span> &amp; more.</p></div>
<section id="S1" class="ltx_section"><h2 class="ltx_title ltx_title_section"><span class="ltx_tag ltx_tag_section">1 </span>Intro</h2>
<div id="S1.p1" class="ltx_para"><p class="ltx_p">See <math id="m1" class="ltx_Math" alttext="x" display="inline"><semantics><mi>x</mi><annotation encoding="application/x-tex">x</annotation></semantics></math> & <a href="#S2">Sec 2</a><br>.</p></div>
<figure id="S1.F1" class="ltx_figure"><img src="x1.png" alt="Figure 1" width="100"><figcaption>Fig</figcaption></figure>
<section id="S1.SS1" class="ltx_subsection"><h3 class="ltx_title">1.1 Sub</h3></section>
</section></article></body></html>"##;
    let doc = arxiv::parse(html).unwrap();
    let mut conv = arxiv::ArxivConverter::new(&doc, url::Url::parse("https://arxiv.org/html/0000.00000/").unwrap());
    let urls: Vec<String> = conv.image_urls().iter().map(|u| u.to_string()).collect();
    assert_eq!(urls, vec!["https://arxiv.org/html/0000.00000/x1.png"]);
    let chs = conv.chapters(&PaperMeta::default());
    assert_eq!(chs.len(), 2);
    assert_eq!(
        chs[0].html,
        r#"<section><h1 id="abstract">Abstract</h1><p>We do <em>things</em> &amp; more.</p></section>"#
    );
    assert_eq!(chs[1].title, "1 Intro");
    let hs: Vec<(u32, &str)> = chs[1].headings.iter().map(|h| (h.level, h.id.as_str())).collect();
    assert_eq!(hs, vec![(1, "S1"), (2, "S1.SS1")]);
    assert!(chs[1].html.contains(r##"<math xmlns="http://www.w3.org/1998/Math/MathML" alttext="x"><semantics><mi>x</mi></semantics></math> &amp; <a href="#S2">Sec 2</a><br/>"##));
    assert!(chs[1].html.contains(r#"<figure id="S1.F1"><span class="missing">[Figure image not available]</span>"#));
    assert_eq!(conv.missing_figures, 1);
}

#[test]
fn arxiv_keywords_leave_the_text_for_the_details() {
    // LaTeXML puts the keyword line in a block of its own before the first section, with
    // "keywords" as a heading of its own. Rendered as text it became a heading at the top of the
    // main text, competing with the paper's real ones; it belongs in the paper's details.
    let html = r##"<!DOCTYPE html><html><body><article class="ltx_document">
<h1 class="ltx_title ltx_title_document">A Paper</h1>
<div class="ltx_abstract"><h6 class="ltx_title">Abstract</h6><p class="ltx_p">We do things.</p></div>
<div class="ltx_classification"><h6 class="ltx_title ltx_title_classification">keywords</h6>spatial omics, causal inference; double machine learning
</div>
<div id="p1" class="ltx_para"><p class="ltx_p">PADDING.</p></div>
<section id="S1" class="ltx_section"><h2 class="ltx_title">Intro</h2>
<div id="S1.p1" class="ltx_para"><p class="ltx_p">Body.</p></div></section></article></body></html>"##;
    let doc = arxiv::parse(html).unwrap();
    let mut conv = arxiv::ArxivConverter::new(&doc, url::Url::parse("https://arxiv.org/html/0000.00000/").unwrap());
    let chs = conv.chapters(&PaperMeta::default());
    let all: String = chs.iter().map(|c| c.html.as_str()).collect();
    assert!(!all.contains("keywords"), "the keyword block is still in the text: {all}");
    assert!(!all.contains("spatial omics"));
    assert_eq!(conv.keywords, vec!["spatial omics", "causal inference", "double machine learning"]);
}

#[test]
fn arxiv_keyword_label_in_the_text_is_dropped_too() {
    // some papers write the label in the text itself ("Keywords: a, b"), with no heading
    let html = r##"<!DOCTYPE html><html><body><article class="ltx_document">
<div class="ltx_abstract"><p class="ltx_p">We do things.</p></div>
<div class="ltx_keywords"><p class="ltx_p">Keywords: one, two</p></div>
<section id="S1" class="ltx_section"><h2 class="ltx_title">Intro</h2>
<div id="S1.p1" class="ltx_para"><p class="ltx_p">Body.</p></div></section></article></body></html>"##;
    let doc = arxiv::parse(html).unwrap();
    let mut conv = arxiv::ArxivConverter::new(&doc, url::Url::parse("https://arxiv.org/html/0000.00000/").unwrap());
    let chs = conv.chapters(&PaperMeta::default());
    let all: String = chs.iter().map(|c| c.html.as_str()).collect();
    assert!(!all.to_lowercase().contains("keywords"), "{all}");
    assert_eq!(conv.keywords, vec!["one", "two"]);
}

#[test]
fn arxiv_subject_classification_is_not_taken_for_keywords() {
    // the same wrapper carries MSC/ACM/PACS classifications: out of the text, but not keywords
    let html = r##"<!DOCTYPE html><html><body><article class="ltx_document">
<div class="ltx_abstract"><p class="ltx_p">We do things.</p></div>
<div class="ltx_classification"><h6 class="ltx_title ltx_title_classification">MSC classification</h6>68T07, 62H35
</div>
<section id="S1" class="ltx_section"><h2 class="ltx_title">Intro</h2>
<div id="S1.p1" class="ltx_para"><p class="ltx_p">Body.</p></div></section></article></body></html>"##;
    let doc = arxiv::parse(html).unwrap();
    let mut conv = arxiv::ArxivConverter::new(&doc, url::Url::parse("https://arxiv.org/html/0000.00000/").unwrap());
    let chs = conv.chapters(&PaperMeta::default());
    let all: String = chs.iter().map(|c| c.html.as_str()).collect();
    assert!(!all.contains("68T07"), "{all}");
    assert!(conv.keywords.is_empty(), "{:?}", conv.keywords);
}

// MARK: - network (cargo test -- --ignored)

#[test]
#[ignore]
fn network_pmc_by_pmcid() {
    let dir = tmp("pmc");
    let r = convert("PMC7029158", &dir).unwrap();
    assert_eq!(r.source, "PMC open-access XML");
    assert_eq!(r.images, 3);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
#[ignore]
fn network_arxiv_html() {
    let dir = tmp("arxiv");
    let r = convert("1706.03762", &dir).unwrap();
    assert_eq!(r.source, "arXiv HTML");
    assert_eq!(r.meta.title, "Attention Is All You Need");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
#[ignore]
fn network_elife_patterns() {
    // eLife's own XML + IIIF image patterns (normally only used when Europe PMC has no copy)
    let o = Options::default();
    let Source::Jats { data, assets, .. } = resolver::elife_source("05005", &o).unwrap() else { panic!() };
    let doc = xml::parse(&data).unwrap();
    let hrefs = jats::graphic_hrefs(doc.root());
    let imgs = images::fetch_assets(&hrefs[..3], &assets, &o);
    assert!(!imgs.is_empty());
}

#[test]
fn figure_keys_match_xml_labels_and_pdf_captions() {
    use super::jats::figure_key;
    assert_eq!(figure_key("Fig. 3 | Title").as_deref(), Some("fig 3"));
    assert_eq!(figure_key("Figure 3.").as_deref(), Some("fig 3"));
    assert_eq!(figure_key("Extended Data Fig. 2 | See next page").as_deref(), Some("extended data fig 2"));
    assert_eq!(figure_key("Extended  Data Figure 10").as_deref(), Some("extended data fig 10"));
    assert_eq!(figure_key("Supplementary Figure S1").as_deref(), Some("supplementary fig 1"));
    assert_eq!(figure_key("Figure S4").as_deref(), Some("supplementary fig 4"));
    assert_eq!(figure_key("Table 1"), None);
    // a book's chapter-numbered figures: the whole number ("Figure 1.2", not figure 1)
    assert_eq!(figure_key("Figure 1.2 Regression and classification").as_deref(), Some("fig 1.2"));
    assert_eq!(figure_key("Figure 10.14.").as_deref(), Some("fig 10.14"));
    assert_eq!(figure_key("Fig. 3-4 | Title").as_deref(), Some("fig 3.4"));
    assert_eq!(figure_key("Figure A.1 Appendix").as_deref(), Some("fig A.1"));
    assert_eq!(figure_key("Figure S1.2").as_deref(), Some("supplementary fig 1.2"));
    assert_eq!(figure_key("Figure 1. Overview").as_deref(), Some("fig 1"));
}

#[test]
fn jats_figures_without_images_come_from_the_pdf() {
    let data = std::fs::read(FIXTURE).unwrap();
    let doc = super::xml::parse(&data).unwrap();
    let none = std::collections::HashMap::new();
    let mut conv = super::jats::JatsConverter::new(doc.root(), &none);
    let html: String = conv.chapters().iter().map(|c| c.html.clone()).collect();
    assert!(conv.missing_figures > 0);
    assert!(html.contains("[Figure image not available]"));
    let crop = BookImage { file_name: "p3-fig-1.png".into(), data: vec![1, 2, 3], media_type: "image/png".into() };
    let figs = std::collections::HashMap::from([("fig 1".to_string(), crop)]);
    let mut conv = super::jats::JatsConverter::new(doc.root(), &none).with_pdf_figures(figs);
    let html: String = conv.chapters().iter().map(|c| c.html.clone()).collect();
    assert_eq!(conv.used_from_pdf.len(), 1);
    assert_eq!(conv.used_from_pdf[0].file_name, "pdf-fig-1.png");
    assert!(html.contains("<img src=\"../images/pdf-fig-1.png\" alt=\"Figure 1\"/>"), "{html}");
}

#[test]
fn a_repeated_heading_leaves_the_first_paragraph() {
    let strip = epub::without_repeated_headings;
    assert_eq!(
        strip(r#"<section><h1 id="s2">Introduction</h1><p>INTRODUCTION Classically, oligodendrocytes</p></section>"#),
        r#"<section><h1 id="s2">Introduction</h1><p>Classically, oligodendrocytes</p></section>"#
    );
    assert_eq!(strip(r#"<h2 id="a">Methods</h2><p><strong>Methods.</strong> Mice were</p>"#), r#"<h2 id="a">Methods</h2><p>Mice were</p>"#);
    assert_eq!(strip(r#"<h2 id="a">Results</h2><p>Results: we found</p>"#), r#"<h2 id="a">Results</h2><p>we found</p>"#);
    assert_eq!(strip(r#"<h1 id="a">Discussion</h1><p>DISCUSSION</p><p>Here</p>"#), r#"<h1 id="a">Discussion</h1><p>Here</p>"#);
    // the word in the sentence stays, and so does bold that goes on
    for keep in [
        r#"<h2 id="a">Methods</h2><p>Methods were compared</p>"#,
        r#"<h2 id="a">Introduction</h2><p>INTRODUCTIONS are</p>"#,
        r#"<h2 id="a">Results</h2><p><strong>Results. We</strong> found</p>"#,
        r#"<h2 id="a">Results</h2><p>Our results</p>"#,
    ] {
        assert_eq!(strip(keep), keep);
    }
}

#[test]
fn a_figure_supplement_inside_its_figure_is_a_figure_of_its_own() {
    // PMC's eLife XML (PMC11684786): each figure supplement is a <fig> inside its figure
    let xml = r#"<article><body><sec id="s1"><title>Results</title><p>See <xref ref-type="fig" rid="fig1">Figure 1</xref> and <xref ref-type="fig" rid="fig1s1">Figure 1—figure supplement 1</xref>.</p>
<fig id="fig1"><label>Figure 1.</label><caption><title>The main figure.</title><p>Its legend.</p></caption><graphic xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="fig1.jpg"/>
<p content-type="supplemental-figure"><fig id="fig1s1" specific-use="child-fig"><label>Figure 1—figure supplement 1.</label><caption><title>The supplement.</title><p>Its own legend.</p></caption><graphic xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="fig1-figsupp1.jpg"/></fig></p></fig>
</sec></body></article>"#;
    let doc = xml::parse(xml.as_bytes()).unwrap();
    let img = |n: &str| BookImage { file_name: n.into(), data: vec![1], media_type: "image/jpeg".into() };
    let images = std::collections::HashMap::from([
        ("fig1.jpg".to_string(), img("fig1.jpg")),
        ("fig1-figsupp1.jpg".to_string(), img("fig1-figsupp1.jpg")),
    ]);
    let mut conv = jats::JatsConverter::new(doc.root(), &images);
    let html: String = conv.chapters().iter().map(|c| c.html.clone()).collect();
    let main = &html[html.find("<figure id=\"fig1\">").unwrap()..];
    let main = &main[..main.find("</figure>").unwrap()];
    assert!(main.contains("fig1.jpg") && !main.contains("figsupp1"), "{main}");
    assert!(main.contains("The main figure.") && !main.contains("The supplement."), "{main}");
    let sup = &html[html.find("<figure id=\"fig1s1\">").expect("the supplement keeps its id")..];
    assert!(sup.contains("<img src=\"../images/fig1-figsupp1.jpg\""), "{sup}");
    assert!(sup.contains("Figure 1—figure supplement 1.") && sup.contains("Its own legend."), "{sup}");
    assert_eq!(html.matches("<figure").count(), 2);
}

fn jats_html(xml: &str) -> String {
    let doc = xml::parse(xml.as_bytes()).unwrap();
    let images = std::collections::HashMap::new();
    let mut conv = jats::JatsConverter::new(doc.root(), &images);
    conv.chapters().iter().map(|c| c.html.clone()).collect()
}

fn li<'a>(html: &'a str, id: &str) -> &'a str {
    let a = html.find(&format!("<li id=\"{id}\">")).unwrap_or_else(|| panic!("no {id} in {html}"));
    &html[a..a + html[a..].find("</li>").unwrap()]
}

#[test]
fn references_read_as_the_paper_prints_them() {
    let xml = r#"<article><body><sec><title>Text</title><p>Text.</p></sec></body><back><ref-list><title>References</title>
<ref id="B1"><mixed-citation publication-type="webpage"><person-group person-group-type="author"><name name-style="western"><surname>Abadi</surname><given-names>M.</given-names></name><name name-style="western"><surname>Agarwal</surname><given-names>A.</given-names></name><etal/></person-group>. (<year>2015</year>). <source>TensorFlow: Large-Scale Machine Learning.</source> Available at: <ext-link xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="http://download.tensorflow.org/paper/whitepaper2015.pdf">http://download.tensorflow.org/paper/whitepaper2015.pdf</ext-link></mixed-citation></ref>
<ref id="B2"><mixed-citation publication-type="book"><name name-style="western"><surname>Lyketsos</surname><given-names>C G</given-names></name>
<etal>et al</etal>. “<source>Behavioral disturbances in dementia</source> (5th ed.).” <publisher-name>Williams and Wilkins</publisher-name> (<year>1999</year>)</mixed-citation></ref>
<ref id="CR50"><label>50.</label><citation-alternatives><element-citation id="ec-CR50" publication-type="journal"><person-group person-group-type="author"><name name-style="western"><surname>Cheng</surname><given-names>XT</given-names></name><etal/></person-group><article-title>Characterization of LAMP1-labeled compartments in neurons</article-title><source>J. Cell Biol.</source><year>2018</year><volume>217</volume><fpage>3127</fpage><lpage>3139</lpage><pub-id pub-id-type="doi">10.1083/jcb.201711083</pub-id></element-citation><mixed-citation id="mc-CR50" publication-type="journal">Cheng, X. T. et al. Characterization of LAMP1-labeled compartments in neurons. <italic toggle="yes">J. Cell Biol.</italic> <bold>217</bold>, 3127–3139 (2018).<pub-id pub-id-type="doi">10.1083/jcb.201711083</pub-id></mixed-citation></citation-alternatives></ref>
<ref id="CR51"><citation-alternatives><element-citation publication-type="journal"><person-group person-group-type="author"><name><surname>Lie</surname><given-names>PP</given-names></name><etal/></person-group><article-title>Post-Golgi carriers</article-title><source>Cell Rep.</source><year>2021</year></element-citation></citation-alternatives></ref>
<ref id="bib47"><element-citation publication-type="book"><person-group person-group-type="author"><name><surname>Panov</surname><given-names>A.</given-names></name></person-group><part-title>Practical Mitochondriology</part-title><year>2013</year><publisher-name>CreateSpace Independent Publishing Platform</publisher-name></element-citation></ref>
<ref id="bib71"><element-citation publication-type="software"><person-group person-group-type="author"><name><surname>Shcherbina</surname><given-names>M</given-names></name></person-group><year>2023</year><data-title>Nuclear-counts</data-title><source>Software Heritage</source><ext-link xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="https://archive.softwareheritage.org/swh:1:dir:e45e" ext-link-type="uri">https://archive.softwareheritage.org/swh:1:dir:e45e</ext-link></element-citation></ref>
<ref id="CR1"><citation-alternatives><element-citation publication-type="journal"><person-group person-group-type="author"><name><surname>Wang</surname><given-names>J</given-names></name></person-group><article-title>Quantum anomalous Hall effect</article-title><source>Phys. Scr. T</source><year>2015</year><pub-id pub-id-type="doi">10.1088/0031-8949/2015/T164/014003</pub-id></element-citation><mixed-citation publication-type="journal">Wang, J., Lian, B. &amp; Zhang, S.-C. Quantum anomalous Hall effect. <italic toggle="yes">Phys. Scr. T</italic><bold>164</bold>, 014003 (2015).</mixed-citation></citation-alternatives></ref>
<ref id="ref001"><label>1</label><mixed-citation publication-type="journal">
<name name-style="western"><surname>Hanahan</surname><given-names>D</given-names></name>, <name name-style="western"><surname>Weinberg</surname><given-names>RA</given-names></name>. <article-title>The Hallmarks of Cancer</article-title>. <source>Cell</source>. <year>2000</year>;<volume>100</volume>(<issue>1</issue>):<fpage>57</fpage>–<lpage>70</lpage>. <comment>doi: </comment><pub-id pub-id-type="doi">10.1016/S0092-8674(00)81683-9</pub-id>
<pub-id pub-id-type="pmid">10647931</pub-id>
</mixed-citation></ref>
</ref-list></back></article>"#;
    let html = jats_html(xml);
    // Springer Nature: a space between the journal and the volume; the DOI from the structured version
    assert!(
        li(&html, "CR1").ends_with("<em>Phys. Scr. T</em> <strong>164</strong>, 014003 (2015). <a href=\"https://doi.org/10.1088/0031-8949/2015/T164/014003\">doi:10.1088/0031-8949/2015/T164/014003</a>"),
        "{}",
        li(&html, "CR1")
    );
    // PLOS: one "doi:"
    assert!(li(&html, "ref001").contains("Hanahan D, Weinberg RA. The Hallmarks of Cancer."), "{}", li(&html, "ref001"));
    assert!(li(&html, "ref001").ends_with("57–70. <a href=\"https://doi.org/10.1016/S0092-8674(00)81683-9\">doi:10.1016/S0092-8674(00)81683-9</a>"), "{}", li(&html, "ref001"));
    // Frontiers: names with nothing between their parts or between the names
    assert!(li(&html, "B1").contains("Abadi M., Agarwal A., et al. (2015). <em>TensorFlow"), "{}", li(&html, "B1"));
    assert!(li(&html, "B2").contains("Lyketsos C G\net al. “<em>Behavioral disturbances in dementia</em> (5th ed.).” Williams"), "{}", li(&html, "B2"));
    // Springer Nature: the formatted version, with its "et al."
    assert!(li(&html, "CR50").contains("Cheng, X. T. et al. Characterization"), "{}", li(&html, "CR50"));
    assert!(li(&html, "CR51").starts_with("<li id=\"CR51\">Lie PP, et al. 2021. Post-Golgi carriers."), "{}", li(&html, "CR51"));
    // a book's title and publisher; one full stop after the names
    assert_eq!(li(&html, "bib47"), "<li id=\"bib47\">Panov A. 2013. Practical Mitochondriology. CreateSpace Independent Publishing Platform.");
    // software: its name and address
    let sw = li(&html, "bib71");
    assert!(sw.contains("Shcherbina M. 2023. Nuclear-counts. <em>Software Heritage</em>."), "{sw}");
    assert!(sw.contains("<a href=\"https://archive.softwareheritage.org/swh:1:dir:e45e\">"), "{sw}");
}

#[test]
fn a_dataset_cited_under_data_availability_reads_as_a_reference() {
    // eLife (PMC11684786): <element-citation publication-type="data"> inside a paragraph
    let xml = r#"<article><body><sec><title>Text</title><p>Text.</p></sec></body><back><sec sec-type="data-availability"><title>Data availability</title><p>The following dataset was generated:</p><p><element-citation publication-type="data" id="dataset1"><person-group person-group-type="author">
<name><surname>Bosch</surname><given-names>PS</given-names></name>
<name><surname>Cho</surname><given-names>B</given-names></name>
</person-group><year>2024</year><data-title>Flamingo participates in multiple models of cell competition</data-title><source>ArrayExpress</source><pub-id pub-id-type="accession" xlink:href="https://www.ebi.ac.uk/biostudies/bioimages/studies/S-BIAD1513" xmlns:xlink="http://www.w3.org/1999/xlink">S-BIAD1513</pub-id></element-citation></p></sec></back></article>"#;
    let html = jats_html(xml);
    assert!(
        html.contains("<p>Bosch PS, Cho B. 2024. Flamingo participates in multiple models of cell competition. <em>ArrayExpress</em>. S-BIAD1513.</p>"),
        "{html}"
    );
}

/// DOIs in the text are links: on their own, after "doi:" or as a doi.org address; not one already
/// linked, the end of another address, closing punctuation or an unbalanced bracket.
#[test]
fn dois_in_the_text_are_links() {
    let l = epub::link_dois;
    assert_eq!(
        l("<p>Correction to: <em>Scientific Reports</em> 10.1038/s41598-024-62405-4, published online 21 May 2024</p>"),
        "<p>Correction to: <em>Scientific Reports</em> <a href=\"https://doi.org/10.1038/s41598-024-62405-4\">10.1038/s41598-024-62405-4</a>, published online 21 May 2024</p>"
    );
    assert_eq!(
        l("<li>Ann Math Stat 23(2):193–212. https://doi.org/10.1214/aoms/1177729437</li>"),
        "<li>Ann Math Stat 23(2):193–212. <a href=\"https://doi.org/10.1214/aoms/1177729437\">https://doi.org/10.1214/aoms/1177729437</a></li>"
    );
    assert_eq!(
        l("<p>(doi: 10.1016/0006-8993(85)90345-0).</p>"),
        "<p>(<a href=\"https://doi.org/10.1016/0006-8993(85)90345-0\">doi: 10.1016/0006-8993(85)90345-0</a>).</p>"
    );
    // (a zero-width space a PDF left in it stays in the text, not in the address)
    assert!(l("<li>Commun Biol 4(1):947. 10.1038/s42003-\u{200B}021-02482-7</li>").contains("href=\"https://doi.org/10.1038/s42003-021-02482-7\""));
    for unchanged in [
        "<p><a href=\"https://doi.org/10.1/x\">doi:10.1/x</a></p>",
        "<p>see https://www.biorxiv.org/content/10.1101/2021.06.04.447052v1 here</p>",
        "<p>10.5 mg/kg and 10.25/30 mm</p>",
        "<p>an old Wiley DOI 10.1002/(SICI)1097-4636(199912)47:4&lt;146::AID-YEA24&gt;3.0.CO;2-E</p>",
    ] {
        assert_eq!(l(unchanged), unchanged);
    }
}

/// A formatted reference's journal is in italics, as printed; a supplementary file the XML names
/// only by its file name links to PMC's copy (or shows no file name at all).
#[test]
fn jats_reference_sources_in_italics_and_supplementary_files_linked() {
    let xml = br#"<article><front><article-meta><article-id pub-id-type="pmcid">PMC7963486</article-id>
<title-group><article-title>T</article-title></title-group></article-meta></front><body><sec><title>Results</title>
<p>Text.</p><supplementary-material id="supp1"><label>Supplementary file 1.</label><caption><title>Distances.</title></caption>
<media xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="elife-63167-supp1.xlsx"/></supplementary-material></sec></body>
<back><ref-list><title>References</title><ref id="r1"><mixed-citation publication-type="journal">Abadi M, Agarwal A. 2015. TensorFlow. <source>Nature Methods</source> <volume>12</volume>:1-2.</mixed-citation></ref></ref-list></back></article>"#;
    let doc = xml::parse(xml).unwrap();
    let none = std::collections::HashMap::new();
    let mut conv = jats::JatsConverter::new(doc.root(), &none);
    let html: String = conv.chapters().iter().map(|c| c.html.clone()).collect();
    assert!(html.contains("<em>Nature Methods</em>"), "{html}");
    assert!(
        html.contains("<a href=\"https://pmc.ncbi.nlm.nih.gov/articles/PMC7963486/bin/elife-63167-supp1.xlsx\">elife-63167-supp1.xlsx</a>"),
        "{html}"
    );
    let no_pmc = String::from_utf8_lossy(xml).replace(r#"<article-id pub-id-type="pmcid">PMC7963486</article-id>"#, "");
    let doc = xml::parse(no_pmc.as_bytes()).unwrap();
    let mut conv = jats::JatsConverter::new(doc.root(), &none);
    let html: String = conv.chapters().iter().map(|c| c.html.clone()).collect();
    assert!(!html.contains("supp1.xlsx"), "{html}");
    assert!(html.contains("Supplementary file 1."));
}

/// Markup a page or XML file puts inside its MathML (or an arXiv figure's SVG) must not reach the
/// reading view as anything that runs: scripts, event attributes, links to javascript: or data:,
/// external resources, or HTML smuggled in through <mtext> or <foreignObject>.
fn assert_inert(html: &str) {
    let lower = html.to_lowercase();
    for bad in ["<script", "onerror", "onclick", "onload", "onmouseover", "javascript:", "data:text", "<img", "<iframe", "<image", "<a ", "href=", "src=", "<animate", "<set", " style=", "altimg", "<mglyph"] {
        assert!(!lower.contains(bad), "{bad} in {html}");
    }
}

const NASTY_MATH: &str = r#"<math display="block" alttext="x" onload="alert(0)" href="javascript:alert(0)"><semantics><mrow><mi onclick="alert(1)" href="javascript:alert(1)" style="background:url(https://tracker.example/x)" mathvariant="bold">x</mi><mo stretchy="false">=</mo><mtext><img src="https://tracker.example/p.png" onerror="alert(2)"/><span>text</span></mtext><mglyph src="https://tracker.example/g.png"/><maction actiontype="statusline"><mn>1</mn><mtext>s</mtext></maction><script>alert(3)</script><mstyle displaystyle="true" xlink:href="data:text/html,x"><mn>2</mn></mstyle><iframe src="javascript:alert(4)"></iframe></mrow><annotation-xml encoding="text/html"><script>alert(5)</script></annotation-xml></semantics></math>"#;

fn assert_math_kept(html: &str) {
    assert!(html.contains("<mi mathvariant=\"bold\">x</mi>"), "{html}");
    assert!(html.contains("<mo stretchy=\"false\">=</mo>"), "{html}");
    assert!(html.contains("text"), "{html}");
    assert!(html.contains("<mn>1</mn>"), "{html}");
    assert!(html.contains("<mstyle displaystyle=\"true\"><mn>2</mn></mstyle>"), "{html}");
    assert!(!html.contains("alert"), "{html}");
}

#[test]
fn webpage_mathml_is_inert() {
    let doc = html::parse(&format!("<html><body><p>{NASTY_MATH}</p></body></html>"));
    let m = doc.root().first_descendant("math").unwrap();
    let out = webpage::mathml(m, true);
    assert_inert(&out);
    assert_math_kept(&out);
}

#[test]
fn arxiv_mathml_and_svg_are_inert() {
    let html = format!(
        r##"<!DOCTYPE html><html><head><title>x</title></head><body><article class="ltx_document">
<h1 class="ltx_title ltx_title_document">A Paper</h1>
<section id="S1" class="ltx_section"><h2 class="ltx_title ltx_title_section">Intro</h2>
<div id="S1.p1" class="ltx_para"><p class="ltx_p">See {NASTY_MATH}.</p>
<p class="ltx_p"><svg onload="alert(6)" width="10" height="10" viewBox="0 0 10 10"><script>alert(7)</script><g fill="#000" style="fill:url(https://tracker.example/s)"><path d="M0 0L10 10" stroke="black" onmouseover="alert(8)"/><a href="javascript:alert(9)"><text x="1" y="2">label</text></a><animate attributeName="href" to="javascript:alert(10)"/><set attributeName="onclick" to="alert(11)"/><image href="https://tracker.example/i.png"/><use href="#p1"/><use href="https://tracker.example/u.svg#x"/><foreignObject width="5" height="5"><span class="ltx_text">fo <b>bold</b></span><img src="x" onerror="alert(12)"/><iframe src="javascript:alert(13)"></iframe></foreignObject></g></svg></p></div>
</section></article></body></html>"##
    );
    let doc = arxiv::parse(&html).unwrap();
    let mut conv = arxiv::ArxivConverter::new(&doc, url::Url::parse("https://arxiv.org/html/0000.00000/").unwrap());
    let chs = conv.chapters(&PaperMeta::default());
    let all: String = chs.iter().map(|c| c.html.clone()).collect();
    // the same-document reference stays (it is checked separately)
    assert!(all.contains(r##"<use href="#p1"/>"##), "{all}");
    let all = all.replace(r##"<use href="#p1"/>"##, "<use/>");
    assert_inert(&all);
    assert_math_kept(&all);
    assert!(all.contains("<path d=\"M0 0L10 10\" stroke=\"black\"/>"), "{all}");
    assert!(all.contains("label") && all.contains("fo ") && all.contains("bold"), "{all}");
}

#[test]
fn jats_mathml_is_inert() {
    let math = NASTY_MATH.replace("<math ", "<mml:math ").replace("</math>", "</mml:math>");
    let xml = format!(
        r#"<article xmlns:mml="http://www.w3.org/1998/Math/MathML" xmlns:xlink="http://www.w3.org/1999/xlink"><front><article-meta><title-group><article-title>T</article-title></title-group></article-meta></front><body><sec><title>Intro</title><p>See <inline-formula>{math}</inline-formula> and <ext-link ext-link-type="uri" xlink:href="javascript:alert(14)">this</ext-link> and <ext-link xlink:href="httpx:alert(15)">that</ext-link>.</p><disp-formula>{math}</disp-formula></sec></body></article>"#
    );
    let html = jats_html(&xml);
    assert_inert(&html);
    assert_math_kept(&html);
}
