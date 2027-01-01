//! PDF analysis tests. The layout tests feed synthetic pages to the analyser and need nothing
//! else; the end-to-end tests generate a small PDF and need PDFium, so they are `#[ignore]`d:
//! `PDFIUM_PATH=/path/to/libpdfium.dylib cargo test pdf -- --ignored`.

use super::layout::*;
use super::*;

fn line(text: &str, page: usize, x0: f64, y0: f64, size: f64) -> PLine {
    let w = 0.5 * size * text.chars().count() as f64;
    PLine {
        text: text.into(),
        bbox: R::new(x0, y0, x0 + w, y0 + size * 1.2),
        size,
        bold: 0.0,
        math: 0.0,
        spans: vec![Span { text: text.into(), ..Default::default() }],
        page,
        cmr: 0.0,
        mono: 0.0,
        tag_split: false,
    }
}

fn bold(mut l: PLine) -> PLine {
    l.bold = 1.0;
    l.spans.iter_mut().for_each(|s| s.bold = true);
    l
}

/// Wrapped body text: `n` lines of about `width_chars` characters starting at `y`.
fn para(words: &str, page: usize, x0: f64, y: f64, n: usize, width_chars: usize) -> Vec<PLine> {
    let mut out = Vec::new();
    let all: Vec<&str> = words.split(' ').collect();
    let mut k = 0;
    for i in 0..n {
        let mut s = String::new();
        while s.chars().count() < width_chars {
            if !s.is_empty() {
                s.push(' ');
            }
            s += all[k % all.len()];
            k += 1;
        }
        if i == n - 1 {
            s.push('.');
        }
        out.push(line(&s, page, x0, y + i as f64 * 12.0, 10.0));
    }
    out
}

struct White;
impl Renderer for White {
    fn render(&mut self, _page: usize, r: R, scale: f64) -> Option<image::RgbImage> {
        let (w, h) = ((r.w() * scale).round() as u32, (r.h() * scale).round() as u32);
        Some(image::RgbImage::from_pixel(w.max(1), h.max(1), image::Rgb([255, 255, 255])))
    }
}

const LOREM: &str = "the quick brown fox jumps over the lazy dog while seven wizards quietly judge boxing matches";

fn sample_pages() -> Vec<Page> {
    let mut p1 = vec![
        bold(line("A Tiny Test Paper About Boxes", 0, 150.0, 80.0, 18.0)),
        line("Ada Lovelace and Alan Turing", 0, 200.0, 110.0, 11.0),
        bold(line("Abstract", 0, 72.0, 150.0, 11.0)),
    ];
    p1.extend(para(LOREM, 0, 72.0, 170.0, 4, 90));
    p1.push(bold(line("1 Introduction", 0, 72.0, 240.0, 12.0)));
    p1.extend(para(LOREM, 0, 72.0, 260.0, 5, 90));
    p1.push(line("1", 0, 300.0, 760.0, 9.0)); // page number
    let mut p2 = vec![bold(line("2 Methods", 1, 72.0, 72.0, 12.0))];
    p2.extend(para(LOREM, 1, 72.0, 92.0, 3, 90));
    p2.push(line("Figure 1. A grey box drawn as a vector rectangle.", 1, 150.0, 300.0, 9.0));
    p2.push(bold(line("References", 1, 72.0, 340.0, 12.0)));
    p2.push(line("1. Someone. A paper. Journal 2020.", 1, 72.0, 360.0, 10.0));
    let mut g2 = PageGraphics::default();
    g2.drawings.push(R::new(150.0, 140.0, 400.0, 290.0));
    vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p2, graphics: g2 },
    ]
}

fn analyse(pages: Vec<Page>) -> (Vec<Para>, f64) {
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages, &mut r, &log);
    let paras = an.analyze();
    (paras, an.body_size)
}

#[test]
fn join_lines_dehyphenates() {
    assert_eq!(join_lines(["exam-", "ple text"]), "example text");
    assert_eq!(join_lines(["A-", "B"]), "A-B");
    assert_eq!(join_lines(["and/", "or", "  ", "more"]), "and/or more");
    assert_eq!(join_lines(["well -", "known"]), "well - known");
}

#[test]
fn styled_marks_scripts_and_styles() {
    let mut l1 = line("E = mc2 and fo-", 0, 0.0, 0.0, 10.0);
    l1.spans = vec![
        Span { text: "E = mc".into(), ..Default::default() },
        Span { text: "2".into(), sup: true, ..Default::default() },
        Span { text: " and ".into(), ..Default::default() },
        Span { text: "fo-".into(), italic: true, ..Default::default() },
    ];
    let mut l2 = line("cus & <done>", 0, 0.0, 12.0, 10.0);
    l2.spans = vec![
        Span { text: "cus".into(), italic: true, ..Default::default() },
        Span { text: " & <done>".into(), bold: true, ..Default::default() },
    ];
    let p = Para::new(vec![l1, l2], 0, Kind::Text);
    assert_eq!(styled(&p), "E = mc<sup>2</sup> and <em>fo</em><em>cus</em> <strong>&amp; &lt;done&gt;</strong>");
}

#[test]
fn similar_titles() {
    assert!(similar("Attention Is All You Need", "attention is all you need."));
    assert!(!similar("Short", "Other"));
    assert!(similar("A long title that is quite long indeed", "A long title that is quite long indeed: with subtitle"));
}

#[test]
fn layout_classifies_title_headings_figures() {
    let (paras, body) = analyse(sample_pages());
    assert_eq!(body, 10.0);
    let kinds: Vec<(Kind, String)> = paras.iter().map(|p| (p.kind, p.text().chars().take(20).collect())).collect();
    let find = |k: Kind| kinds.iter().filter(|x| x.0 == k).map(|x| x.1.clone()).collect::<Vec<_>>();
    assert_eq!(find(Kind::Title), vec!["A Tiny Test Paper Ab"]);
    assert_eq!(find(Kind::Heading), vec!["Abstract", "1 Introduction", "2 Methods", "References"]);
    assert_eq!(find(Kind::Figure).len(), 1);
    assert_eq!(find(Kind::Caption), vec!["Figure 1. A grey box"]);
    // the page number is noise, the author line front matter
    assert!(!kinds.iter().any(|x| x.1 == "1"));
    assert_eq!(find(Kind::Front), vec!["Ada Lovelace and Ala"]);
    let h: Vec<usize> = paras.iter().filter(|p| p.kind == Kind::Heading).map(|p| p.level).collect();
    assert_eq!(h, vec![1, 1, 1, 1]);
}

#[test]
fn assemble_builds_chapters_with_figure_and_caption() {
    let (paras, body) = analyse(sample_pages());
    let opts = Options { offline: true, ..Default::default() };
    let book = assemble(paras, PaperMeta::default(), &PaperMeta::default(), body, &opts).unwrap();
    let titles: Vec<&str> = book.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, vec!["Abstract", "1 Introduction", "2 Methods", "References"]);
    assert_eq!(book.meta.title, "A Tiny Test Paper About Boxes");
    assert_eq!(book.meta.affiliations_html, "<p>Ada Lovelace and Alan Turing</p>");
    assert_eq!(book.images.len(), 1);
    assert_eq!(book.images[0].file_name, "p2-figure1.png");
    let methods = &book.chapters[2].html;
    assert!(methods.contains(
        "<figure><img src=\"../images/p2-figure1.png\" alt=\"Figure\"/><figcaption>Figure 1. A grey box drawn as a vector rectangle.</figcaption></figure>"
    ));
    assert!(!methods.contains("<p class=\"caption\">"));
    assert_eq!(book.source_label, "PDF (layout analysis)");
}

#[test]
fn two_columns_are_read_left_then_right() {
    let mut lines = Vec::new();
    for i in 0..20 {
        let y = 100.0 + 12.0 * i as f64;
        lines.push(line(&format!("left column line number {i:02} with some more words here"), 0, 50.0, y, 10.0));
        lines.push(line(&format!("right column line number {i:02} with some more words here"), 0, 320.0, y, 10.0));
    }
    for l in lines.iter_mut() {
        l.bbox.x1 = l.bbox.x0 + 240.0; // fit the column
    }
    let page = Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() };
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(vec![page.clone()], &mut r, &log);
    let paras = an.paragraphs(0, page.lines.clone(), vec![]);
    let all = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join(" | ");
    let l19 = all.find("left column line number 19").unwrap();
    let r00 = all.find("right column line number 00").unwrap();
    assert!(l19 < r00, "{all}");
}

#[test]
fn running_heads_are_noise() {
    let mut pages = Vec::new();
    for p in 0..4 {
        let mut lines = vec![line("Journal of Tests 12 (2024) 1-10", p, 72.0, 30.0, 8.0)];
        // (each page its own text: the same line at the same height on every page is furniture)
        let text = format!("{} {LOREM}", ["Alpha", "Beta", "Gamma", "Delta"][p]);
        lines.extend(para(&text, p, 72.0, 100.0, 5, 90));
        pages.push(Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() });
    }
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(pages.clone(), &mut r, &log);
    assert!(an.is_noise(&pages[2].lines[0]));
    assert!(!an.is_noise(&pages[2].lines[1]));
}

/// A foot in body type at 84% of the page (SportRxiv's "… is free to access, but not to run"), the
/// same words at the same height on every page: noise. The body's lines are not.
#[test]
fn a_foot_in_body_type_at_the_same_height_is_noise() {
    let mut pages = Vec::new();
    for p in 0..4 {
        let text = format!("{} {LOREM}", ["Alpha", "Beta", "Gamma", "Delta"][p]);
        let mut lines = para(&text, p, 72.0, 100.0, 5, 90);
        lines.push(line(&format!("SportRxiv is free to access, but not to run. Please consider {}", p + 2), p, 260.0, 668.3, 10.0));
        pages.push(Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() });
    }
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(pages.clone(), &mut r, &log);
    let foot = pages[2].lines.last().unwrap();
    assert!(an.is_noise(foot));
    assert!(!an.is_noise(&pages[2].lines[0]));
}

/// A running foot set a little inside the usual margin band (at 89% of a page with wide margins)
/// is noise too, when it stands at the same height on many pages; a body line is not.
#[test]
fn running_feet_a_little_inside_the_margin_are_noise() {
    let mut pages = Vec::new();
    for p in 0..5 {
        let mut lines = para(LOREM, p, 108.0, 100.0, 5, 90);
        lines.push(line("Journal of Applied Clinical Medical Physics, Vol. 5, No. 4, Fall 2004", p, 108.0, 707.0, 8.0));
        lines.push(line("This last paragraph of the page ends on a line near its foot.", p, 108.0, 690.0 - 3.0 * p as f64, 10.0));
        pages.push(Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() });
    }
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(pages.clone(), &mut r, &log);
    assert!(an.is_noise(&pages[2].lines[5]));
    assert!(!an.is_noise(&pages[2].lines[6]));
    assert!(!an.is_noise(&pages[2].lines[1]));
}

/// The title is not the article type set above it in the same type ("Research Article"), nor a
/// journal's one-word logo in larger type ("crossm") or its name over the article type ("BMC
/// Neurology" / "Proceedings"), and an article type set as the title's first line is not part of it
/// ("Clinical Study" / "Risk Factors at Birth…"); a title of one word alone is still the title.
#[test]
fn the_title_is_not_the_article_type_or_a_logo() {
    let title_of = |p1: Vec<PLine>| {
        let mut lines = p1;
        lines.extend(para(LOREM, 0, 72.0, 300.0, 8, 90));
        let p2 = Page { width: 612.0, height: 792.0, lines: para(LOREM, 1, 72.0, 100.0, 8, 90), graphics: PageGraphics::default() };
        let (paras, _) = analyse(vec![Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() }, p2]);
        paras.iter().filter(|p| p.kind == Kind::Title).map(|p| p.text()).collect::<Vec<_>>()
    };
    assert_eq!(
        title_of(vec![
            line("Research Article", 0, 51.0, 136.0, 18.0),
            bold(line("Sensitivity of Beech Trees to Global Change", 0, 51.0, 170.0, 18.0)),
            line("Algirdas Augustaitis and Dalia Jasineviciene", 0, 87.0, 230.0, 12.0),
        ]),
        vec!["Sensitivity of Beech Trees to Global Change"]
    );
    assert_eq!(
        title_of(vec![
            line("crossm", 0, 505.0, 69.0, 26.0),
            bold(line("Hacking the Cell: Network Intrusion by E1A", 0, 42.0, 133.0, 18.0)),
        ]),
        vec!["Hacking the Cell: Network Intrusion by E1A"]
    );
    assert_eq!(
        title_of(vec![
            line("Clinical Study", 0, 51.0, 136.0, 18.0),
            line("Risk Factors at Birth for Brachial Plexus Injury", 0, 51.0, 158.0, 18.0),
        ]),
        vec!["Risk Factors at Birth for Brachial Plexus Injury"]
    );
    // the journal's name in the masthead, the article type, then the title
    assert_eq!(
        title_of(vec![
            bold(line("BMC Neurology", 0, 55.0, 35.0, 24.0)),
            line("Proceedings", 0, 55.0, 87.0, 14.0),
            bold(line("ADDME: Avoiding Drug Development Mistakes Early", 0, 55.0, 105.0, 16.0)),
            line("Katya Tsaioun and Michel Bottlaender", 0, 55.0, 140.0, 11.0),
        ]),
        vec!["ADDME: Avoiding Drug Development Mistakes Early"]
    );
    // a title of one word under the article type (a logo is a word at the top of the page)
    assert_eq!(
        title_of(vec![
            line("ARTICLE", 0, 44.0, 129.0, 14.0),
            line("TriQuinoline", 0, 44.0, 170.0, 24.0),
            bold(line("1 Introduction", 0, 72.0, 280.0, 12.0)),
        ]),
        vec!["TriQuinoline"]
    );
}

/// A paragraph that stops in the middle of a word goes on in the next one that starts in lower
/// case, past a figure's title and legend set as text between them ("… and possi-" / "bility …").
#[test]
fn a_word_broken_across_a_figures_text_is_joined() {
    let long = "Patients were told about the reason for the procedure, how it is done, its risks and its benefits, and possi-";
    let paras = vec![
        Para::new(vec![line(long, 0, 72.0, 600.0, 10.0)], 0, Kind::Text),
        Para::new(vec![line("Figure 1", 0, 300.0, 100.0, 9.0)], 1, Kind::Caption),
        Para::new(vec![line("Flow chart of the study design", 1, 300.0, 120.0, 10.0)], 1, Kind::Text),
        Para::new(vec![line("Flow chart of the study design: In the written group, patients read it first.", 1, 300.0, 400.0, 10.0)], 1, Kind::Text),
        Para::new(vec![line("bility of receiving a hypnotic drug during the endoscopy.", 1, 72.0, 72.0, 10.0)], 1, Kind::Text),
    ];
    let book = assemble(paras, PaperMeta::default(), &PaperMeta::default(), 10.0, &Options { offline: true, ..Default::default() }).unwrap();
    let html: String = book.chapters.iter().map(|c| c.html.clone()).collect();
    assert!(html.contains("and possibility of receiving a hypnotic drug"), "{html}");
}

#[test]
fn detached_figure_labels_do_not_join_body_paragraphs() {
    let p = |text, page, size, kind| Para::new(vec![line(text, page, 72.0, 100.0, size)], page, kind);
    let paras = vec![
        p("The cells were measured at a", 0, 10.0, Kind::Text),
        p("Figure 1. Measurements of", 1, 8.0, Kind::Caption),
        Para::new(vec![line("cells in culture.", 1, 72.0, 110.0, 8.0)], 1, Kind::Text),
        p("(A) Measured fluorescence.", 1, 8.0, Kind::Text),
        Para::new(
            vec![line("d", 1, 72.0, 100.0, 10.0), line("e", 1, 72.0, 120.0, 10.0), line("f", 1, 72.0, 140.0, 10.0)],
            1,
            Kind::Text,
        ),
        p("npg", 1, 10.0, Kind::Text),
        p("range of temperatures.", 2, 10.0, Kind::Text),
        p("The summation stops at", 4, 10.0, Kind::Text),
        p("k", 4, 10.0, Kind::Text),
        p("Mitochondrial metabolism is central to", 5, 10.0, Kind::Text),
        p("Key", 5, 8.0, Kind::Text),
        p("astrocytes and glia.", 6, 10.0, Kind::Text),
    ];
    let book = assemble(paras, PaperMeta::default(), &PaperMeta::default(), 10.0, &Options { offline: true, ..Default::default() }).unwrap();
    let html: String = book.chapters.iter().map(|c| c.html.clone()).collect();
    assert!(html.contains("<p>The cells were measured at a range of temperatures.</p>"), "{html}");
    assert!(html.contains("<p>The summation stops at k</p>"), "{html}");
    assert!(html.contains("<p>Mitochondrial metabolism is central to astrocytes and glia.</p>"), "{html}");
    assert!(html.contains("<p>Key</p>"), "{html}");
    assert!(html.contains("Figure 1. Measurements of cells in culture."), "{html}");
    assert!(html.contains("<p>d e f</p>") && html.contains("<p>npg</p>"), "{html}");
}

/// A thesis's cover with its title and author printed over a picture that fills most of the page
/// (a violin behind the title): the picture is a backdrop, and the title and author are read as text.
#[test]
fn a_title_over_a_cover_picture_is_the_title() {
    let p1 = vec![
        line("UMEÅ UNIVERSITET", 0, 250.0, 60.0, 12.0),
        line("Avmystifiering av stämspel på fiol", 0, 113.0, 267.0, 26.0),
        line("Verktyg att använda för improviserat stämspel utan", 0, 123.0, 329.0, 16.0),
        line("referenser till musikteori eller harmonilära", 0, 155.0, 356.0, 16.0),
        line("Anders Mattson", 0, 253.0, 418.0, 13.0),
        line("Uppsats, 15 hp", 0, 272.0, 765.0, 8.0),
        line("Vt 2023", 0, 284.0, 785.0, 8.0),
    ];
    let mut g1 = PageGraphics::default();
    g1.images.push(R::new(80.0, 90.0, 520.0, 700.0));
    let mut p2 = vec![bold(line("Sammanfattning", 1, 72.0, 72.0, 14.0))];
    p2.extend(para(LOREM, 1, 72.0, 100.0, 12, 90));
    let mut p3 = vec![bold(line("Inledning", 2, 72.0, 72.0, 14.0))];
    p3.extend(para(LOREM, 2, 72.0, 100.0, 30, 90));
    let pages = vec![
        Page { width: 595.0, height: 842.0, lines: p1, graphics: g1 },
        Page { width: 595.0, height: 842.0, lines: p2, graphics: PageGraphics::default() },
        Page { width: 595.0, height: 842.0, lines: p3, graphics: PageGraphics::default() },
    ];
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages, &mut r, &log);
    let paras = an.analyze();
    let info = DocInfo { title: "Microsoft Word - Anders Mattson Slutsemin C-kurs.docx".into(), ..Default::default() };
    let m = an.meta_guess(&paras, &info, || None);
    assert_eq!(m.title, "Avmystifiering av stämspel på fiol");
    assert_eq!(m.authors, vec!["Anders Mattson".to_string()]);
}

/// A thesis's printed contents ("Innehåll", each page number set apart by a tab) is left out of
/// its reading view, and its entries are no headings.
#[test]
fn a_papers_contents_page_is_left_out() {
    let mut p1 = vec![bold(line("Sammanfattning", 0, 72.0, 72.0, 14.0))];
    p1.extend(para(LOREM, 0, 72.0, 100.0, 12, 90));
    let mut p2 = vec![bold(line("Innehåll", 1, 72.0, 72.0, 14.0))];
    for (i, (entry, page)) in [("Inledning", "1"), ("Syfte", "3"), ("Metod", "8"), ("Deltagare och förberedelser", "10"), ("Resultat och analys", "26"), ("Diskussion och konklusion", "36"), ("Källförteckning", "40")].iter().enumerate() {
        let y = 100.0 + 16.0 * i as f64;
        p2.push(line(entry, 1, 72.0, y, 11.0));
        p2.push(line(page, 1, 500.0, y, 11.0));
    }
    let mut p3 = vec![bold(line("Inledning", 2, 72.0, 72.0, 14.0))];
    p3.extend(para(LOREM, 2, 72.0, 100.0, 30, 90));
    let pages = vec![
        Page { width: 595.0, height: 842.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 595.0, height: 842.0, lines: p2, graphics: PageGraphics::default() },
        Page { width: 595.0, height: 842.0, lines: p3, graphics: PageGraphics::default() },
    ];
    let (paras, _) = analyse(pages);
    let all = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join(" | ");
    assert!(!all.contains("Innehåll") && !all.contains("Syfte") && !all.contains("Källförteckning"), "{all}");
    assert!(all.contains("Inledning") && all.contains("quick brown fox"), "{all}");
}

/// A title in the PDF's document info that is the typesetter's file name is no title.
#[test]
fn file_names_are_no_titles() {
    let pages = sample_pages();
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages, &mut r, &log);
    let paras = an.analyze();
    for junk in ["1471-2105-5-154.fm", "ppat.1000572 1..15", "Xia et al.indd", "jth_2525 910..917", "Microsoft Word - 100710.docx"] {
        let info = DocInfo { title: junk.into(), ..Default::default() };
        assert_eq!(an.meta_guess(&paras, &info, || None).title, "A Tiny Test Paper About Boxes", "{junk}");
    }
    let info = DocInfo { title: "Redox&#x02010;Responsive Dendrimer Nanogels".into(), ..Default::default() };
    assert_eq!(an.meta_guess(&paras, &info, || None).title, "Redox\u{2010}Responsive Dendrimer Nanogels");
}

#[test]
fn line_end_markers_urls_and_captions() {
    // a hyphenation hyphen taken out (GLUE) joins with nothing; a real one (HARD_HYPHEN) is kept
    assert_eq!(join_lines([format!("ques{GLUE}").as_str(), "tions remain"]), "questions remain");
    assert_eq!(join_lines([format!("scA{GLUE}").as_str(), "TAC-seq"]), "scATAC-seq");
    assert_eq!(join_lines([format!("sample{HARD_HYPHEN}").as_str(), "level data"]), "sample-level data");
    // URLs broken across lines go on without a space
    assert_eq!(join_lines(["see https://doi.org/10.", "1038/nature21350."]), "see https://doi.org/10.1038/nature21350.");
    assert_eq!(join_lines(["at https://doi", ".org/10.1/x"]), "at https://doi.org/10.1/x");
    assert_eq!(join_lines(["Fig. 1.", "Next"]), "Fig. 1. Next");
    assert!(!url_continues("plain text.", "next"));
    // styled HTML follows the same joins and never shows the markers
    let p = Para::new(
        vec![line(&format!("sample{HARD_HYPHEN}"), 0, 0.0, 0.0, 10.0), line(&format!("level ques{GLUE}"), 0, 0.0, 12.0, 10.0), line("tions", 0, 0.0, 24.0, 10.0)],
        0,
        Kind::Text,
    );
    assert_eq!(styled(&p), "sample-level questions");
    assert_eq!(p.text(), "sample-level questions");
    // captions: a label followed by punctuation, a capital or nothing; not running text
    for c in ["Figure 2. Foo", "Fig. 5 | Bar", "Figure 3", "Extended Data Fig. 2 | X", "Figure 1 Overview", "Table S1: x", "Figure 1—The model", "Figure 2 - Overview"] {
        assert!(caption_re().is_match(c), "{c}");
    }
    for c in ["Figure S2G). Top genes", "Fig. 1a and b show", "Figure 2, which", "Figure 4) mapped", "Extended Data Fig. 4a–c). These", "Figs. 3-5 show"] {
        assert!(!caption_re().is_match(c), "{c}");
    }
    // a book's chapter-numbered labels ("Figure 1.2", "Fig. 3.4", "Figure A.1", "Figure S1.2", "Figure 3-4")
    for c in ["Figure 1.2 Regression and classification problems.", "Figure 10.14. Foo", "Fig. 3.4 | Bar", "Figure A.1 Appendix",
              "Figure S1.2: x", "Table 2.1 Results", "Figure 3-4 Title", "Figure 1.4a The model", "Figure 1. Overview", "Box 1.1 Notation", "Figure 10.2 1D convolution with kernel size three."] {
        assert!(caption_re().is_match(c), "{c}");
    }
    // running text that mentions one: not a caption (nor read as "Figure 1" + ". 2 depicts")
    for c in ["Figure 1.2 depicts several regression problems", "Figure 1.4a depicts a model", "Fig. 3.4 shows", "Figure A.1 is",
              "Figures 3.4–3.6 show", "Fig. 4–6) and", "Figure 2.1, which", "Figure 2 3 times"] {
        assert!(!caption_re().is_match(c), "{c}");
    }
    // the label on its own line
    for c in ["FIGURE 1", "Figure 1.2", "Table A.1", "Fig. 3-4", "Table S2"] {
        assert!(super::extract::layout_re::label().is_match(c), "{c}");
    }
    assert!(!super::extract::layout_re::label().is_match("Figure 1.2 depicts"));
}

#[test]
fn hard_hyphens_only_where_the_pdf_tells_soft_ones_apart() {
    let mk = |texts: &[&str]| {
        let lines = texts.iter().enumerate().map(|(i, t)| line(t, 0, 50.0, 100.0 + 12.0 * i as f64, 10.0)).collect();
        vec![Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() }]
    };
    let g = format!("ab{GLUE}");
    let mut pages = mk(&[&g, &g, &g, "sample-", "cd"]);
    mark_hard_hyphens(&mut pages);
    assert_eq!(pages[0].lines[3].text, format!("sample{HARD_HYPHEN}"));
    assert_eq!(pages[0].lines[3].spans[0].text, format!("sample{HARD_HYPHEN}"));
    // no glued lines: the old rule (drop the hyphen before a lowercase letter) stays
    let mut pages = mk(&["sample-", "level"]);
    mark_hard_hyphens(&mut pages);
    assert_eq!(pages[0].lines[0].text, "sample-");
}

#[test]
fn publisher_footers_and_legend_notes_are_noise() {
    let mut lines = para(LOREM, 0, 72.0, 100.0, 8, 90);
    lines.push(line("Cell 190, 1–19, January 21, 2027 © 2026 Elsevier Inc. All rights are reserved.", 0, 72.0, 740.0, 7.0));
    lines.push(line("Jiang et al., 2027, Cell 190, 1–19", 0, 72.0, 752.0, 7.0));
    lines.push(line("(legend continued on next page)", 0, 400.0, 500.0, 7.5));
    lines.push(line("(Legend on next page)", 0, 400.0, 520.0, 7.0));
    let page = Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() };
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(vec![page.clone()], &mut r, &log);
    let n = page.lines.len();
    for l in &page.lines[n - 4..] {
        assert!(an.is_noise(l), "{}", l.text);
    }
    assert!(!an.is_noise(&page.lines[0]));
}

/// Two columns with full-width legends between them, and a left column that runs past the
/// right one: the gutter comes from lines side by side, each band is read left then right.
#[test]
fn two_columns_with_full_width_blocks_read_in_bands() {
    let mut lines = Vec::new();
    let col = |s: &str, x: f64, y: f64| {
        let mut l = line(s, 0, x, y, 10.0);
        l.bbox.x1 = x + 240.0;
        l
    };
    for i in 0..6 {
        let y = 80.0 + 12.0 * i as f64;
        lines.push(col(&format!("top left line {i} with words"), 50.0, y));
        lines.push(col(&format!("top right line {i} with words"), 320.0, y));
    }
    // a full-width legend: as much text as both columns
    for i in 0..8 {
        let mut l = line(&format!("wide legend line {i} that runs across both of the columns of the page"), 0, 50.0, 180.0 + 9.0 * i as f64, 7.5);
        l.bbox.x1 = 560.0;
        lines.push(l);
    }
    for i in 0..6 {
        let y = 280.0 + 12.0 * i as f64;
        lines.push(col(&format!("bottom left line {i} with words"), 50.0, y));
        lines.push(col(&format!("bottom right line {i} with words"), 320.0, y));
    }
    let page = Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() };
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(vec![page.clone()], &mut r, &log);
    let units: Vec<Para> = page.lines.iter().map(|l| Para::new(vec![l.clone()], 0, Kind::Text)).collect();
    let (ordered, cols) = an.order_with_columns(0, units);
    let texts: Vec<String> = ordered.iter().map(|p| p.text()).collect();
    let g = cols[texts.iter().position(|t| t.starts_with("top left line 0")).unwrap()].1;
    assert!(g > 290.0 && g < 320.0, "{g}");
    let pos = |s: &str| texts.iter().position(|t| t.starts_with(s)).unwrap();
    assert!(pos("top left line 5") < pos("top right line 0"));
    assert!(pos("top right line 5") < pos("wide legend line 0"));
    assert!(pos("wide legend line 7") < pos("bottom left line 0"));
    assert!(pos("bottom left line 5") < pos("bottom right line 0"));
}

/// A box across both columns at the top of a page that holds most of its text (Nature Metabolism's
/// "BOX 4 Outstanding questions", in two columns of its own over the page's columns): it is still a
/// box, read whole before the columns under it. Read as plain columns instead, its right half came
/// after the left column's first reference and split the reference list in two.
#[test]
fn a_labelled_box_over_most_of_the_page() {
    let mut lines = Vec::new();
    let col = |s: &str, x: f64, y: f64, w: f64, size: f64| {
        let mut l = line(s, 0, x, y, size);
        l.bbox.x1 = x + w;
        l.bbox.y1 = y + size;
        l
    };
    lines.push(col("BOX 4", 45.0, 55.0, 28.0, 8.0));
    for i in 0..36 {
        let y = 70.0 + 11.0 * i as f64;
        lines.push(col(&format!("box left {i:02} a question about muscle words words"), 48.0, y, 240.0, 8.0));
        lines.push(col(&format!("box right {i:02} a question about muscle words words"), 310.0, y, 240.0, 8.0));
    }
    for i in 0..12 {
        lines.push(col(&format!("body {i:02} the conclusions of the review go on here in words"), 40.0, 480.0 + 11.0 * i as f64, 255.0, 8.5));
    }
    lines.push(col("References", 40.0, 630.0, 60.0, 8.5));
    lines.push(col("1. First, A. A reference about muscle health. Nature 1, 1 (2020).", 40.0, 642.0, 255.0, 7.0));
    for i in 2..15 {
        lines.push(col(&format!("{i}. Author, B. Reference {i} about muscle. Cell 2, 3 (2021)."), 310.0, 480.0 + 11.0 * (i - 2) as f64, 245.0, 7.0));
    }
    let mut graphics = PageGraphics::default();
    graphics.drawings.push(R::new(39.7, 49.0, 561.3, 470.0)); // the box's shading, across both columns
    let page = Page { width: 595.0, height: 792.0, lines, graphics };
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(vec![page.clone()], &mut r, &log);
    let units: Vec<Para> = page.lines.iter().map(|l| Para::new(vec![l.clone()], 0, Kind::Text)).collect();
    let (ordered, _) = an.order_with_columns(0, units);
    let texts: Vec<String> = ordered.iter().map(|p| p.text()).collect();
    let pos = |s: &str| texts.iter().position(|t| t.starts_with(s)).unwrap_or_else(|| panic!("{s} missing"));
    assert!(ordered.iter().filter(|p| p.text().starts_with("box") || p.text() == "BOX 4").all(|p| p.boxed.is_some()), "{texts:?}");
    assert!(ordered.iter().filter(|p| !p.text().starts_with("box") && p.text() != "BOX 4").all(|p| p.boxed.is_none()));
    assert!(pos("box left 35") < pos("box right 00"), "{texts:?}");
    assert!(pos("box right 35") < pos("body 00"), "{texts:?}");
    assert_eq!(pos("2. Author"), pos("1. First") + 1, "{texts:?}");
}

/// Three columns with a narrow gutter, a framed box across the first two (with columns of its
/// own), a full-width figure and a legend in two columns under it: each region is read column by
/// column, the box as one block.
#[test]
fn three_columns_box_and_two_column_legend() {
    let mut lines = Vec::new();
    let col = |s: &str, x: f64, y: f64, w: f64, size: f64| {
        let mut l = line(s, 0, x, y, size);
        l.bbox.x1 = x + w;
        l.bbox.y1 = y + size;
        l
    };
    // the box: two columns of its own, gutter at 200 (the page's first gutter is at 212)
    for i in 0..5 {
        let y = 60.0 + 11.0 * i as f64;
        lines.push(col(&format!("box left {i} words words"), 45.0, y, 150.0, 8.0));
        lines.push(col(&format!("box right {i} words words"), 205.0, y, 170.0, 8.0));
    }
    for i in 0..20 {
        let y = 140.0 + 11.0 * i as f64;
        lines.push(col(&format!("col one {i:02} words words"), 40.0, y, 166.0, 8.5));
        lines.push(col(&format!("col two {i:02} words words"), 218.0, y, 166.0, 8.5));
    }
    for i in 0..27 {
        let y = 60.0 + 11.0 * i as f64;
        lines.push(col(&format!("col three {i:02} words words"), 395.0, y, 166.0, 8.5));
    }
    // a legend in two columns, gutter at 303
    for i in 0..5 {
        let y = 600.0 + 10.0 * i as f64;
        lines.push(col(&format!("legend left {i} words"), 40.0, y, 258.0, 7.0));
        lines.push(col(&format!("legend right {i} words"), 308.0, y, 254.0, 7.0));
    }
    let mut graphics = PageGraphics::default();
    graphics.drawings.push(R::new(40.0, 55.0, 384.0, 118.0)); // the box's frame
    let page = Page { width: 595.0, height: 792.0, lines, graphics };
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(vec![page.clone()], &mut r, &log);
    let mut units: Vec<Para> = page.lines.iter().map(|l| Para::new(vec![l.clone()], 0, Kind::Text)).collect();
    let mut fig = Para::new(vec![], 0, Kind::Figure);
    fig.region = Some(R::new(50.0, 400.0, 550.0, 590.0));
    units.push(fig);
    let (ordered, _) = an.order_with_columns(0, units);
    let texts: Vec<String> = ordered.iter().map(|p| p.text()).collect();
    let pos = |s: &str| texts.iter().position(|t| t.starts_with(s)).unwrap_or_else(|| panic!("{s} missing"));
    assert!(pos("box left 4") < pos("box right 0"), "{texts:?}");
    assert!(pos("box right 4") < pos("col one 00"), "{texts:?}");
    assert!(pos("col one 19") < pos("col two 00"), "{texts:?}");
    assert!(pos("col two 19") < pos("col three 00"), "{texts:?}");
    assert!(pos("col three 26") < pos("legend left 0"), "{texts:?}");
    assert!(pos("legend left 4") < pos("legend right 0"), "{texts:?}");
    for i in 0..4 {
        assert_eq!(pos(&format!("col one {:02}", i + 1)), pos(&format!("col one {i:02}")) + 1);
    }
    let figure = ordered.iter().position(|p| p.kind == Kind::Figure).unwrap();
    assert!(pos("col three 26") < figure && figure < pos("legend left 0"), "{texts:?}");
    assert!(ordered.iter().filter(|p| p.text().starts_with("box")).all(|p| p.boxed.is_some()));
    assert!(ordered.iter().filter(|p| p.text().starts_with("col")).all(|p| p.boxed.is_none()));

    // through the whole analysis: the legend is one caption, the box's lines stay in the box and
    // the page's text reads on
    let (paras, _) = analyse(vec![page]);
    let all: Vec<String> = paras.iter().map(|p| p.text()).collect();
    assert!(all.iter().any(|t| t.starts_with("legend left 0") && t.ends_with("legend right 4 words")), "{all:?}");
}

/// A two-page piece without section headings (the first is "References"): no guessed abstract,
/// and its footer, the same on both pages, is a running foot.
#[test]
fn piece_without_headings_has_no_guessed_abstract() {
    let mut p1 = vec![bold(line("A Tiny Test Paper About Boxes", 0, 72.0, 80.0, 18.0)), line("By Ada Lovelace", 0, 72.0, 110.0, 11.0)];
    p1.extend(para(LOREM, 0, 72.0, 140.0, 12, 90));
    p1.push(line("Journal of Boxes | Volume 3 | 2026 | 101", 0, 72.0, 760.0, 8.0));
    p1.push(line("Check for updates", 0, 450.0, 110.0, 8.0));
    p1.push(line("https://doi.org/10.1234/boxes.5", 0, 400.0, 60.0, 8.0));
    let mut p2 = para(LOREM, 1, 72.0, 72.0, 6, 90);
    p2.push(bold(line("References", 1, 72.0, 160.0, 10.0)));
    p2.push(line("1. Someone. A paper. Journal 2020.", 1, 72.0, 175.0, 10.0));
    p2.push(line("Journal of Boxes | Volume 3 | 2026 | 102", 1, 72.0, 760.0, 8.0));
    let pages = vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p2, graphics: PageGraphics::default() },
    ];
    let (paras, _) = analyse(pages);
    assert!(!paras.iter().any(|p| p.kind == Kind::Abstract));
    assert!(paras.iter().any(|p| p.kind == Kind::Text && p.page == 0 && count(&p.text()) > 500));
    let all = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join(" | ");
    assert!(!all.contains("Journal of Boxes") && !all.contains("Check for updates"), "{all}");
    let doi = paras.iter().find(|p| p.text().starts_with("https://doi.org/")).unwrap();
    assert_eq!(doi.kind, Kind::Front);
}

#[test]
fn summary_page_highlights_are_front_matter() {
    let mut p1 = vec![bold(line("Highlights", 0, 72.0, 100.0, 11.0))];
    p1.extend(para(LOREM, 0, 72.0, 120.0, 3, 60));
    let mut p2 = vec![
        bold(line("A Tiny Test Paper About Boxes", 1, 72.0, 80.0, 18.0)),
        line("Ada Lovelace and Alan Turing", 1, 72.0, 110.0, 11.0),
        bold(line("SUMMARY", 1, 72.0, 150.0, 11.0)),
    ];
    p2.extend(para(LOREM, 1, 72.0, 170.0, 4, 90));
    let pages = vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p2, graphics: PageGraphics::default() },
    ];
    let (paras, _) = analyse(pages);
    let hl = paras.iter().find(|p| p.text() == "Highlights").unwrap();
    assert_eq!(hl.kind, Kind::Front);
    assert!(paras.iter().any(|p| p.kind == Kind::Heading && p.text() == "SUMMARY"));
}

/// Wiley's body font (STIXTwoText) was taken for a math font, so short paragraphs, footnotes and
/// footers became "equations" cropped as images, and pieces of them in two columns were joined into
/// one picture. Running text stays text whatever its fonts say; a real formula is still one; the
/// first page's journal footer, the running feet with "2of11" page numbers and the masthead logo
/// go; an equal-contribution footnote is front matter; a real figure is found.
#[test]
fn prose_in_a_math_font_is_text_and_wiley_furniture_goes() {
    let math = |mut l: PLine| {
        l.math = 1.0;
        l
    };
    let mut pages = Vec::new();
    for p in 0..3 {
        let mut lines = Vec::new();
        if p == 0 {
            lines.push(bold(line("A Tiny Test Paper About Hairpins", p, 54.0, 80.0, 18.0)));
            lines.push(bold(line("1 Introduction", p, 54.0, 280.0, 10.0)));
        }
        // two columns of short paragraphs, the right-hand ones on the middle page in the "math" font
        let y2 = if p == 1 { 400.0 } else { 360.0 };
        for (x, y) in [(54.0, 300.0), (54.0, y2), (314.0, 300.0), (314.0, 360.0)] {
            let m = p == 1 && x > 300.0;
            lines.extend(para(LOREM, p, x, y, 3, 45).into_iter().map(|l| if m { math(l) } else { l }));
        }
        if p == 1 {
            lines.push(math(line("x = a + b", p, 80.0, 352.0, 10.0)));
        }
        let foot = if p % 2 == 1 {
            format!("{}of3 Journal of Tests,2026", p + 1)
        } else {
            format!("Journal of Tests,2026 {}of3", p + 1)
        };
        lines.push(math(line(&foot, p, 54.0, 754.0, 7.0)));
        pages.push(Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() });
    }
    let p0 = &mut pages[0];
    p0.lines.push(math(line("Ada Lovelace and Alan Turing contributed equally to this work.", 0, 54.0, 691.0, 6.0)));
    p0.lines.push(math(line("Journal of Tests, 2026; 32:e70999 https://doi.org/10.1234/t.70999", 0, 54.0, 756.0, 7.0)));
    p0.graphics.drawings.push(R::new(416.0, 42.0, 558.0, 72.0)); // masthead logo
    pages[2].graphics.drawings.push(R::new(150.0, 450.0, 450.0, 640.0));
    pages[2].lines.push(line("FIGURE 1 A grey box drawn as a vector rectangle.", 2, 150.0, 650.0, 8.0));

    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(pages.clone(), &mut r, &log);
    assert!(an.is_noise(pages[0].lines.iter().find(|l| l.text.starts_with("Journal of Tests, 2026;")).unwrap()));
    for (p, page) in pages.iter().enumerate() {
        assert!(an.is_noise(page.lines.iter().find(|l| l.text.contains("of3")).unwrap()), "page {p}");
    }
    let (paras, _) = analyse(pages);
    let eqs: Vec<String> = paras.iter().filter(|p| p.kind == Kind::Equation).map(|p| p.text()).collect();
    assert_eq!(eqs, vec!["x = a + b".to_string()]);
    assert!(paras.iter().filter(|p| p.kind == Kind::Text && p.text().contains("quick brown fox")).count() >= 8);
    let fn_kind = paras.iter().find(|p| p.text().contains("contributed equally")).map(|p| p.kind);
    assert_eq!(fn_kind, Some(Kind::Front));
    let figs: Vec<usize> = paras.iter().filter(|p| p.kind == Kind::Figure).map(|p| p.page).collect();
    assert_eq!(figs, vec![2]);
    assert!(paras.iter().any(|p| p.kind == Kind::Caption && p.text().starts_with("FIGURE 1")));
    assert!(!paras.iter().any(|p| p.text().contains("Journal of Tests")));
}

/// When most of the running text is in a "math" font, it's the body font and marks no formulas.
#[test]
fn math_font_setting_the_body_text_is_no_math_font() {
    let mut lines: Vec<PLine> = para(LOREM, 0, 54.0, 100.0, 20, 45);
    lines.push(line("x = a + b", 0, 80.0, 400.0, 10.0));
    let page = Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() };
    // all of it in the font: it's the body font
    let mut all = vec![page.clone()];
    all[0].lines.iter_mut().for_each(|l| l.math = 1.0);
    clear_math_if_body_font(&mut all, 10.0);
    assert!(all[0].lines.iter().all(|l| l.math == 0.0));
    // a prose line and the formula (a manuscript's symbols in STIX-Regular): the formula keeps it
    let mut few = vec![page];
    few[0].lines[0].math = 1.0;
    few[0].lines.last_mut().unwrap().math = 1.0;
    clear_math_if_body_font(&mut few, 10.0);
    assert_eq!(few[0].lines.last().unwrap().math, 1.0);
}

#[test]
fn prose_is_not_a_formula() {
    assert!(is_prose("the quick brown fox jumps over the lazy dog while seven wizards judge"));
    assert!(is_prose("Chensirong Yue and Changyun Tu contributed equally to this work."));
    assert!(!is_prose("x = a + b"));
    assert!(!is_prose("f(x) = sin x + cos x for all x ∈ R"));
    assert!(!is_prose("L = − ∑ i y i log p i + λ ∥ w ∥ 2 , where λ > 0"));
}

/// GPT-2 paper: a table in the right column between two rules, its caption below, and the running
/// head's rule over both columns just above it. The table is its own column, not the page's top:
/// the running head and the left column stay text.
#[test]
fn column_table_does_not_take_the_running_heads_rule() {
    let mut lines = vec![line("Language Models are Unsupervised Multitask Learners", 0, 192.0, 46.0, 9.0)];
    for k in 0..18 {
        lines.push(line("to infer and perform many different tasks on examples with this type of format and", 0, 55.0, 68.0 + 12.0 * k as f64, 10.0));
    }
    for k in 0..8 {
        lines.push(line("French sentence and its translation", 0, 315.0, 72.0 + 25.0 * k as f64, 9.0));
    }
    lines.push(line("Table 1. Examples of naturally occurring demonstrations of English", 0, 307.0, 303.0, 9.0));
    for k in 0..10 {
        lines.push(line("Common Crawl. Trinh and Le found the best results using a small", 0, 307.0, 340.0 + 12.0 * k as f64, 10.0));
    }
    let mut g = PageGraphics::default();
    g.drawings.push(R::new(55.0, 58.0, 541.0, 58.4)); // the running head's rule
    g.drawings.push(R::new(309.0, 67.0, 540.0, 67.4));
    g.drawings.push(R::new(315.0, 286.0, 534.0, 286.4));
    let page = Page { width: 612.0, height: 792.0, lines, graphics: g };
    let (paras, _) = analyse(vec![page.clone(), page]);
    let table = paras.iter().find(|p| p.kind == Kind::Table).expect("a table");
    let r = table.bbox();
    assert!(r.x0 > 300.0 && r.y0 > 60.0 && r.y1 < 300.0, "{r:?}");
    assert!(paras.iter().any(|p| p.kind == Kind::Text && p.text().starts_with("to infer and perform")));
}

/// Nature's first page: the dates in a box of rules, "Published online" on a shaded strip with the
/// Crossmark badge beside "Check for updates", and the footnote box between two rules at the foot
/// ("A full list of affiliations…", "✉ e-mail: …"), and above the title the masthead's banner.
/// None of it is a figure or a table; the dates and the footnote are front matter, not body text,
/// and the body around them stays.
#[test]
fn first_page_boxes_are_front_matter_not_figures() {
    let mut p1 = vec![
        bold(line("Microglia mediate motor memory decay", 0, 40.0, 110.0, 26.0)),
        bold(line("Ada Lovelace & Alan Turing", 0, 217.0, 240.0, 9.5)),
        line("Received: 15 December 2024", 0, 40.0, 240.0, 8.5),
        line("Accepted: 6 October 2026", 0, 40.0, 260.0, 8.5),
        line("Published online: 17 November 2026", 0, 40.0, 281.0, 8.5),
        line("Check for updates", 0, 52.0, 300.0, 8.5),
    ];
    p1.extend(para(LOREM, 0, 217.0, 302.0, 20, 60).into_iter().map(|mut l| {
        l.size = 10.0;
        l
    }));
    p1.extend(para(LOREM, 0, 40.0, 574.0, 12, 45).into_iter().map(|mut l| {
        l.size = 8.5;
        l
    }));
    p1.push(line("A full list of affiliations appears at the end of the paper.", 0, 40.0, 736.0, 7.5));
    p1.push(line("✉ e-mail: ada@example.org; alan@example.org", 0, 236.0, 736.0, 7.5));
    let mut g = PageGraphics::default();
    g.images.push(R::new(40.0, 76.0, 560.0, 104.0)); // the masthead's banner above the title
    g.images.push(R::new(39.7, 279.9, 171.7, 290.7)); // the strip behind "Published online"
    g.images.push(R::new(39.7, 301.2, 50.6, 310.8)); // the badge
    g.drawings.push(R::new(41.0, 302.0, 49.0, 310.0));
    for y in [256.5, 276.2, 295.7, 315.7] {
        g.drawings.push(R::new(39.7, y, 206.0, y + 0.5));
    }
    g.drawings.push(R::new(39.7, 734.8, 561.3, 735.3)); // the footnote box's rules
    g.drawings.push(R::new(39.7, 754.5, 562.1, 755.0));
    let mut p2 = vec![bold(line("Results", 1, 40.0, 60.0, 11.0))];
    p2.extend(para(LOREM, 1, 40.0, 80.0, 30, 45).into_iter().map(|mut l| {
        l.size = 8.5;
        l
    }));
    let pages = vec![
        Page { width: 595.0, height: 791.0, lines: p1, graphics: g },
        Page { width: 595.0, height: 791.0, lines: p2, graphics: PageGraphics::default() },
    ];
    let (paras, _) = analyse(pages);
    assert!(!paras.iter().any(|p| matches!(p.kind, Kind::Figure | Kind::Table)), "{:?}", paras.iter().map(|p| p.kind).collect::<Vec<_>>());
    for t in ["Published online", "A full list of affiliations", "✉ e-mail"] {
        let k = paras.iter().find(|p| p.text().contains(t)).map(|p| p.kind);
        assert_eq!(k, Some(Kind::Front), "{t}");
    }
    assert!(!paras.iter().any(|p| p.text().contains("Check for updates")));
    let body: usize = paras.iter().filter(|p| p.kind == Kind::Text).map(|p| p.lines.len()).sum();
    assert_eq!(body, 12 + 30);
}

/// An author manuscript's first page: a coloured bar down the left edge ("Europe PMC Funders Author
/// Manuscripts", with its logo) joined by the rules of the header box, and a frame around the
/// abstract. Neither is a figure, and the abstract and body stay text.
#[test]
fn manuscript_side_bar_and_text_frame_are_no_figures() {
    let mut lines = vec![bold(line("G-tract RNA removes Polycomb Repressive Complex 2", 0, 60.0, 80.0, 16.0))];
    lines.extend(para(LOREM, 0, 90.0, 120.0, 12, 80));
    lines.extend(para(LOREM, 0, 90.0, 300.0, 20, 80));
    let mut g = PageGraphics::default();
    g.drawings.push(R::new(18.0, 18.0, 36.0, 720.0)); // the bar
    g.images.push(R::new(20.0, 114.0, 32.0, 126.0)); // its logo
    for r in [R::new(35.5, 18.0, 534.5, 18.2), R::new(35.5, 63.3, 534.5, 63.5), R::new(534.0, 17.5, 534.2, 63.8)] {
        g.drawings.push(r); // the header box
    }
    for r in [R::new(80.0, 112.0, 560.0, 112.2), R::new(80.0, 268.0, 560.0, 268.2), R::new(80.0, 112.0, 80.2, 268.0), R::new(559.8, 112.0, 560.0, 268.0)] {
        g.drawings.push(r); // the abstract's frame
    }
    g.drawings.push(R::new(80.0, 112.0, 84.0, 116.0));
    let page = Page { width: 612.0, height: 792.0, lines, graphics: g };
    let mut other = page.clone();
    other.graphics = PageGraphics::default();
    let (paras, _) = analyse(vec![page, other]);
    assert!(!paras.iter().any(|p| p.page == 0 && p.kind == Kind::Figure), "{:?}", paras.iter().filter(|p| p.kind == Kind::Figure).map(|p| p.bbox()).collect::<Vec<_>>());
    let text_lines: usize = paras.iter().filter(|p| p.page == 0 && matches!(p.kind, Kind::Text | Kind::Abstract)).map(|p| p.lines.len()).sum();
    assert_eq!(text_lines, 32);
}

#[test]
fn first_page_footnotes_of_several_publishers() {
    let small = |t: &str| front_footnote(t, 7.0, 9.0, false);
    for t in [
        "A full list of affiliations appears at the end of the paper. ✉e-mail: a@b.org",
        "* Corresponding author. E-mail address: jane.doe@uni.edu (J. Doe).",
        "*Correspondence: jane.doe@uni.edu",
        "https://doi.org/10.1016/j.cell.2025.01.001 Received 2 May 2024; Received in revised form 1 June 2024; Accepted 3 July 2024",
        "© 2025 The Author(s). Published by Elsevier Inc. This is an open access article under the CC BY license.",
        "To whom correspondence should be addressed. Email: jdoe@pnas.org.",
        "Author contributions: J.D. and A.B. designed research; J.D. performed research.",
        "The authors declare no competing interest.",
        "This article is a PNAS Direct Submission.",
        "Edited by Jane Smith, University of Somewhere; received May 1, 2024; accepted June 2, 2024",
        "†These authors contributed equally to this work.",
        "ORCID: 0000-0002-1825-0097",
        "Open Access This article is licensed under a Creative Commons Attribution 4.0 International License",
        "Correspondence to: J. Doe, Department of Biology, University of X, jdoe@x.edu",
        "Jane Doe, Department of Biology, jdoe@x.edu",
        "Attribution License (http://creativecommons.org/licenses/by/2.0), which permits unrestricted use, distribution, and reproduction in any medium, provided the original work is properly cited.",
    ] {
        assert!(small(t), "{t}");
    }
    // in body type only at the foot of the page, and only if it starts like a footnote
    assert!(front_footnote("*Correspondence: jane.doe@uni.edu", 9.0, 9.0, true));
    assert!(!front_footnote("*Correspondence: jane.doe@uni.edu", 9.0, 9.0, false));
    for t in [
        "Requests for materials should be addressed to jdoe@x.edu, who will share the code.",
        "These authors found that the effect was published in 2019 and accepted widely.",
        "This article is organised as follows. Section 2 describes the data.",
    ] {
        assert!(!front_footnote(t, 9.0, 9.0, true), "{t}");
    }
    // the body's availability statements are never front matter
    assert!(!small("Data availability: the data are available from jdoe@x.edu on request."));
    assert!(!small("Code availability: https://github.com/x/y; questions to jdoe@x.edu"));
    // nor a small legend that just says something
    assert!(!small("Scale bar, 50 μm. Data are presented as the mean ± s.e.m."));
}

/// A figure of panels in rows (Nature's "a b c / d e"), the letters and axis labels between the
/// rows, more than 22 pt apart: one figure, letters inside it, no heading "a b". Two figures with
/// their captions and body text between them stay two.
#[test]
fn figure_panels_with_letters_are_one_figure() {
    let mut lines = para(LOREM, 0, 40.0, 50.0, 4, 90);
    // two rows of three panels, 45 pt apart, their letters (bold, larger than the body) above them
    let mut g = PageGraphics::default();
    for (row, y) in [(0, 120.0), (1, 275.0)] {
        for (col, x) in [40.0, 220.0, 400.0].into_iter().enumerate() {
            // (a chart: its frame and a bar)
            g.drawings.push(R::new(x + 10.0, y, x + 160.0, y + 110.0));
            g.drawings.push(R::new(x + 40.0, y + 50.0, x + 60.0, y + 110.0));
            let letter = ["a", "b", "c", "d", "e", "f"][row * 3 + col];
            lines.push(bold(line(letter, 0, x, y - 16.0, 12.0)));
            lines.push(line("Time (days)", 0, x + 60.0, y + 113.0, 6.5));
        }
    }
    lines.push(bold(line("Fig. 1 | Panels in two rows.", 0, 40.0, 410.0, 7.0)));
    lines.extend(para(LOREM, 0, 40.0, 430.0, 3, 90));
    // a second figure under its own caption and some text
    g.drawings.push(R::new(60.0, 480.0, 300.0, 600.0));
    g.drawings.push(R::new(320.0, 480.0, 540.0, 600.0));
    lines.push(line("Fig. 2 | Another figure.", 0, 40.0, 610.0, 7.0));
    lines.extend(para(LOREM, 0, 40.0, 630.0, 3, 90));
    let page = Page { width: 595.0, height: 791.0, lines, graphics: g };
    let mut other = page.clone();
    other.graphics = PageGraphics::default();
    let (paras, _) = analyse(vec![page, other]);
    let figs: Vec<R> = paras.iter().filter(|p| p.kind == Kind::Figure).map(|p| p.bbox()).collect();
    assert_eq!(figs.len(), 2, "{figs:?}");
    let f1 = figs[0];
    assert!(f1.x0 <= 50.0 && f1.y0 <= 104.0 && f1.x1 >= 560.0 && f1.y1 >= 385.0 && f1.y1 < 410.0, "{f1:?}");
    let f2 = figs[1];
    assert!(f2.y0 >= 470.0 && f2.x0 <= 60.0 && f2.x1 >= 540.0, "{f2:?}");
    assert!(!paras.iter().any(|p| p.page == 0 && p.kind == Kind::Heading));
    assert!(!paras.iter().any(|p| p.page == 0 && p.kind == Kind::Text && (p.text().len() < 4 || p.text().contains("Time"))));
    assert!(paras.iter().any(|p| p.kind == Kind::Caption && p.text().starts_with("Fig. 2")));
}

/// Two figures side by side, each over its own caption, 30 pt apart, are two figures; a framed
/// figure's corners do not pull its legend into the picture.
#[test]
fn figures_side_by_side_stay_two() {
    let mut lines = para(LOREM, 0, 40.0, 50.0, 4, 90);
    let mut g = PageGraphics::default();
    g.drawings.push(R::new(50.0, 120.0, 280.0, 300.0));
    g.drawings.push(R::new(310.0, 120.0, 545.0, 300.0));
    lines.push(line("Figure 6. Precision.", 0, 50.0, 310.0, 9.0));
    lines.push(line("Figure 7. Recall.", 0, 310.0, 310.0, 9.0));
    lines.extend(para(LOREM, 0, 40.0, 340.0, 3, 90));
    // a frame with rounded corners around a picture and its legend
    for (x, y) in [(50.0, 420.0), (541.0, 420.0), (50.0, 716.0), (541.0, 716.0)] {
        g.drawings.push(R::new(x, y, x + 4.0, y + 4.0));
    }
    for r in [R::new(54.0, 420.0, 541.0, 420.2), R::new(54.0, 720.0, 541.0, 720.2), R::new(50.0, 424.0, 50.2, 716.0), R::new(544.8, 424.0, 545.0, 716.0)] {
        g.drawings.push(r);
    }
    g.images.push(R::new(120.0, 430.0, 470.0, 640.0));
    lines.push(line("Figure 8 A framed picture and its legend, which runs on in the frame", 0, 60.0, 660.0, 8.0));
    for k in 1..4 {
        lines.push(line("for more lines of legend text that are not part of the picture above.", 0, 60.0, 660.0 + 12.0 * k as f64, 8.0));
    }
    let page = Page { width: 595.0, height: 791.0, lines, graphics: g };
    let mut other = page.clone();
    other.graphics = PageGraphics::default();
    let (paras, _) = analyse(vec![page, other]);
    let figs: Vec<R> = paras.iter().filter(|p| p.page == 0 && p.kind == Kind::Figure).map(|p| p.bbox()).collect();
    assert_eq!(figs.len(), 3, "{figs:?}");
    assert!(figs.iter().any(|f| f.x1 < 300.0) && figs.iter().any(|f| f.x0 > 290.0), "{figs:?}");
    assert!(figs.iter().all(|f| f.y1 < 655.0), "{figs:?}");
    assert!(paras.iter().any(|p| p.kind == Kind::Caption && p.text().starts_with("Figure 8")));
}

// MARK: - Reference lists

#[test]
fn reference_headings_entries_and_scores() {
    use super::refs::*;
    for h in ["References", "REFERENCES", "6 References", "6. References", "❚ REFERENCES", "■ REFERENCES", "R E F E R E N C E S",
        "Literature Cited", "References and Notes", "Bibliography", "Literatur", "Références", "Referencias", "Reference list"] {
        assert!(is_heading(h), "{h}");
    }
    for h in ["Reference genes", "Literature review", "References 1. Smith J. A paper. 2001", "Results"] {
        assert!(!is_heading(h), "{h}");
    }
    assert_eq!(heading_text("❚ REFERENCES"), "REFERENCES");
    assert_eq!(label("12. Smith JA, Jones B."), Some(12));
    assert_eq!(label("10.Hino K, Hara Y."), Some(10));
    assert_eq!(label("[3] Y. Guo, Y. Fan"), Some(3));
    assert_eq!(label("1 Hanahan D, Weinberg RA."), Some(1));
    assert_eq!(label("2 A. Wang, Y. Xue"), Some(2));
    assert_eq!(label("2010;257:359–66."), None);
    assert_eq!(label("10.1016/j.cell.2011.02.013"), None);
    for a in ["Smith JA, Jones B (2001)", "Smith, J. A., & Jones, B.", "Cryan, J. F. & Dinan, T. G.", "van der Berg, A. (2003)",
        "J. A. Smith, B. Jones,", "Nelson PT, Jicha GA"] {
        assert!(author_start(a), "{a}");
    }
    for a in ["The cells were washed", "In 2010, Smith and colleagues", "Figure 2 shows"] {
        assert!(!author_start(a), "{a}");
    }
    assert!(score("Nelson PT, Jicha GA, Kryscio RJ. Low sensitivity in clinical diagnoses of dementia. J Neurol. 2010;257:359–66.") >= 4);
    assert!(score("[20] S. Mundlos, Clin. Genet. 2009, 76, 123.") >= 3);
    assert!(score("Swanson, L. W. & Lichtman, J. W. From Cajal to connectome and beyond. Annu. Rev. Neurosci. 39, 197–216 (2016).") >= 3);
    // running text with citations is not a reference
    let body = "We found that these cells were more active than in earlier work (Smith et al., 2010; Jones 2012), which suggests that \
                the pathway is also required in vivo, as has been shown for the related kinases in yeast and in flies.";
    assert!(score(body) < 2, "{}", score(body));
}

/// Body pages, then a list of references that would otherwise read as body text.
fn refs_pages(heading: Option<PLine>, entries: &[&str], numbered_body_list: bool) -> Vec<Page> {
    let mut p1 = vec![
        bold(line("A Tiny Test Paper About Boxes", 0, 150.0, 80.0, 18.0)),
        line("Ada Lovelace and Alan Turing", 0, 200.0, 110.0, 11.0),
        bold(line("Abstract", 0, 72.0, 150.0, 11.0)),
    ];
    p1.extend(para(LOREM, 0, 72.0, 170.0, 4, 90));
    p1.push(bold(line("1 Introduction", 0, 72.0, 240.0, 12.0)));
    p1.extend(para(LOREM, 0, 72.0, 260.0, 30, 90));
    let mut p2 = vec![bold(line("2 Methods", 1, 72.0, 72.0, 12.0))];
    p2.extend(para(LOREM, 1, 72.0, 92.0, 20, 90));
    if numbered_body_list {
        // steps of a protocol: numbered, but running text
        for (k, s) in ["1. The samples were thawed on ice and then were washed twice in the buffer that we had made.",
            "2. These were then spun down, which was done at 4 degrees for ten minutes as we had planned.",
            "3. The pellets were resuspended and were kept on ice until they were used in the assay."].iter().enumerate()
        {
            p2.push(line(s, 1, 72.0, 350.0 + 14.0 * k as f64, 10.0));
        }
    }
    p2.extend(para(LOREM, 1, 72.0, 420.0, 10, 90));
    let mut p3 = vec![bold(line("3 Discussion", 2, 72.0, 72.0, 12.0))];
    p3.extend(para(LOREM, 2, 72.0, 92.0, 8, 90));
    let mut y = 220.0;
    if let Some(h) = heading {
        let mut h = h;
        h.page = 2;
        h.bbox = R::new(72.0, y, 72.0 + h.bbox.w(), y + h.bbox.h());
        p3.push(h);
        y += 9.0;
    }
    for e in entries {
        // a hanging indent: the first line at 72, the rest at 84
        // (wrapped lines run to the right edge, the last one ends short)
        let mut chunks: Vec<String> = vec![String::new()];
        for w in e.split(' ') {
            if chunks.last().unwrap().chars().count() > 55 {
                chunks.push(String::new());
            }
            let c = chunks.last_mut().unwrap();
            if !c.is_empty() {
                c.push(' ');
            }
            *c += w;
        }
        let n = chunks.len();
        for (k, c) in chunks.iter().enumerate() {
            let x = if k == 0 { 72.0 } else { 84.0 };
            let mut l = line(c, 2, x, y, 7.5);
            if k + 1 < n {
                l.bbox.x1 = 320.0;
            }
            p3.push(l);
            y += 9.0;
        }
        y += 1.0;
    }
    vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p2, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p3, graphics: PageGraphics::default() },
    ]
}

const NUMBERED_REFS: [&str; 7] = [
    "1. Nelson PT, Jicha GA, Kryscio RJ, Abner EL. Low sensitivity in clinical diagnoses of dementia. J Neurol. 2010;257:359–66.",
    "2. Vann Jones SA, O'Brien JT. The prevalence and incidence of dementia with Lewy bodies. Psychol Med. 2014;44:673–83.",
    "3. McKeith IG, Dickson DW, Lowe J, et al. Diagnosis and management of dementia with Lewy bodies. Neurology. 2005;65:1863–72.",
    "4. Ballard C, Howard R. Neuroleptic drugs in dementia: benefits and harm. Nat Rev Neurosci. 2006;7:492–500.",
    "5. Boeve BF, Silber MH, Ferman TJ. REM sleep behavior disorder in Parkinson's disease. J Geriatr Psychiatry Neurol. 2004;17:146–57.",
    "6. Aarsland D, Perry R, Larsen JP, et al. Neuroleptic sensitivity in Parkinson's disease. J Clin Psychiatry. 2005;66:633–7.",
    "7. Kurlan R, Cummings J, Raman R, Thal L. Quetiapine for agitation or psychosis in patients with dementia. Neurology. 2007;68:1356–63.",
];

fn book_of(pages: Vec<Page>) -> Book {
    let (paras, body) = analyse(pages);
    let opts = Options { offline: true, ..Default::default() };
    assemble(paras, PaperMeta::default(), &PaperMeta::default(), body, &opts).unwrap()
}

fn list_items(html: &str) -> Vec<String> {
    let Some(ol) = html.split("<ol class=\"refs\"").nth(1) else { return vec![] };
    let ol = ol.split("</ol>").next().unwrap();
    ol.split("<li>").skip(1).map(|li| li.split("</li>").next().unwrap().to_string()).collect()
}

/// BMC: "References" in the reference type (no bold font name), on the first line of the list's
/// first paragraph: a References chapter with one list item per entry, none of it body text.
#[test]
fn references_heading_on_the_first_line_of_the_list() {
    let book = book_of(refs_pages(Some(line("References", 0, 72.0, 0.0, 7.5)), &NUMBERED_REFS, false));
    let last = book.chapters.last().unwrap();
    assert_eq!(last.title, "References");
    let items = list_items(&last.html);
    assert_eq!(items.len(), 7, "{}", last.html);
    assert!(items[0].starts_with("1. Nelson PT") && items[0].ends_with("2010;257:359–66."), "{}", items[0]);
    assert!(items[6].starts_with("7. Kurlan R"));
    assert!(!book.chapters.iter().take(book.chapters.len() - 1).any(|c| c.html.contains("Nelson PT")));
}

/// A small bold "References" (smaller than the body, so no heading for the layout analysis), and an
/// ornamented "❚ REFERENCES".
#[test]
fn small_and_ornamented_reference_headings() {
    for h in [bold(line("References", 0, 72.0, 0.0, 7.5)), bold(line("❚ REFERENCES", 0, 72.0, 0.0, 12.0))] {
        let book = book_of(refs_pages(Some(h), &NUMBERED_REFS, false));
        let last = book.chapters.last().unwrap();
        assert!(last.title == "References" || last.title == "REFERENCES", "{}", last.title);
        assert_eq!(list_items(&last.html).len(), 7, "{}", last.html);
    }
}

/// No heading at all (Wiley): the entries themselves make a reference list; entries that share a
/// paragraph are cut at the next number.
#[test]
fn reference_list_without_a_heading() {
    let refs: Vec<String> = NUMBERED_REFS.iter().map(|e| {
        let (n, rest) = e.split_once(". ").unwrap();
        format!("[{n}] {rest}")
    }).collect();
    let refs: Vec<&str> = refs.iter().map(|s| s.as_str()).collect();
    let book = book_of(refs_pages(None, &refs, false));
    let last = book.chapters.last().unwrap();
    assert_eq!(last.title, "References");
    let items = list_items(&last.html);
    assert_eq!(items.len(), 7, "{}", last.html);
    assert!(items[2].starts_with("[3] McKeith IG"));
    let discussion = book.chapters.iter().find(|c| c.title == "3 Discussion").unwrap();
    assert!(!discussion.html.contains("Nelson PT") && discussion.html.contains("<p>"));
}

/// Author–year entries with a hanging indent, two of them run together in one paragraph.
#[test]
fn author_year_entries_are_cut_at_the_hanging_indent() {
    let refs = [
        "Abebe DA, van Bentum S, Suzuki M (2021) Plant death caused by inefficient induction of antiviral R-gene resistance. Plant Physiol 186:1–15.",
        "Akhter MS, Nakahara KS, Masuta C (2021) Resistance induction based on the understanding of molecular interactions. Plant Sci 305:110830.",
        "Alcaide C, Rabadán MP, Gómez P (2020) Implications of mixed viral infections on plant disease ecology. Viruses 12:1–17.",
    ];
    let mut pages = refs_pages(Some(bold(line("References", 0, 72.0, 0.0, 7.5))), &refs, false);
    // the second and third entries in one paragraph (no gap between them)
    let p3 = &mut pages[2].lines;
    let k = p3.iter().position(|l| l.text.starts_with("Alcaide")).unwrap();
    for l in p3[k..].iter_mut() {
        l.bbox.y0 -= 1.0;
        l.bbox.y1 -= 1.0;
    }
    let book = book_of(pages);
    let items = list_items(&book.chapters.last().unwrap().html);
    assert_eq!(items.len(), 3, "{}", book.chapters.last().unwrap().html);
    assert!(items[2].starts_with("Alcaide C"));
}

/// Conservative: a numbered list of protocol steps in the methods is running text, and without
/// a reference list nothing is cut out of the body.
#[test]
fn numbered_steps_in_the_body_are_no_references() {
    let book = book_of(refs_pages(None, &[], true));
    assert!(book.chapters.iter().all(|c| !c.html.contains("class=\"refs\"")));
    assert!(book.chapters.iter().all(|c| c.title != "References"));
    let methods = book.chapters.iter().find(|c| c.title == "2 Methods").unwrap();
    assert!(methods.html.contains("1. The samples were thawed"));
}

#[test]
fn arxiv_stamp_can_come_last_and_beats_a_plain_label() {
    let first = "arXiv:1901.12345\nTitle\nAbstract\nSome text.\narXiv:2101.01234v2  [cs.LG]  5 Jan 2021";
    let doi = quick_doi_text(first, "", "", b"", || None).unwrap();
    assert_eq!(doi, "10.48550/arXiv.2101.01234");
    assert_eq!(super::super::resolver::doi_candidates(&doi)[0].label, "arXiv HTML 2101.01234");
    assert_eq!(arxiv_on_first_page("Abstract\nText\narXiv:hep-th/9901001v12  7 Jan 1999").as_deref(), Some("hep-th/9901001"));
    assert_eq!(arxiv_on_first_page("Title\narXiv: 0704.0001v3\nAuthor").as_deref(), Some("0704.0001"));
    assert_eq!(arxiv_on_first_page("arXiv:2101.01234").as_deref(), Some("2101.01234"));
    assert_eq!(arxiv_on_first_page("arXiv:hep-th/9901001").as_deref(), Some("hep-th/9901001"));
    assert_eq!(arxiv_on_first_page("arXiv:math.GT/0309136v2").as_deref(), Some("math.GT/0309136"));
}

#[test]
fn a_printed_doi_beats_the_arxiv_stamp() {
    let stamp = "arXiv:2101.01234v2 [cs.LG] 5 Jan 2021";
    let journal = "10.1038/nature12373";
    let first = format!("{stamp}\nTitle\nhttps://doi.org/{journal}");
    assert_eq!(quick_doi_text(&first, "", "", b"", || None).as_deref(), Some(journal));
    assert_eq!(quick_doi_text(stamp, journal, "", b"", || None).as_deref(), Some(journal));
    assert_eq!(quick_doi_text(stamp, "", journal, b"", || None).as_deref(), Some(journal));
    assert_eq!(quick_doi_text(stamp, "", "", b"", || Some(journal.into())).as_deref(), Some(journal));
    let xmp = b"<prism:doi>10.1038/nature12373</prism:doi>";
    assert_eq!(quick_doi_text(stamp, "", "", xmp, || None).as_deref(), Some(journal));
}

#[test]
fn a_cited_arxiv_paper_is_not_the_pdf() {
    for first in [
        "Title\nReferences\n[1] Someone. A paper. arXiv:2101.01234v2",
        "References\n[1] Someone. arXiv:hep-th/9901001 7 Jan 1999",
        "Title\nBibliography\narXiv:hep-th/9901001",
        "Title\nAbstract\narXiv:2101.01234 extends this work.",
        "A comment on arXiv:2101.01234",
        "1\n2\n3\n4\n5\n6\n7\n8\narXiv:2101.01234",
        "arXiv:2101.012345",
        "arXiv:hep-th/9901001vX",
    ] {
        assert_eq!(quick_doi_text(first, "", "", b"", || None), None, "{first}");
    }
    let stamp = "arXiv:2101.01234v2 [cs.LG] 5 Jan 2021";
    assert_eq!(quick_doi_text("Title", stamp, stamp, b"", || None), None);
}

#[test]
fn guessed_metadata_keeps_the_unversioned_arxiv_id() {
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(sample_pages(), &mut r, &log);
    let paras = an.analyze();
    let guess = |first: &str| an.meta_guess(&paras, &DocInfo::default(), || quick_doi_text(first, "", "", b"", || None));
    let m = guess("arXiv:hep-th/9901001v2");
    assert_eq!(m.arxiv, "hep-th/9901001");
    assert_eq!(m.doi, "10.48550/arXiv.hep-th/9901001");
    assert_eq!(m.url, "https://arxiv.org/abs/hep-th/9901001");
    let m = guess("arXiv:hep-th/9901001v2\nDOI: 10.1038/nature12373");
    assert_eq!(m.doi, "10.1038/nature12373");
    assert!(m.arxiv.is_empty());
}

// MARK: - PDFium (generated PDF)

/// A small two-page PDF with base-14 fonts: title, authors, abstract, numbered sections, an
/// italic word, a vector "figure" with its caption, references, page numbers, and `doi` in the
/// document info.
pub(crate) fn sample_pdf(doi: &str) -> Vec<u8> {
    fn t(font: &str, size: f64, x: f64, y: f64, s: &str) -> String {
        format!("BT /{font} {size} Tf {x} {y} Td ({s}) Tj ET\n")
    }
    let body = |y0: f64, n: usize| -> String {
        let words = [
            "Boxes are everywhere in science and their careful study rewards the patient reader with",
            "insight into containers of every kind, from cardboard to the abstract sets used by",
            "mathematicians, and we describe here a few simple experiments with grey rectangles drawn",
            "on a page, measured by a ruler and recorded in a notebook for later analysis by the",
            "authors, who are grateful to everyone who helped with the boxes during the long winter",
        ];
        (0..n).map(|i| t("F2", 10.0, 72.0, y0 - 12.0 * i as f64, words[i % words.len()])).collect::<String>()
            + &t("F2", 10.0, 72.0, y0 - 12.0 * n as f64, "months of this year.")
    };
    let p1 = String::new()
        + &t("F1", 18.0, 150.0, 720.0, "A Tiny Test Paper About Boxes")
        + &t("F2", 11.0, 220.0, 696.0, "Ada Lovelace and Alan Turing")
        + &t("F1", 11.0, 72.0, 660.0, "Abstract")
        + &body(644.0, 3)
        + &t("F1", 12.0, 72.0, 580.0, "1 Introduction")
        + &body(562.0, 4)
        + "BT /F2 10 Tf 72 490 Td (We also like ) Tj /F3 10 Tf (italic boxes) Tj /F2 10 Tf ( very much indeed.) Tj ET\n"
        + &t("F2", 9.0, 300.0, 40.0, "1");
    let p2 = String::new()
        + &t("F1", 12.0, 72.0, 720.0, "2 Methods")
        + &body(702.0, 3)
        + "0.6 g 150 440 250 150 re f 0 g\n"
        + &t("F2", 9.0, 150.0, 425.0, "Figure 1. A grey box drawn as a vector rectangle.")
        + &t("F1", 12.0, 72.0, 380.0, "References")
        + &t("F2", 10.0, 72.0, 362.0, "1. Someone. A paper about boxes. Journal of Boxes 2020.")
        + &t("F2", 9.0, 300.0, 40.0, "2");
    let fonts = "<< /F1 4 0 R /F2 5 0 R /F3 6 0 R >>";
    let page = |contents: usize| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font {fonts} >> /Contents {contents} 0 R >>")
    };
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".into(),
        page(7),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Italic >>".into(),
        format!("<< /Length {} >>\nstream\n{p1}endstream", p1.len()),
        page(9),
        format!("<< /Length {} >>\nstream\n{p2}endstream", p2.len()),
        format!(
            "<< /Title (A Tiny Test Paper About Boxes) /Author (Ada Lovelace; Alan Turing) /Subject (doi:{doi}) /CreationDate (D:20240203120000Z) >>"
        ),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    let n = objs.len();
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R /Info {n} 0 R >>\nstartxref\n{xref}\n%%EOF\n", n + 1).bytes());
    out
}

/// A PDF of the given page content streams (612 × 792, base-14 fonts F1 Helvetica-Bold, F2
/// Times-Roman) with `title` in the document info.
fn pdf_of(contents: &[String], title: &str) -> Vec<u8> {
    pdf_with_fonts(contents, title, &["Helvetica-Bold", "Times-Roman"])
}

/// A PDF of the given page content streams (612 × 792) with fonts F1, F2, … of these base font
/// names (not embedded; one that isn't a base-14 font gets widths of half an em and a font
/// descriptor, so that PDFKit lays it out with a substitute) and `title` in the document info.
fn pdf_with_fonts(contents: &[String], title: &str, fonts: &[&str]) -> Vec<u8> {
    pdf_with(contents, title, fonts, None)
}

/// As `pdf_with_fonts`, with an image XObject /Im1 (the object, stream and all) on every page.
fn pdf_with(contents: &[String], title: &str, fonts: &[&str], image: Option<&str>) -> Vec<u8> {
    let base14 = |f: &str| f.starts_with("Helvetica") || f.starts_with("Times-") || f.starts_with("Courier");
    let n = contents.len();
    let custom: Vec<usize> = (0..fonts.len()).filter(|&i| !base14(fonts[i])).collect();
    let k = fonts.len() + custom.len(); // fonts, then the descriptors of the custom ones
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + k + 2 * i)).collect();
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
    ];
    let widths = vec!["500"; 224].join(" ");
    for (i, f) in fonts.iter().enumerate() {
        match custom.iter().position(|&c| c == i) {
            None => objs.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{f} /Encoding /WinAnsiEncoding >>")),
            Some(j) => objs.push(format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{f} /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 255 \
                 /Widths [{widths}] /FontDescriptor {} 0 R >>",
                3 + fonts.len() + j
            )),
        }
    }
    for &i in &custom {
        let flags = if fonts[i].contains("Bold") { 32 | 262144 } else { 32 };
        objs.push(format!(
            "<< /Type /FontDescriptor /FontName /{} /Flags {flags} /FontBBox [-200 -250 1000 900] /ItalicAngle 0 \
             /Ascent 750 /Descent -250 /CapHeight 660 /StemV 80 >>",
            fonts[i]
        ));
    }
    let res: Vec<String> = (0..k).map(|i| format!("/F{} {} 0 R", i + 1, 3 + i)).collect();
    // (the image after the pages, before the document info)
    let xobj = image.map(|_| format!("/XObject << /Im1 {} 0 R >> ", 3 + k + 2 * n)).unwrap_or_default();
    for (i, c) in contents.iter().enumerate() {
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << {xobj}/Font << {} >> >> /Contents {} 0 R >>",
            res.join(" "),
            4 + k + 2 * i
        ));
        objs.push(format!("<< /Length {} >>\nstream\n{c}endstream", c.len()));
    }
    if let Some(img) = image {
        objs.push(img.to_string());
    }
    objs.push(format!("<< /Title ({title}) /Author (Ada Lovelace) >>"));
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    let k = objs.len();
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R /Info {k} 0 R >>\nstartxref\n{xref}\n%%EOF\n", k + 1).bytes());
    out
}

/// `text` in lines of at most `n` characters.
fn wrap(text: &str, n: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    for w in text.split(' ') {
        let cur = out.last_mut().unwrap();
        if !cur.is_empty() && cur.len() + 1 + w.len() > n {
            out.push(w.to_string());
        } else {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
    }
    out
}

const COLUMNS_BODY: &str = "Most models in biology are built for a single task and trained on examples that someone has \
    labelled by hand, which takes a great deal of expert effort for every new question. A foundation model is \
    trained once on a broad collection of one kind of data and then adapted to many tasks with little extra \
    training, so that the costly part of the work is shared between laboratories and problems. The model \
    learns a numerical summary of each protein, cell or image that places similar inputs close together, and \
    researchers can use these summaries as inputs to familiar analyses or adapt the model to their own data \
    with a small set of examples they have outlined themselves. Such models do not remove the need for \
    validation: in careful comparisons they do not always beat simple baselines designed for one task, and \
    their predictions should be checked against established methods and confirmed by experiments before \
    anyone relies on them in practice for decisions about patients or the direction of a research programme. \
    A reasonable approach is to compare a foundation model with the methods already in use, to test it on \
    data that resemble the intended use, and to report how it was adapted so that others can repeat the work \
    and learn from its failures as well as from its successes over the coming years of rapid development.";
const COLUMNS_LEGEND: &str = "Figure 1. A grey box drawn as a vector rectangle across the whole page. Its legend \
    is set in two columns under it, narrower than the three of the page: the left half of the legend comes first \
    and it goes on in the right half, which ends the legend after a few more words.";

const COLUMNS_BOX: &str = "A primer on foundation models for biologists, with tools to access and run them, \
    a repository of general models, a plug-in for segmenting cells in microscopy images, and a critical \
    evaluation of how well such models predict the effects of genetic perturbations against simple baselines.";

/// A two-page piece like a journal's opinion column: three columns with a narrow gutter, a
/// full-width figure with its legend in two columns, a footer on both pages and a Crossmark
/// badge, then two columns, the references and a framed box.
pub(crate) fn columns_pdf() -> Vec<u8> {
    fn t(font: &str, size: f64, x: f64, y: f64, s: &str) -> String {
        format!("BT /{font} {size} Tf {x} {y} Td ({s}) Tj ET\n")
    }
    let body = wrap(COLUMNS_BODY, 34);
    let legend = wrap(COLUMNS_LEGEND, 62);
    let mut p1 = t("F1", 18.0, 50.0, 740.0, "Columns Around a Figure") + &t("F2", 11.0, 50.0, 716.0, "By Ada Lovelace");
    p1 += &t("F2", 7.0, 500.0, 740.0, "Check for updates");
    let per_col = 10;
    for (i, l) in body.iter().take(3 * per_col).enumerate() {
        let x = [50.0, 220.0, 390.0][i / per_col];
        p1 += &t("F2", 9.0, x, 690.0 - 11.0 * (i % per_col) as f64, l);
    }
    p1 += "0.6 g 50 330 512 200 re f 0 g\n";
    let half = legend.len().div_ceil(2);
    for (i, l) in legend.iter().enumerate() {
        let x = if i < half { 50.0 } else { 312.0 };
        p1 += &t("F2", 7.0, x, 312.0 - 9.0 * (i % half) as f64, l);
    }
    p1 += &t("F2", 8.0, 50.0, 30.0, "Journal of Columns | Volume 1 | 2026 | 101");
    let mut p2 = String::new();
    let rest: Vec<&String> = body.iter().skip(3 * per_col).collect();
    for (i, l) in rest.iter().enumerate() {
        p2 += &t("F2", 9.0, 50.0, 740.0 - 11.0 * i as f64, l);
    }
    p2 += &t("F1", 10.0, 312.0, 740.0, "References");
    p2 += &t("F2", 8.0, 312.0, 726.0, "1. Someone. A paper about columns. Journal of Columns 2020.");
    // a framed box
    p2 += "0 G 0.5 w 306 560 262 120 re S\n";
    p2 += &t("F1", 9.0, 316.0, 664.0, "Box 1. Further reading");
    for (i, l) in wrap(COLUMNS_BOX, 55).iter().enumerate() {
        p2 += &t("F2", 8.0, 316.0, 650.0 - 10.0 * i as f64, l);
    }
    p2 += &t("F2", 8.0, 50.0, 30.0, "Journal of Columns | Volume 1 | 2026 | 102");
    pdf_of(&[p1, p2], "Columns Around a Figure")
}

const WILEY_ABSTRACT: &str = "We present a tiny test paper typeset like a Wiley article, with its abstract on a light grey \
    background, its body text in two columns, a footnote under the first column, a dashed rule, a copyright line \
    and a footer with the journal, the DOI and the page number on every page.";
const WILEY_BODY: &str = "Hairpin probes open only when they meet a perfectly matching target, and this simple fact \
    has been used for many years to tell apart sequences that differ by a single base. Here the text runs on in \
    the first column, past the footnote at its foot, and goes on at the top of the second column, where it ends \
    after a few more words about circles that are amplified many times over.";
const WILEY_BODY2: &str = "A second paragraph fills the rest of the second column, as it would in a real article, \
    and talks about nothing in particular for a while so that the column is about as long as the first one and \
    the page looks like a page of a journal rather than a sketch of one.";
const WILEY_LEGEND: &str = "A grey box drawn as a vector rectangle, standing in for a microscopy image.";
const WILEY_RESULTS: &str = "The probes found every target that was there and none that was not, in cells and in \
    tissue sections, which is what one hopes for from any method of this kind and rarely sees in practice.";

/// A three-page article typeset like Wiley's journals: body text in STIXTwoText (not a math
/// font), a masthead logo, a Crossmark badge, an abstract on a grey background, numbered headings
/// with the number set apart ("1   Introduction"), a footnote and a dashed rule under the first
/// column, a copyright line, the first page's journal/DOI footer and running feet with "2of3" page
/// numbers, and a figure whose label "FIGURE 1" stands apart from its legend.
pub(crate) fn wiley_pdf() -> Vec<u8> {
    fn t(font: &str, size: f64, x: f64, y: f64, s: &str) -> String {
        format!("BT /{font} {size} Tf {x} {y} Td ({s}) Tj ET\n")
    }
    let lines = |font: &str, size: f64, x: f64, y: f64, text: &str, n: usize| -> (String, f64) {
        let mut out = String::new();
        let mut y = y;
        for l in wrap(text, n) {
            out += &t(font, size, x, y, &l);
            y -= size * 1.3;
        }
        (out, y)
    };
    let mut p1 = t("F2", 7.0, 10.0, 780.0, "Check for updates");
    p1 += "0.3 g 416 720 142 30 re f 0 g\n";
    p1 += &t("F1", 10.0, 54.0, 741.0, "Journal of Tests");
    p1 += &t("F1", 18.0, 54.0, 620.0, "Hairpins and Circles in a Tiny Test Paper");
    p1 += &t("F2", 9.0, 54.0, 595.0, "Ada Lovelace | Alan Turing");
    p1 += "0.9 g 54 455 504 110 re f 0 g\n";
    p1 += &t("F1", 10.0, 64.0, 548.0, "ABSTRACT");
    p1 += &lines("F2", 9.0, 64.0, 535.0, WILEY_ABSTRACT, 100).0;
    p1 += &t("F1", 10.0, 54.0, 420.0, "1");
    p1 += &t("F1", 10.0, 79.0, 420.0, "Introduction");
    let body = wrap(WILEY_BODY, 48);
    let split = body.len() - 2;
    for (i, l) in body.iter().enumerate() {
        let (x, y) = if i < split { (54.0, 400.0 - 11.5 * i as f64) } else { (314.0, 420.0 - 11.5 * (i - split) as f64) };
        p1 += &t("F2", 9.0, x, y, l);
    }
    p1 += &lines("F2", 9.0, 314.0, 420.0 - 11.5 * (body.len() - split) as f64 - 14.0, WILEY_BODY2, 48).0;
    p1 += "0 G 0.5 w 54 110 m 558 110 l S\n";
    p1 += &t("F2", 6.0, 54.0, 100.0, "Ada Lovelace and Alan Turing contributed equally to this work.");
    p1 += "[2 2] 0 d 54 80 m 558 80 l S [] 0 d\n";
    p1 += &t("F2", 6.0, 54.0, 65.0, "\\251 2026 Test-VCH GmbH");
    p1 += &t("F2", 7.0, 54.0, 30.0, "Journal of Tests, 2026; 32:e70999");
    p1 += &t("F2", 7.0, 54.0, 21.0, "https://doi.org/10.1234/test.70999");
    p1 += &t("F2", 7.0, 530.0, 30.0, "1 of 3");
    let mut p2 = "0.5 g 60 450 492 300 re f 0 g\n".to_string();
    p2 += &t("F1", 8.0, 54.0, 435.0, "FIGURE 1");
    p2 += &t("F2", 8.0, 100.0, 435.0, WILEY_LEGEND);
    p2 += &t("F1", 10.0, 54.0, 400.0, "2");
    p2 += &t("F1", 10.0, 79.0, 400.0, "Results");
    p2 += &lines("F2", 9.0, 54.0, 380.0, WILEY_RESULTS, 48).0;
    p2 += &t("F2", 7.0, 54.0, 32.0, "2of3 Journal of Tests,2026");
    let mut p3 = t("F1", 8.0, 54.0, 740.0, "References");
    p3 += &t("F2", 8.0, 54.0, 726.0, "1. Someone. A paper about hairpins. Journal of Tests 2020.");
    p3 += &t("F2", 7.0, 54.0, 32.0, "Journal of Tests,2026 3of3");
    pdf_with_fonts(&[p1, p2, p3], "Hairpins and Circles in a Tiny Test Paper", &["STIXTwoText-Bold", "STIXTwoText"])
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("p2e-test-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn read(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> String {
    let mut s = String::new();
    std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut s).unwrap();
    s
}

#[test]
#[ignore]
fn pdfium_end_to_end() {
    let dir = tmp("pdf");
    let data = sample_pdf("10.1234/boxes.2024.1");
    let pdf = dir.join("boxes.pdf");
    std::fs::write(&pdf, &data).unwrap();
    assert_eq!(doi_in_pdf(&data).as_deref(), Some("10.1234/boxes.2024.1"));
    assert!(first_pages_text(&data, 1).contains("A Tiny Test Paper About Boxes"));
    let opts = Options { offline: true, ..Default::default() };
    let r = super::super::convert_file_with(&pdf, &dir, &opts).unwrap();
    assert_eq!(r.source, "PDF (layout analysis)");
    assert_eq!(r.title, "A Tiny Test Paper About Boxes");
    assert_eq!(r.meta.authors, vec!["Ada Lovelace", "Alan Turing"]);
    assert_eq!(r.meta.date, "2024");
    assert_eq!(r.meta.doi, "10.1234/boxes.2024.1");
    assert_eq!(r.images, 1);
    assert!(r.file.ends_with("a-tiny-test-paper-about-boxes.epub"));
    assert!(r.fulltext.contains("We also like italic boxes very much indeed."), "{}", r.fulltext);

    let mut z = zip::ZipArchive::new(std::fs::File::open(&r.file).unwrap()).unwrap();
    let nav = read(&mut z, "EPUB/nav.xhtml");
    for h in ["Abstract", "1 Introduction", "2 Methods", "References"] {
        assert!(nav.contains(h), "{h} missing from {nav}");
    }
    let intro = read(&mut z, "EPUB/text/ch02.xhtml");
    assert!(intro.contains("<em>italic boxes</em>"), "{intro}");
    let methods = read(&mut z, "EPUB/text/ch03.xhtml");
    assert!(methods.contains("<figcaption>Figure 1. A grey box drawn as a vector rectangle.</figcaption>"), "{methods}");
    assert!(z.by_name("EPUB/images/p2-figure1.png").is_ok());
    std::fs::remove_dir_all(dir).ok();
}

/// Three columns, a full-width figure with a two-column legend, a footer and a badge: the text
/// reads column by column, the legend is one caption, the footer and badge are gone, no
/// abstract or introduction is made up for a piece without headings, and the box stays a box. `P2E_TEST_PDF_DIR` keeps
/// the PDF there (to try it with the Swift converter).
#[test]
#[ignore]
fn pdfium_columns_and_figure_legend() {
    let dir = tmp("cols");
    let pdf = dir.join("columns.pdf");
    std::fs::write(&pdf, columns_pdf()).unwrap();
    if let Some(keep) = std::env::var_os("P2E_TEST_PDF_DIR") {
        std::fs::copy(&pdf, PathBuf::from(keep).join("columns.pdf")).unwrap();
    }
    let opts = Options { offline: true, ..Default::default() };
    let r = super::super::convert_file_with(&pdf, &dir, &opts).unwrap();
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = norm(&r.fulltext);
    assert!(text.contains(&norm(COLUMNS_BODY)), "{text}");
    assert!(text.contains(&norm(COLUMNS_LEGEND)), "{text}");
    assert!(!text.contains("Journal of Columns |") && !text.contains("Check for updates"), "{text}");
    let mut z = zip::ZipArchive::new(std::fs::File::open(&r.file).unwrap()).unwrap();
    let ch = read(&mut z, "EPUB/text/ch01.xhtml");
    assert!(ch.contains(&format!("<figcaption>{}</figcaption>", norm(COLUMNS_LEGEND))), "{ch}");
    let nav = read(&mut z, "EPUB/nav.xhtml");
    assert!(!nav.contains("Abstract") && !nav.contains("Introduction") && nav.contains("References"), "{nav}");
    let refs = read(&mut z, "EPUB/text/ch02.xhtml");
    let boxed = refs.split("<div class=\"box\">").nth(1).and_then(|b| b.split("</div>").next()).unwrap_or_default();
    assert!(boxed.contains("Box 1. Further reading") && boxed.contains(&format!("<p>{}</p>", norm(COLUMNS_BOX))), "{refs}");
    std::fs::remove_dir_all(dir).ok();
}

/// A Wiley-style article reads as text: nothing but the figure is an image, the paragraph runs on
/// past the footnote into the next column, the furniture is gone, the figure has its whole legend
/// and the headings keep their numbers. `P2E_TEST_PDF_DIR` keeps the PDF there (to try it with the
/// Swift converter).
#[test]
#[ignore]
fn pdfium_wiley_article_is_text() {
    let dir = tmp("wiley");
    let pdf = dir.join("wiley.pdf");
    std::fs::write(&pdf, wiley_pdf()).unwrap();
    if let Some(keep) = std::env::var_os("P2E_TEST_PDF_DIR") {
        std::fs::copy(&pdf, PathBuf::from(keep).join("wiley.pdf")).unwrap();
    }
    let opts = Options { offline: true, ..Default::default() };
    let r = super::super::convert_file_with(&pdf, &dir, &opts).unwrap();
    assert_eq!(r.images, 1);
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = norm(&r.fulltext);
    for want in [WILEY_ABSTRACT, WILEY_BODY, WILEY_BODY2, WILEY_RESULTS] {
        assert!(text.contains(&norm(want)), "{want}\n--- in ---\n{text}");
    }
    for gone in ["Check for updates", "Test-VCH", "Journal of Tests,", "of 3", "of3"] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
    let mut z = zip::ZipArchive::new(std::fs::File::open(&r.file).unwrap()).unwrap();
    let nav = read(&mut z, "EPUB/nav.xhtml");
    assert!(nav.contains("1 Introduction") && nav.contains("2 Results"), "{nav}");
    let all: String = (1..=4).filter_map(|i| z.by_name(&format!("EPUB/text/ch{i:02}.xhtml")).ok().map(|mut f| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).unwrap();
        s
    })).collect();
    assert!(all.contains(&format!("<figcaption><strong>FIGURE 1</strong> {WILEY_LEGEND}</figcaption>")), "{all}");
    assert!(!all.contains("class=\"equation\""), "{all}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
#[ignore]
fn pdfium_rejects_garbage() {
    let opts = Options { offline: true, ..Default::default() };
    match build(b"%PDF-1.4\nnot really\n", &PaperMeta::default(), &opts) {
        Err(ConvertError::Message(m)) => assert_eq!(m, "Could not open the PDF."),
        other => panic!("unexpected {:?}", other.map(|b| b.chapters.len())),
    }
}

/// Online, a PDF's DOI leads to its open XML version (needs network and PDFium).
#[test]
#[ignore]
fn network_pdf_prefers_xml_via_doi() {
    let dir = tmp("pdfxml");
    let path = dir.join("paper.pdf");
    // DOI of PMC7029158, which has open-access XML
    std::fs::write(&path, sample_pdf("10.1016/j.idm.2020.02.001")).unwrap();
    let r = super::super::convert_file_with(&path, &dir, &Options::default()).unwrap();
    assert_eq!(r.source, "PMC open-access XML");
    std::fs::remove_dir_all(dir).ok();
}

/// A page of article text with a figure included as a whole manuscript page (MDPI): a form
/// XObject whose box shows only the figure, while the manuscript's own lines lie under the
/// article's, a point lower; and in the box, text the figure's image covers.
fn figure_form_pdf() -> Vec<u8> {
    let mut body = String::new();
    let mut hidden = String::new();
    for i in 0..8 {
        let y = 700 - i * 13;
        body += &format!("BT /F1 10 Tf 72 {y} Td (Line {i} of the article text, set in its own way.) Tj ET\n");
        hidden += &format!("BT /F1 10 Tf 75 {} Td (Manuscript line {i} with other words here.) Tj ET\n", y - 1);
    }
    hidden += "BT /F1 12 Tf 75 760 Td (Cells 2023, 12, x FOR PEER REVIEW) Tj ET\n";
    hidden += "BT /F1 10 Tf 310 470 Td (Under the picture) Tj ET\n";
    hidden += "q 150 0 0 60 300 430 cm /Im1 Do Q\n";
    hidden += "BT /F1 10 Tf 250 410 Td (Figure label A) Tj ET\n";
    let content = body + "q 1 0 0 1 0 0 cm /Fm1 Do Q\n";
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> /XObject << /Fm1 6 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".into(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [200 400 400 500] /Resources << /Font << /F1 4 0 R >> /XObject << /Im1 7 0 R >> >> /Length {} >>\nstream\n{hidden}endstream",
            hidden.len()
        ),
        "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 1 >>\nstream\nAendstream".into(),
        "<< /Title (Figure form) >>".into(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    let k = objs.len();
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R /Info {k} 0 R >>\nstartxref\n{xref}\n%%EOF\n", k + 1).bytes());
    out
}

/// Text a form draws outside its box, or under an image it draws later, is not shown and is left
/// out; the figure's own label stays, and the figure's image counts only where it shows.
#[test]
#[ignore]
fn pdfium_text_outside_a_forms_box_is_left_out() {
    let data = figure_form_pdf();
    if let Some(d) = std::env::var_os("P2E_TEST_PDF_DIR") {
        std::fs::write(PathBuf::from(d).join("figure-form.pdf"), &data).unwrap();
    }
    let (lines, _) = super::text_lines(&data).unwrap();
    let text: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
    for i in 0..8 {
        let want = format!("Line {i} of the article text, set in its own way.");
        assert!(text.contains(&want), "{want} not in {text:?}");
    }
    let all = text.join("\n");
    assert!(!all.contains("Manuscript") && !all.contains("PEER REVIEW"), "{all}");
    assert!(!all.contains("Under the picture"), "{all}");
    assert!(all.contains("Figure label A"), "{all}");
    let p = super::pdfium().unwrap();
    let doc = p.load_pdf_from_byte_slice(&data, None).unwrap();
    let page = doc.pages().get(0).unwrap();
    let mb = super::extract::media_box(&page);
    let (g, _) = super::extract::graphics(&page, &mb);
    assert_eq!(g.images.len(), 1, "{:?}", g.images);
    let r = g.images[0];
    // the image is 300–450 × 430–490 (PDF), cut by the box at 400; 302–362 from the top
    assert!((r.x0 - 300.0).abs() < 1.0 && (r.x1 - 400.0).abs() < 1.0 && (r.y0 - 302.0).abs() < 1.0, "{r:?}");
}

/// Elsevier's accent font has its dieresis at the code of "€", drawn after the line over the letter
/// it goes on ("J€akel"): it goes on that letter, and the word spaces stay.
#[test]
#[ignore]
fn pdfium_accent_drawn_after_the_line() {
    // Times-Roman 10 pt: "Sarah J" is 29.16 pt wide, so the "a" of "akel" spans 101.16–105.6
    let content = "BT /F2 10 Tf 72 700 Td (Sarah Jakel and Ruth Smith wrote it.) Tj ET\nBT /F2 10 Tf 100.9 700 Td (\\200) Tj ET\n".to_string();
    let data = pdf_of(&[content], "Accents");
    let (lines, _) = super::text_lines(&data).unwrap();
    let text: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
    assert!(text.iter().any(|t| t == "Sarah Jäkel and Ruth Smith wrote it."), "{text:?}");
}

/// A character past U+FFFF (the mathematical italic 𝜋 of unicode-math or Cambria Math): PDFium
/// gives its two UTF-16 surrogates as two characters, which are one character of the text, not
/// none ("where is a reference policy" for "where 𝜋 is a reference policy").
#[test]
#[ignore]
fn pdfium_characters_past_the_basic_plane() {
    let cmap = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) \
                /Ordering (UCS) /Supplement 0 >> def /CMapName /Adobe-Identity-UCS def /CMapType 2 def \
                1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfchar <70> <D835DF0B> endbfchar \
                endcmap CMapName currentdict /CMap defineresource pop end end\n";
    let content = "BT /F1 10 Tf 72 700 Td (where ) Tj /F2 10 Tf (p) Tj /F1 10 Tf ( is a reference policy.) Tj ET\n";
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 7 0 R >>"
            .into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Italic /ToUnicode 6 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{cmap}endstream", cmap.len()),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
    ];
    let mut data = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(data.len());
        data.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = data.len();
    data.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offsets {
        data.extend(format!("{o:010} 00000 n \n").bytes());
    }
    data.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    let (lines, _) = super::text_lines(&data).unwrap();
    let text: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
    assert!(text.iter().any(|t| t == "where \u{1D70B} is a reference policy."), "{text:?}");
}

/// The next column's heading on the baseline of a line of text, a gutter of 1.3 em away in larger
/// type, is a line of its own, not the end of that line ("… HIV (human Experimental design").
#[test]
#[ignore]
fn pdfium_a_heading_beside_a_line_is_a_line_of_its_own() {
    // Times-Roman 10 pt: "or even HIV (human" is 83.03 pt wide, from 72 to 155.03
    let content = "BT /F2 10 Tf 72 700 Td (or even HIV \\(human) Tj ET\nBT /F1 13 Tf 172 700 Td (Experimental design) Tj ET\n\
                   BT /F2 10 Tf 72 688 Td (immunodeficiency virus infection.) Tj ET\n"
        .to_string();
    let data = pdf_of(&[content], "Columns");
    let (lines, _) = super::text_lines(&data).unwrap();
    let text: Vec<String> = lines.iter().map(|l| l.text.trim().to_string()).collect();
    assert!(text.iter().any(|t| t == "or even HIV (human"), "{text:?}");
    assert!(text.iter().any(|t| t == "Experimental design"), "{text:?}");
}

/// A preprint's line numbers in 8.6 pt beside 10 pt text (LaTeX's lineno at \\small) are cut off
/// their lines, not read as part of the text ("… gene–gene dependence 103 and improving …").
#[test]
#[ignore]
fn pdfium_line_numbers_a_little_smaller_than_the_text() {
    let content = "BT /F2 8.6 Tf 61 700 Td (102) Tj /F2 10 Tf 24 0 Td (of expression differences between pairs of genes) Tj ET\n\
                   BT /F2 8.6 Tf 61 686 Td (103) Tj /F2 10 Tf 24 0 Td (and improving convergence in practice.) Tj ET\n"
        .to_string();
    let data = pdf_of(&[content], "Line numbers");
    let (lines, _) = super::text_lines(&data).unwrap();
    let text: Vec<String> = lines.iter().map(|l| l.text.trim().to_string()).collect();
    assert!(text.iter().any(|t| t == "of expression differences between pairs of genes"), "{text:?}");
    assert!(text.iter().any(|t| t == "and improving convergence in practice."), "{text:?}");
}

/// Symbol fonts named like letters (see `symbols`): Advent's Math Pi 6 bullet "d", AdvPSSym's "ª"
/// for ©, Springer's prefixed AdvPi3; the cmsy stand-ins only where a right ToUnicode map can't
/// give the same character.
#[test]
fn symbol_font_tables() {
    let t = |f: &str, c: char| super::symbols::family(f).and_then(|t| super::symbols::map(t, c));
    assert_eq!(t("HBKIKE+AdvPSMPi6", 'd'), Some("•"));
    assert_eq!(t("HBKKJK+AdvPSSym", 'ª'), Some("©"));
    assert_eq!(t("AdvPSSym", 'a'), Some("α"));
    assert_eq!(t("XcyghdAdvPi3", '#'), Some("©"));
    assert_eq!(t("AdvPi2", '&'), Some("□"));
    assert_eq!(t("AdvTir_symb", '9'), Some("×"));
    assert_eq!(t("TeX_CM_Maths_Symbols10", 'ð'), Some("("));
    assert_eq!(t("AdvP4C4E74", 'ð'), Some("("));
    assert_eq!(t("AdvP4C4E74", '('), None); // its ToUnicode may give "(" for "eth"
    assert_eq!(t("AdvPSMPi6", 'e'), None);
    assert_eq!(t("AdvPi10", '.'), None);
    assert_eq!(t("Helvetica", 'd'), None);
}

/// Paragraphs that start with a bullet are list items, each line after one indented to its text
/// goes on with it, and the items become a list.
#[test]
fn bullet_items_are_paragraphs_and_lists() {
    let mut lines = vec![line("Highlights", 0, 53.0, 473.0, 9.0)];
    lines.push(line("• ISS elucidates cellular dynamics of EAE model and", 0, 53.0, 491.0, 9.0));
    lines.push(line("architecture of human MS lesions", 0, 66.0, 505.0, 9.0));
    lines.push(line("• Active EAE lesions propagate in a centrifugal manner", 0, 53.0, 519.0, 9.0));
    lines.push(line("• EAE DA-glia are induced independently of lesions and", 0, 53.0, 533.0, 9.0));
    lines.push(line("dynamically resolved", 0, 66.0, 547.0, 9.0));
    let page = Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() };
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(vec![page.clone()], &mut r, &log);
    let paras: Vec<String> = an.paragraphs(0, page.lines.clone(), vec![]).iter().map(|p| p.text()).collect();
    assert_eq!(
        paras,
        vec![
            "Highlights",
            "• ISS elucidates cellular dynamics of EAE model and architecture of human MS lesions",
            "• Active EAE lesions propagate in a centrifugal manner",
            "• EAE DA-glia are induced independently of lesions and dynamically resolved",
        ],
    );
    assert_eq!(
        bullet_lists("<p>Highlights</p><p>• One</p><p><sup>•</sup> Two</p><p>Authors</p><p>No • here</p>"),
        "<p>Highlights</p><ul><li>One</li><li>Two</li></ul><p>Authors</p><p>No • here</p>"
    );
    // ◦ and • as symbols, not bullets: LaTeX's degree sign ("37 ◦C" wrapped before it), a radical
    assert!(!is_bullet("◦C for 2 h, then washed"));
    assert!(!is_bullet("◦ C for 2 h, then washed"));
    assert!(!is_bullet("•OH radicals formed"));
    assert!(is_bullet("◦ Cells were counted"));
    assert!(is_bullet("◦ second level item"));
    assert_eq!(bullet_lists("<p><sup>◦</sup>C for 2 h</p><p>◦ C overnight</p><p>•OH</p>"), "<p><sup>◦</sup>C for 2 h</p><p>◦ C overnight</p><p>•OH</p>");
    assert_eq!(bullet_lists("<p>◦ Cells</p><p>◦ more</p>"), "<ul><li>Cells</li><li>more</li></ul>");
    // a sentence wrapped before the degree sign goes on in the same paragraph
    let lines = vec![
        line("Samples were incubated at 37", 0, 53.0, 491.0, 9.0),
        line("◦C for 2 h and then washed twice in buffer before", 0, 53.0, 505.0, 9.0),
        line("they were imaged.", 0, 53.0, 519.0, 9.0),
    ];
    let page = Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() };
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(vec![page.clone()], &mut r, &log);
    let paras: Vec<String> = an.paragraphs(0, page.lines.clone(), vec![]).iter().map(|p| p.text()).collect();
    assert_eq!(paras.len(), 1, "{paras:?}");
}

/// Cell's Highlights: the bullets drawn as "d" in AdvPSMPi6 and the © as "ª" in AdvPSSym (no
/// ToUnicode maps) come out as • and ©.
#[test]
#[ignore]
fn pdfium_cell_highlights_bullets() {
    let content = "BT /F2 7 Tf 72 700 Td (d) Tj ET BT /F1 10 Tf 84 700 Td (ISS elucidates cellular dynamics) Tj ET\n\
                   BT /F1 8 Tf 72 640 Td (April 11, 2024 ) Tj ET BT /F3 8 Tf 128.5 640 Td (\\252) Tj ET \
                   BT /F1 8 Tf 135 640 Td ( 2024 The Author\\(s\\)) Tj ET\n"
        .to_string();
    let data = pdf_with_fonts(&[content], "Symbols", &["Helvetica", "HBKIKE+AdvPSMPi6", "HBKKJK+AdvPSSym"]);
    let (lines, _) = super::text_lines(&data).unwrap();
    let text = lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(text.contains("• ISS elucidates cellular dynamics"), "{text}");
    assert!(text.contains("© 2024 The Author(s)"), "{text}");
    assert!(!text.contains('ª'), "{text}");
}

// MARK: - Book mode

use super::book::{self, DocumentKind, KindSignals, OutlineEntry};

#[test]
fn classifier_keeps_papers_papers() {
    let s = KindSignals { pages: 12, abstract_: true, doi_line: true, ..Default::default() };
    assert_eq!(book::classify(&s).0, DocumentKind::Paper);
    // a long review with bookmarks and a contents box
    let s = KindSignals { pages: 38, outline_entries: 30, outline_top: 9, outline_depth: 2, contents_page: true, numbered_heads: 0.9, ..Default::default() };
    assert_eq!(book::classify(&s).0, DocumentKind::Paper);
    // a 60-page supplement
    let s = KindSignals { pages: 60, outline_entries: 12, outline_top: 6, outline_depth: 2, abstract_: true, doi_line: true, ..Default::default() };
    assert_eq!(book::classify(&s).0, DocumentKind::Paper);
    let s = KindSignals { pages: 90, outline_entries: 20, outline_top: 6, outline_depth: 2, work_type: "journal-article".into(), ..Default::default() };
    assert_eq!(book::classify(&s).0, DocumentKind::Paper);
}

#[test]
fn classifier_finds_books_and_theses() {
    // Prince, Understanding Deep Learning
    let s = KindSignals {
        pages: 541,
        outline_entries: 181,
        outline_top: 28,
        outline_depth: 2,
        toc_pages: 5,
        chapter_pages: 21,
        index_page: true,
        preface: true,
        numbered_heads: 0.79,
        ..Default::default()
    };
    let (k, why) = book::classify(&s);
    assert_eq!(k, DocumentKind::Book);
    assert!(why.iter().any(|w| w.contains("541 pages")), "{why:?}");
    assert_eq!(book::classify(&KindSignals { pages: 320, isbn: true, ..Default::default() }).0, DocumentKind::Book);
    assert_eq!(book::classify(&KindSignals { pages: 30, work_type: "book".into(), ..Default::default() }).0, DocumentKind::Book);
    let s = KindSignals { pages: 180, outline_entries: 40, outline_top: 7, outline_depth: 2, toc_pages: 2, thesis_words: true, ..Default::default() };
    assert_eq!(book::classify(&s).0, DocumentKind::Thesis);
}

#[test]
fn running_head_numbers_and_titles() {
    assert_eq!(book::head_number("28 3 Shallow neural networks"), Some(28));
    assert_eq!(book::head_number("3.1 Neural network example 29"), Some(29));
    assert_eq!(book::head_number("3.1 Neural network example"), None);
    assert_eq!(book::head_number("29"), None);
    assert!(book::same_title("1.1 Supervised learning", "Supervised learning"));
    assert!(book::same_title("B.2 Binomial coeﬀicients", "Binomial coefficients"));
    assert!(book::same_title("Acknowledgments", "Acknowledgements"));
    assert!(!book::same_title("Summary", "Summaries of results"));
    assert_eq!(book::chapter_label("Chapter 12").as_deref(), Some("12"));
    assert_eq!(book::chapter_label("Appendix B").as_deref(), Some("B"));
    assert!(book::chapter_label("Chapter 12 covers this").is_none());
}

/// A 60-page book as the analyser sees it: a title page, a contents page in dot leaders, a
/// preface, five chapters of 11 pages ("Chapter N" and the title on the first, running heads with
/// page numbers on the others: "12 1 Foundations of Things" on the left, "1.1 First Part of
/// Chapter One 13" on the right, the page number a line of its own as PDFium gives it) and a
/// two-page index. With the outline (whose "Preface" points to the contents page) or without.
fn book_pages() -> (Vec<Page>, Vec<OutlineEntry>) {
    let chapters = ["Foundations of Things", "Methods of Study", "Results in Detail", "Further Directions", "Closing Thoughts"];
    let ordinals = ["One", "Two", "Three", "Four", "Five"];
    let mut pages = Vec::new();
    let mut marks = Vec::new();
    let page = |lines: Vec<PLine>| Page { width: 612.0, height: 792.0, lines, graphics: Default::default() };
    let body = |pno: usize, y: f64, tag: &str| -> Vec<PLine> {
        let mut v = Vec::new();
        for k in 0..6 {
            let s = if k == 5 {
                format!("This is sentence {k} of {tag}, and it ends here.")
            } else {
                format!("This is sentence {k} of {tag}, with words that run on and on to the margin")
            };
            v.push(line(&s, pno, 72.0, y + 12.0 * k as f64, 10.0));
        }
        v
    };
    pages.push(page(vec![line("A Book About Things", 0, 150.0, 185.0, 20.0), line("Jane Q. Writer", 0, 200.0, 241.0, 12.0)]));
    let mut toc = vec![line("Contents", 1, 72.0, 85.0, 20.0)];
    let mut y = 130.0;
    toc.push(line("Preface . . . . . . . . . . . . . . . . iii", 1, 72.0, y, 10.0));
    for (i, c) in chapters.iter().enumerate() {
        y += 14.0;
        toc.push(bold(line(&format!("{} {c} {}", i + 1, 4 + 11 * i), 1, 72.0, y, 10.0)));
        for s in 1..=2 {
            y += 14.0;
            toc.push(line(&format!("{}.{s} Part {s} . . . . . . . . . . . . . {}", i + 1, 5 + 11 * i + 3 * s), 1, 90.0, y, 10.0));
        }
    }
    pages.push(page(toc));
    marks.push(OutlineEntry { title: "Preface".into(), level: 1, page: 1, y: 60.0 });
    let mut pv = vec![line("Preface", 2, 72.0, 105.0, 20.0)];
    pv.extend(body(2, 160.0, "the preface"));
    pages.push(page(pv));
    for (i, c) in chapters.iter().enumerate() {
        for k in 0..11 {
            let pno = pages.len();
            let printed = pno - 2;
            let mut ls = Vec::new();
            let mut y = 132.0;
            if k == 0 {
                marks.push(OutlineEntry { title: c.to_string(), level: 1, page: pno, y: 90.0 });
                ls.push(bold(line(&format!("Chapter {}", i + 1), pno, 72.0, 101.0, 12.0)));
                ls.push(bold(line(c, pno, 72.0, 125.0, 20.0)));
                y = 182.0;
            } else if printed % 2 == 0 {
                ls.push(line(&printed.to_string(), pno, 72.0, 50.0, 10.0));
                ls.push(line(&format!("{} {c}", i + 1), pno, 90.0, 50.0, 10.0));
            } else {
                let part = if k < 6 { "First" } else { "Second" };
                ls.push(line(&format!("{}.{} {part} Part of Chapter {}", i + 1, if k < 6 { 1 } else { 2 }, ordinals[i]), pno, 300.0, 50.0, 10.0));
                ls.push(line(&printed.to_string(), pno, 520.0, 50.0, 10.0));
            }
            if k == 1 || k == 6 {
                let (s, part) = if k == 1 { (1, "First") } else { (2, "Second") };
                marks.push(OutlineEntry { title: format!("{part} Part of Chapter {}", ordinals[i]), level: 2, page: pno, y: y - 4.0 });
                ls.push(bold(line(&format!("{}.{s} {part} Part of Chapter {}", i + 1, ordinals[i]), pno, 72.0, y, 12.0)));
                y += 34.0;
            }
            ls.extend(body(pno, y, &format!("page {pno}")));
            ls.extend(body(pno, y + 82.0, &format!("page {pno} again")));
            pages.push(page(ls));
        }
    }
    let words = ["apples", "bananas", "cherries", "dates", "elderberries", "figs", "grapes", "honeydew"];
    for half in 0..2 {
        let pno = pages.len();
        if half == 0 {
            marks.push(OutlineEntry { title: "Index".into(), level: 1, page: pno, y: 90.0 });
        }
        let mut ls = Vec::new();
        let mut y = 100.0;
        if half == 0 {
            ls.push(line("Index", pno, 72.0, y, 20.0));
            y += 40.0;
        } else {
            ls.push(line(&(pno - 2).to_string(), pno, 72.0, 50.0, 10.0));
            ls.push(line("Index", pno, 90.0, 50.0, 10.0));
        }
        for (k, w) in words.iter().enumerate() {
            let w = if half == 0 { w.to_string() } else { w.to_uppercase() };
            ls.push(line(&format!("{w}, {}, {}", 3 + k, 17 + k), pno, 72.0, y, 10.0));
            ls.push(line(&format!("{w} pie, {}", 30 + k), pno, 300.0, y, 10.0));
            y += 12.0;
        }
        pages.push(page(ls));
    }
    (pages, marks)
}

fn book_from(pages: Vec<Page>, outline: Vec<OutlineEntry>) -> Book {
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages, &mut r, &log);
    an.book.outline = outline;
    let paras = an.analyze();
    let body = an.body_size;
    let info = std::mem::take(&mut an.book);
    drop(an);
    let opts = Options { offline: true, ..Default::default() };
    assemble_book(paras, PaperMeta::default(), &PaperMeta::default(), body, &opts, &info).unwrap()
}

#[test]
fn book_with_outline() {
    let (pages, outline) = book_pages();
    let b = book_from(pages, outline);
    assert_eq!(b.kind, DocumentKind::Book, "{:?}", b.kind_reasons);
    let titles: Vec<&str> = b.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(
        titles.iter().filter(|t| t.starts_with(|c: char| c.is_ascii_digit())).copied().collect::<Vec<_>>(),
        ["1 Foundations of Things", "2 Methods of Study", "3 Results in Detail", "4 Further Directions", "5 Closing Thoughts"],
        "{titles:?}"
    );
    assert!(titles.contains(&"Preface"), "{titles:?}");
    assert_eq!(titles.last(), Some(&"Index"));
    let ch1 = b.chapters.iter().find(|c| c.title.starts_with("1 ")).unwrap();
    let secs: Vec<&str> = ch1.headings.iter().filter(|h| h.level == 2).map(|h| h.title.as_str()).collect();
    assert_eq!(secs, ["1.1 First Part of Chapter One", "1.2 Second Part of Chapter One"]);
    let all: String = b.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(!re!(r"\d+ \d Foundations of Things").is_match(&all), "running head left in");
    assert!(!re!(r"Part of Chapter One \d+").is_match(&all), "running head left in");
    assert!(!all.contains(". . . ."), "table of contents left in");
    assert!(!all.contains(">Chapter 1<"));
    assert!(all.contains("This is sentence 3 of page 20"), "body text lost");
    assert!(b.chapters.last().unwrap().html.contains("<p class=\"index\">apples, 3, 17</p>"));
    assert!(!titles.contains(&"Abstract"));
    assert_eq!(b.meta.authors, ["Jane Q. Writer"]);
}

#[test]
fn book_without_outline() {
    let (pages, _) = book_pages();
    let b = book_from(pages, Vec::new());
    assert_eq!(b.kind, DocumentKind::Book, "{:?}", b.kind_reasons);
    let titles: Vec<&str> = b.chapters.iter().map(|c| c.title.as_str()).collect();
    for t in ["1 Foundations of Things", "2 Methods of Study", "5 Closing Thoughts", "Index"] {
        assert!(titles.contains(&t), "{t} not in {titles:?}");
    }
    assert!(titles.len() < 12, "{titles:?}");
}

#[test]
fn short_pdf_stays_a_paper() {
    // the sample paper: paper mode, no book steps
    let (paras, _) = analyse(sample_pages());
    assert!(!paras.is_empty());
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(sample_pages(), &mut r, &log);
    an.analyze();
    assert_eq!(an.book.kind, DocumentKind::Paper);
}

#[test]
fn image_names_do_not_repeat() {
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(sample_pages(), &mut r, &log);
    assert_eq!(an.unique_name("p296-eq192-143"), "p296-eq192-143");
    assert_eq!(an.unique_name("p296-eq192-143"), "p296-eq192-143-2");
}

#[test]
fn a_margin_caption_beside_its_figure_is_nearer_than_the_paragraph_below() {
    // the textbook's page 16: figure 1.1 on the right, its caption level with it in the left margin,
    // the body text below the figure
    let fig = R::new(328.0, 138.0, 518.0, 265.0);
    let side = R::new(145.0, 142.0, 307.0, 211.0);
    let below = R::new(134.0, 313.0, 515.0, 383.0);
    assert!(caption_gap(&side, &fig) < caption_gap(&below, &fig));
    assert_eq!(caption_gap(&side, &fig), 21.0);
    // above or below: the vertical gap as before
    assert_eq!(caption_gap(&R::new(330.0, 270.0, 518.0, 300.0), &fig), 5.0);
}

// ---- footnotes and margin notes (notes.rs)

/// A body line with a superscript marker after its words.
fn marked(words: &str, mark: &str, rest: &str, page: usize, x0: f64, y0: f64) -> PLine {
    let mut l = line(&format!("{words}{mark} {rest}"), page, x0, y0, 10.0);
    l.spans = vec![
        Span { text: words.into(), ..Default::default() },
        Span { text: mark.into(), sup: true, ..Default::default() },
        Span { text: format!(" {rest}"), ..Default::default() },
    ];
    l
}

/// A footnote's first line in 8 pt: the superscript marker, then its text.
fn note_line(mark: &str, text: &str, page: usize, y0: f64) -> PLine {
    let mut l = line(&format!("{mark}{text}"), page, 72.0, y0, 8.0);
    l.spans = vec![Span { text: mark.into(), sup: true, ..Default::default() }, Span { text: text.into(), ..Default::default() }];
    l
}

fn notes_book(pages: Vec<Page>, work_type: &str) -> Book {
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages, &mut r, &log);
    an.work_type = work_type.into();
    let paras = an.analyze();
    let body = an.body_size;
    let info = std::mem::take(&mut an.book);
    drop(an);
    let opts = Options { offline: true, ..Default::default() };
    assemble_book(paras, PaperMeta::default(), &PaperMeta::default(), body, &opts, &info).unwrap()
}

#[test]
fn footnote_markers_and_scores() {
    let n = note_line("2", "This is a note", 0, 700.0);
    assert_eq!(notes::note_marker(&n).as_deref(), Some("2"));
    let plain = |t: &str| notes::note_marker(&line(t, 0, 72.0, 700.0, 8.0));
    assert_eq!(plain("2 This is a note").as_deref(), Some("2"));
    assert_eq!(plain("2This is a note").as_deref(), Some("2"));
    assert_eq!(plain("†These authors contributed equally").as_deref(), Some("†"));
    assert_eq!(plain("2. Smith J, Doe A. A title. Nature 2019."), None);
    assert_eq!(plain("[2] Smith J. A title."), None);
    assert_eq!(plain("2019 was a year"), None);
    let mut n = n;
    notes::strip_marker(&mut n, "2");
    assert_eq!(n.text, "This is a note");
    assert_eq!(n.spans.len(), 1);
    let mut ids = std::collections::HashSet::new();
    assert_eq!(notes::note_id(11, "2", &mut ids), "fn-p12-2");
    assert_eq!(notes::note_id(11, "2", &mut ids), "fn-p12-2-2");
    assert_eq!(notes::note_id(2, "†", &mut ids), "fn-p3-s2");
}

fn paper_pages(extra: impl Fn(usize, &mut Vec<PLine>)) -> Vec<Page> {
    let mut pages = Vec::new();
    for pno in 0..5 {
        let mut ls = Vec::new();
        if pno == 0 {
            ls.push(bold(line("A Tiny Test Paper About Notes", 0, 150.0, 80.0, 18.0)));
            ls.push(bold(line("1 Introduction", 0, 72.0, 150.0, 12.0)));
        }
        ls.extend(para(LOREM, pno, 72.0, 180.0, 6, 90));
        ls.extend(para(LOREM, pno, 72.0, 270.0, 6, 90));
        extra(pno, &mut ls);
        if pno == 4 {
            ls.push(bold(line("References", 4, 72.0, 400.0, 12.0)));
            ls.push(line("1. Someone. A paper. Journal 2020.", 4, 72.0, 420.0, 10.0));
        }
        pages.push(Page { width: 612.0, height: 792.0, lines: ls, graphics: PageGraphics::default() });
    }
    pages
}

#[test]
fn footnote_goes_to_the_chapter_end_and_continues_on_the_next_page() {
    let pages = paper_pages(|pno, ls| {
        if pno == 2 {
            ls.push(marked("so we can improve no further.", "2", "Then the text goes on", 2, 72.0, 350.0));
            ls.push(note_line("2", "This iterative approach is not actually necessary for the linear model, as", 2, 700.0));
            ls.push(line("closed-form expressions for the parameters exist, but", 2, 72.0, 710.0, 8.0));
        }
        if pno == 3 {
            ls.push(line("it is easier to show the general method on a simple case.", 3, 72.0, 700.0, 8.0));
        }
    });
    let book = notes_book(pages, "");
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(h.contains(r#"class="fnref">2</a>"#), "{h}");
    assert!(
        h.contains(r##"<aside epub:type="footnote" role="doc-footnote" id="fn-p3-2" class="footnote"><p><a href="#fnref-fn-p3-2">2</a> This iterative"##),
        "{h}"
    );
    let at = h.find("<div class=\"footnotes\">").expect("notes block");
    let (text, notes) = h.split_at(at);
    assert!(notes.contains("it is easier to show the general method"), "{notes}");
    assert!(!text.contains("iterative approach") && !text.contains("easier to show"), "{text}");
}

#[test]
fn superscript_citations_stay_citations() {
    // a paper citing by superscript numbers: no block at the foot, so nothing is a note; a block at
    // the foot that reads like a reference stays as it is
    let pages = paper_pages(|pno, ls| {
        for k in 0..2 {
            let n = (pno * 2 + k + 1).to_string();
            ls.push(marked("as shown before.", &n, "More text follows here", pno, 72.0, 350.0 + 12.0 * k as f64));
        }
        if pno == 2 {
            ls.push(note_line("5", "Smith, J. & Doe, A. A title of a paper. Nature 12, 34–56 (2019). doi:10.1038/x", 2, 700.0));
        }
    });
    let book = notes_book(pages, "");
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(!h.contains("fnref") && !h.contains("doc-footnote"), "{h}");
    assert!(h.contains("<sup>3</sup>"), "{h}");
}

#[test]
fn book_margin_notes_follow_their_paragraph() {
    // (a book of 20 pages or more: shorter documents are papers whatever their type)
    let mut pages = Vec::new();
    for pno in 0..22 {
        let mut ls = para(LOREM, pno, 72.0, 100.0, 8, 60);
        ls.extend(para(LOREM, pno, 72.0, 210.0, 8, 60));
        ls.push(line(&format!("Notebook {pno}.1"), pno, 470.0, 234.0, 8.0));
        ls.push(line("Background", pno, 470.0, 243.0, 8.0));
        pages.push(Page { width: 612.0, height: 792.0, lines: ls, graphics: PageGraphics::default() });
    }
    let book = notes_book(pages, "book");
    assert!(book.kind.is_book_like());
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(h.contains(r#"</p><aside class="sidenote" role="note"><p>Notebook 1.1 Background</p></aside>"#), "{h}");
    // (once: not also as a paragraph of the text)
    assert_eq!(h.matches("Notebook 1.1").count(), 1, "{h}");
}

#[test]
fn a_superscript_on_a_line_of_its_own_goes_back_to_its_line() {
    let mut ls = vec![line("we can improve no further.", 0, 72.0, 100.0, 10.0), line("2", 0, 72.0 + 0.5 * 10.0 * 26.0 + 0.5, 99.0, 6.0)];
    ls[1].bbox = R::new(ls[1].bbox.x0, 99.0, ls[1].bbox.x0 + 3.0, 105.0);
    notes::attach_markers(&mut ls, 10.0);
    assert_eq!(ls.len(), 1);
    assert_eq!(ls[0].text, "we can improve no further.");
    assert_eq!(ls[0].spans.last().unwrap().text, "2");
    assert!(ls[0].spans.last().unwrap().sup);
}

/// Justified body text: `n` lines from `y`, each from 72 to 522.
fn justified(page: usize, y: f64, n: usize, tag: &str) -> Vec<PLine> {
    (0..n)
        .map(|i| {
            let s = if i == n - 1 { format!("this is the last line of the {tag} paragraph, and it ends here.") } else { format!("this is line {i} of the {tag} paragraph with words that run on and on to the margin") };
            let mut l = line(&s, page, 72.0, y + i as f64 * 12.0, 10.0);
            l.bbox.x1 = if i == n - 1 { 380.0 } else { 522.0 };
            l
        })
        .collect()
}

#[test]
fn a_numbered_display_is_one_equation_with_its_number_as_text() {
    let mut p1 = vec![bold(line("A Tiny Test Paper About Sums", 0, 150.0, 60.0, 18.0)), bold(line("1 Introduction", 0, 72.0, 100.0, 12.0))];
    p1.extend(justified(0, 120.0, 5, "first"));
    // the formula: two rows set in from the column, in math type; its number at the column's right edge
    let mut r1 = line("y = f[x, w] + b", 0, 220.0, 190.0, 10.0);
    let mut r2 = line("z = g[y] − 1", 0, 220.0, 204.0, 10.0);
    r1.math = 0.6;
    r2.math = 0.6;
    let mut tag = line("(2.5)", 0, 497.0, 204.0, 10.0);
    tag.bbox.x1 = 522.0;
    tag.tag_split = true;
    p1.extend([r1, r2, tag]);
    p1.extend(justified(0, 230.0, 5, "second"));
    // a number in the running text, after an ordinary space, stays text
    let mut inline = line("and so the result follows from what was said in (3)", 0, 72.0, 300.0, 10.0);
    inline.bbox.x1 = 522.0;
    p1.push(inline);
    let p2 = justified(1, 80.0, 6, "third");
    let pages = vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p2, graphics: PageGraphics::default() },
    ];
    let book = book_of(pages);
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(h.contains(r#"<div class="equation" id="eq-2-5"><span class="eqlabel eqno">(2.5)</span><img class="equation""#), "{h}");
    assert!(h.contains(r#"alt="y = f[x, w] + b z = g[y] − 1""#), "{h}");
    assert_eq!(h.matches("(2.5)").count(), 1, "{h}");
    assert!(!h.contains("<p>y = f"), "{h}");
    assert!(h.contains("what was said in (3)"), "{h}");
    assert_eq!(h.matches("class=\"equation\"").count(), 2, "{h}");
}

#[test]
fn equation_tags() {
    for t in ["(2.5)", "(12)", "(C.8)", "(4.6a)", "(S3)", "(10.14)"] {
        assert!(equations::is_equation_tag(t), "{t}");
    }
    for t in ["(2019)", "(a)", "(see 2.5)", "2.5", "(i)", "(1.2.3.4)"] {
        assert!(!equations::is_equation_tag(t), "{t}");
    }
    assert_eq!(equations::tag_number("(C.8)").as_deref(), Some("C.8"));
}

#[test]
fn a_paragraph_goes_on_past_the_figures_of_the_next_pages() {
    // a sentence cut at a page's end, two pages of figure legends (four of them) set in between
    let mut p1 = vec![bold(line("A Tiny Test Paper About Lines", 0, 150.0, 60.0, 18.0)), bold(line("1 Introduction", 0, 72.0, 100.0, 12.0))];
    p1.extend(justified(0, 120.0, 5, "first"));
    let mut cut = line("and so we see that the direction of the deviation (whether the line is", 0, 72.0, 700.0, 10.0);
    cut.bbox.x1 = 522.0;
    p1.push(cut);
    let legends = |k: usize| {
        vec![
            line(&format!("Figure {k}.1 A legend for a figure that is not drawn here."), k, 72.0, 300.0, 9.0),
            line(&format!("Figure {k}.2 Another legend for a figure not drawn."), k, 72.0, 600.0, 9.0),
        ]
    };
    let mut p4 = vec![line("above or below the data) is unimportant, and the rest of it goes on here.", 3, 72.0, 100.0, 10.0)];
    p4.extend(justified(3, 130.0, 4, "last"));
    let pages = vec![p1, legends(1), legends(2), p4]
        .into_iter()
        .map(|lines| Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() })
        .collect();
    let book = book_of(pages);
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(h.contains("(whether the line is above or below the data) is unimportant"), "{h}");
}

#[test]
fn a_books_code_listing_is_preformatted() {
    let mut pages = Vec::new();
    for pno in 0..22 {
        let mut ls = para(LOREM, pno, 72.0, 100.0, 6, 60);
        if pno == 5 {
            let code = [("for epoch in range(100):", 0), ("for i, data in enumerate(loader):", 1), ("pred = model(x_batch)", 2), ("loss.backward()", 2), ("scheduler.step()", 1)];
            for (j, (t, indent)) in code.iter().enumerate() {
                let mut l = line(t, pno, 90.0 + 16.0 * *indent as f64, 220.0 + 9.5 * j as f64, 8.0);
                l.mono = 1.0;
                ls.push(l);
            }
            ls.push(line("Figure 5.1 Sample code for training a network.", pno, 90.0, 275.0, 9.0));
            ls.extend(para(LOREM, pno, 72.0, 300.0, 4, 60));
        }
        pages.push(Page { width: 612.0, height: 792.0, lines: ls, graphics: PageGraphics::default() });
    }
    let book = notes_book(pages, "book");
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    // (the test lines are 0.5 em a character: 16 pt is 4 characters at 8 pt)
    assert!(h.contains("<figure class=\"code\"><pre><code>for epoch in range(100):\n    for i, data in enumerate(loader):\n        pred = model(x_batch)"), "{h}");
    assert!(h.contains("\n    scheduler.step()</code></pre><figcaption>Figure 5.1 Sample code"), "{h}");
}

#[test]
fn book_end_sections_dates_and_copyright_year() {
    assert!(book::is_end_section("Notes"));
    assert!(book::is_end_section("Problems"));
    assert!(!book::is_end_section("Notes on the method"));
    assert!(book::is_date_line("February 8, 2026"));
    assert!(book::is_date_line("8 February 2026"));
    assert!(!book::is_date_line("In February 2026 we"));
    let paras = vec![
        Para::new(vec![line("February 8, 2026", 0, 72.0, 100.0, 10.0)], 0, Kind::Text),
        Para::new(vec![line("Copyright in this work has been licensed; the final version was released in December 2023.", 1, 72.0, 100.0, 9.0)], 1, Kind::Text),
    ];
    assert_eq!(book::copyright_year(&paras), Some(2023));
}

#[test]
fn index_sub_entries_and_end_sections_in_a_book() {
    // a 22-page book whose chapter has a Notes section and whose last pages are an index with sub-entries
    let mut pages = Vec::new();
    for pno in 0..22 {
        let mut ls = para(LOREM, pno, 72.0, 100.0, 6, 60);
        if pno == 3 {
            ls.push(bold(line("Notes", pno, 72.0, 200.0, 10.0)));
            ls.extend(para(LOREM, pno, 72.0, 220.0, 3, 60));
        }
        if pno >= 20 {
            ls = vec![];
            if pno == 20 {
                ls.push(bold(line("Index", pno, 72.0, 80.0, 18.0)));
            }
            for k in 0..8 {
                let y = 120.0 + 36.0 * k as f64;
                ls.push(line(&format!("entry {pno}{k}, {}", 3 + k), pno, 72.0, y, 8.0));
                ls.push(line(&format!("sub {pno}{k}, {}", 40 + k), pno, 84.0, y + 12.0, 8.0));
                ls.push(line(&format!("other {pno}{k}, {}", 50 + k), pno, 84.0, y + 24.0, 8.0));
            }
        }
        pages.push(Page { width: 612.0, height: 792.0, lines: ls, graphics: PageGraphics::default() });
    }
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages, &mut r, &log);
    an.work_type = "book".into();
    an.book.outline = vec![
        OutlineEntry { title: "Chapter One".into(), level: 1, page: 1, y: 0.0 },
        OutlineEntry { title: "Index".into(), level: 1, page: 20, y: 0.0 },
    ];
    let paras = an.analyze();
    let body = an.body_size;
    let info = an.book.clone();
    let opts = Options { offline: true, ..Default::default() };
    let book = assemble_book(paras, PaperMeta::default(), &PaperMeta::default(), body, &opts, &info).unwrap();
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(h.contains("<p class=\"index\">entry 200, 3</p><p class=\"index sub\">sub 200, 40</p>"), "{h}");
    assert!(book.chapters.iter().any(|c| c.headings.iter().any(|x| x.level == 2 && x.title == "Notes")), "{h}");
}

#[test]
fn a_problems_label_starts_its_paragraph() {
    let problem = |label: &str, rest: &str, y: f64| {
        let mut l = line(&format!("{label} {rest}"), 0, 72.0, y, 9.0);
        l.bbox.x1 = 522.0;
        l.spans = vec![Span { text: label.into(), bold: true, ..Default::default() }, Span { text: format!(" {rest}"), ..Default::default() }];
        l
    };
    let mut p1 = vec![bold(line("A Tiny Test Paper About Problems", 0, 150.0, 60.0, 18.0)), bold(line("1 Introduction", 0, 72.0, 100.0, 12.0))];
    p1.extend(justified(0, 120.0, 4, "first"));
    p1.push(problem("Problem 1.1", "Show that the model is linear in its parameters and that its loss is", 200.0));
    let mut end = line("convex in all of them, which ends the problem.", 0, 72.0, 210.0, 9.0);
    end.bbox.x1 = 522.0;
    p1.push(end);
    p1.push(problem("Problem 1.2", "Suppose that the data are drawn from a normal distribution with an", 220.0));
    p1.extend(justified(0, 260.0, 4, "last"));
    let pages = vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: justified(1, 80.0, 6, "next"), graphics: PageGraphics::default() },
    ];
    let book = book_of(pages);
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(h.contains("ends the problem.</p><p><strong>Problem 1.2</strong>"), "{h}");
}

#[test]
fn a_footnotes_line_is_never_part_of_an_equation() {
    let mut l = line("= ϕ0 + Σi ϕizi. Any other type of", 0, 72.0, 660.0, 8.0);
    l.math = 0.4;
    assert!(equations::foot_type(&l, 10.0, 792.0));
    let mut body = line("= ϕ0 + Σi ϕizi. Any other type of", 0, 72.0, 660.0, 10.0);
    body.math = 0.4;
    assert!(!equations::foot_type(&body, 10.0, 792.0));
    assert!(!equations::foot_type(&line("i = 1", 0, 72.0, 660.0, 7.0), 10.0, 792.0));
}

// MARK: - A figure on a page of its own, its caption over the next figure

const FIG1_LEGEND: [&str; 3] = [
    "Fig. 1 Boxes in grey across the whole page. a, Two boxes side by side, each drawn as a",
    "vector rectangle in its own shade. b, One wide box below them, in a lighter shade of",
    "grey, drawn last.",
];
const FIG2_LEGEND: [&str; 3] = [
    "Fig. 2 | A picture placed with room for its caption. a, The picture is a raster image that",
    "reaches below this legend, which is drawn over its white margin. b, The legend must not",
    "be part of the picture.",
];

/// A preprint laid out as bioRxiv's KaroSpace (10.64898/2026.03.10.710790): Fig. 1 fills page 2
/// with no caption, its caption heads page 3 above Fig. 2, whose picture has room for its own
/// caption, drawn over the picture's white.
/// `extra_lines` go on the page of Fig. 1.
fn figure_pages(extra_lines: Vec<PLine>) -> Vec<Page> {
    let mut p1 = vec![bold(line("A Tiny Test Paper About Placed Figures", 0, 72.0, 60.0, 18.0))];
    p1.extend(para(LOREM, 0, 72.0, 100.0, 12, 80));
    let mut g2 = PageGraphics::default();
    for r in [R::new(60.0, 72.0, 300.0, 372.0), R::new(310.0, 72.0, 550.0, 372.0), R::new(60.0, 382.0, 550.0, 712.0)] {
        g2.drawings.push(r);
    }
    let mut p3: Vec<PLine> = FIG1_LEGEND.iter().enumerate().map(|(i, t)| line(t, 2, 72.0, 72.0 + 12.0 * i as f64, 9.0)).collect();
    p3.extend(FIG2_LEGEND.iter().enumerate().map(|(i, t)| line(t, 2, 72.0, 608.0 + 12.0 * i as f64, 9.0)));
    let mut g3 = PageGraphics::default();
    g3.images.push(R::new(59.0, 132.0, 539.0, 724.0));
    vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: extra_lines, graphics: g2 },
        Page { width: 612.0, height: 792.0, lines: p3, graphics: g3 },
    ]
}

#[test]
fn a_full_page_figure_takes_the_caption_at_the_top_of_the_next_page() {
    let (paras, _) = analyse(figure_pages(vec![]));
    let figs: Vec<(usize, R)> = paras.iter().filter(|p| p.kind == Kind::Figure).map(|p| (p.page, p.bbox())).collect();
    assert_eq!(figs.len(), 2, "{figs:?}");
    // the picture on page 3 stops above the legend drawn over it
    assert!(figs[1].1.y0 >= 131.0 && figs[1].1.y1 < 608.0, "{figs:?}");
    let book = book_of(figure_pages(vec![]));
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    let cap = |h: &str, img: &str| {
        let f = h.split("<figure>").find(|f| f.contains(img)).unwrap_or_default().to_string();
        f.split("<figcaption>").nth(1).and_then(|c| c.split("</figcaption>").next()).unwrap_or_default().to_string()
    };
    let c1 = cap(&h, "p2-figure1");
    let c2 = cap(&h, "p3-figure1");
    assert!(c1.starts_with("Fig. 1 Boxes in grey") && c1.ends_with("drawn last."), "{h}");
    assert!(c2.contains("Fig. 2 | A picture placed") && c2.ends_with("part of the picture."), "{h}");
}

#[test]
fn a_biorxiv_header_in_pieces_is_noise() {
    // on a page that is all figure the header's pieces come in another order, as one line or several
    let jumbled = "The copyright holder for thisthis version posted March 12, 2026. ; https://doi.org/10.64898/2026.03.10.710790doi: bioRxiv preprint";
    let mut header = vec![line(jumbled, 1, 60.0, 7.0, 8.0)];
    let mut x = 60.0;
    for t in ["(which was not certified by peer review) is the author/funder,", "bioRxiv preprint", "The copyright holder for this"] {
        let l = line(t, 1, x, 16.0, 8.0);
        x = l.bbox.x1 + 3.0;
        header.push(l);
    }
    let book = book_of(figure_pages(header));
    let h: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(!h.contains("copyright holder") && !h.contains("bioRxiv preprint"), "{h}");
}

/// The same pages as a PDF, after a title page: the body text sits on white bands (a Word paragraph
/// with white shading), Fig. 1 is vector shapes on a page of its own, Fig. 2 a raster image with room
/// for its legend.
fn figure_pages_pdf() -> Vec<u8> {
    fn t(font: &str, size: f64, x: f64, top: f64, s: &str) -> String {
        format!("BT /{font} {size} Tf {x} {} Td ({s}) Tj ET\n", 792.0 - top - size)
    }
    let p0 = t("F1", 18.0, 72.0, 60.0, "A Tiny Test Paper About Placed Figures");
    // (the first page's frames that hold running text are no figures anyway: the bands on the next page)
    let mut p1 = String::new();
    for (i, l) in wrap(COLUMNS_BODY, 80).iter().enumerate() {
        let top = 72.0 + 15.0 * i as f64;
        p1 += &format!("1 1 1 rg 70 {} 460 15 re f 0 g\n", 792.0 - top - 15.0);
        p1 += &t("F2", 11.0, 72.0, top + 2.0, l);
    }
    let mut p2 = "0.5 g 60 420 240 300 re f 0.3 g 310 420 240 300 re f 0.7 g 60 80 490 330 re f 0 g\n".to_string();
    p2 += &t("F1", 10.0, 62.0, 60.0, "a");
    let mut p3: String = FIG1_LEGEND.iter().enumerate().map(|(i, l)| t("F2", 9.0, 72.0, 72.0 + 12.0 * i as f64, l)).collect();
    p3 += "q 480 0 0 592 59 68 cm /Im1 Do Q\n";
    p3 += &FIG2_LEGEND.iter().enumerate().map(|(i, l)| t("F2", 9.0, 72.0, 608.0 + 12.0 * i as f64, l)).collect::<String>();
    let image = "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 \
                 /Filter /ASCIIHexDecode /Length 9 >>\nstream\n4080C0FF>\nendstream";
    pdf_with(&[p0, p1, p2, p3], "A Tiny Test Paper About Placed Figures", &["Helvetica-Bold", "Times-Roman"], Some(image))
}

/// The bioRxiv layout end to end: the white bands don't make the text pages figures, each figure has
/// its own legend, and the figures cut for an XML version without them are the right ones, without
/// any legend in them. `P2E_TEST_PDF_DIR` keeps the PDF there (to try it with the Swift converter).
#[test]
#[ignore]
fn pdfium_full_page_figure_and_white_shading() {
    let dir = tmp("placed");
    let pdf = dir.join("placed.pdf");
    let data = figure_pages_pdf();
    std::fs::write(&pdf, &data).unwrap();
    if let Some(keep) = std::env::var_os("P2E_TEST_PDF_DIR") {
        std::fs::copy(&pdf, PathBuf::from(keep).join("placed.pdf")).unwrap();
    }
    let opts = Options { offline: true, ..Default::default() };
    let r = super::super::convert_file_with(&pdf, &dir, &opts).unwrap();
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(norm(&r.fulltext).contains(&norm(COLUMNS_BODY)), "{}", r.fulltext);
    assert_eq!(r.images, 2);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&r.file).unwrap()).unwrap();
    let mut h = String::new();
    for i in 1..10 {
        let n = format!("EPUB/text/ch{i:02}.xhtml");
        if z.by_name(&n).is_ok() {
            h += &read(&mut z, &n);
        }
    }
    assert!(h.contains(&format!("p3-figure1.png\" alt=\"Figure\"/><figcaption>{}", norm(&FIG1_LEGEND.join(" ")))), "{h}");
    assert!(h.contains(&norm(&FIG2_LEGEND.join(" "))), "{h}");

    let figs = figures_by_label(&data, &|_| {});
    let mut keys: Vec<(&String, &str)> = figs.iter().map(|(k, v)| (k, v.file_name.as_str())).collect();
    keys.sort();
    assert!(keys.len() == 2 && keys[0].1.starts_with("p3-") && keys[1].1.starts_with("p4-"), "{keys:?}");
    // Fig. 2 is the picture above its legend: 480 × 476 pt (and 4 pt around), not the 592 pt of the image
    let img = image::load_from_memory(&figs["fig 2"].data).unwrap();
    let ratio = img.height() as f64 / img.width() as f64;
    assert!(ratio < 1.02, "{} × {}", img.width(), img.height());
    std::fs::remove_dir_all(dir).ok();
}

/// A title's lines that the page's order put elsewhere join it (a logo between the first line and
/// the rest), a subtitle in smaller type right under it is part of it, and a label before it
/// ("Data Descriptor:", "Title:") is not.
#[test]
fn the_title_keeps_its_lines_and_subtitle_and_loses_its_label() {
    let title_of = |p1: Vec<PLine>| {
        let mut lines = p1;
        lines.extend(para(LOREM, 0, 72.0, 300.0, 8, 90));
        let p2 = Page { width: 612.0, height: 792.0, lines: para(LOREM, 1, 72.0, 100.0, 8, 90), graphics: PageGraphics::default() };
        let (paras, _) = analyse(vec![Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() }, p2]);
        paras.iter().filter(|p| p.kind == Kind::Title).map(|p| p.text()).collect::<Vec<_>>()
    };
    // (the logo's text between the title's first line and the others, in the page's order)
    assert_eq!(
        title_of(vec![
            bold(line("Temporal and spatial variability in", 0, 184.0, 66.0, 22.0)),
            line("PeerJ", 0, 40.0, 80.0, 12.0),
            bold(line("snow cover over the Xinjiang Uygur", 0, 184.0, 92.5, 22.0)),
            bold(line("Autonomous Region, China", 0, 184.0, 119.0, 22.0)),
        ]),
        vec!["Temporal and spatial variability in snow cover over the Xinjiang Uygur Autonomous Region, China"]
    );
    assert_eq!(
        title_of(vec![
            bold(line("Homonymous hemianopia due to cerebral venous thrombosis", 0, 51.0, 87.0, 20.0)),
            bold(line("A case report", 0, 51.0, 112.0, 16.0)),
            line("Woo Seok Choi, MDa, Sook Hyun Yoon, MDa", 0, 51.0, 154.0, 10.5),
        ]),
        vec!["Homonymous hemianopia due to cerebral venous thrombosis: A case report"]
    );
    assert_eq!(without_title_label("Data Descriptor: A catalogue of 136 microbial draft genomes"), "A catalogue of 136 microbial draft genomes");
    assert_eq!(without_title_label("Title: A Unified World Model in Human Posterior Parietal Cortex"), "A Unified World Model in Human Posterior Parietal Cortex");
    assert_eq!(without_title_label("Review: what we know"), "what we know");
    assert_eq!(without_title_label("SARS-CoV-2: a new virus"), "SARS-CoV-2: a new virus");
    assert_eq!(without_title_label("Hacking the Cell: Network Intrusion by E1A"), "Hacking the Cell: Network Intrusion by E1A");
}

/// The document information's author is the paper's only when it names people the first page
/// names: not a log-in, a role or a company ("csproduction", "Mosud.Ali", "Technical Editor").
#[test]
fn typesetters_are_no_authors() {
    for n in ["csproduction", "Mosud.Ali", "sufi01", "Technical Editor", "Medknow Publications Pvt Ltd", "Compaq", "10061", "Unknown"] {
        assert!(!person_name(n), "{n}");
    }
    for n in ["Woo Seok Choi", "M.A. (Ken) Kenward", "Jorge A. Delgado D.", "Małgorzata Wiśniewska"] {
        assert!(person_name(n), "{n}");
    }
    let mut lines = vec![
        bold(line("Effect of electronic patient record use on mortality", 0, 72.0, 80.0, 18.0)),
        line("Victor E Pollak and Jonathan A Lorch", 0, 72.0, 120.0, 11.0),
    ];
    lines.extend(para(LOREM, 0, 72.0, 300.0, 8, 90));
    let pages = vec![Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() }];
    let (paras, _) = analyse(pages.clone());
    let mut r = White;
    let log = |_: &str| {};
    let an = Analyzer::new(pages, &mut r, &log);
    let guess = |author: &str| an.meta_guess(&paras, &DocInfo { author: author.into(), ..Default::default() }, || None).authors;
    // (then the byline under the title gives them)
    let byline = vec!["Victor E Pollak", "Jonathan A Lorch"];
    assert_eq!(guess("Mosud.Ali"), byline);
    assert_eq!(guess("Justine Rizon"), byline, "a name the first page doesn't give");
    assert_eq!(guess("Victor E Pollak; Jonathan A Lorch"), vec!["Victor E Pollak", "Jonathan A Lorch"]);
    assert_eq!(guess("Victor E Pollak {et al.}"), vec!["Victor E Pollak"]);
}

/// Heading levels: under known sections in bold, a heading as large but not bold, or smaller, is a
/// subsection; a bold paragraph's lines in lower case, the keywords and a running foot with a web
/// address are no headings; a bold heading's lower-case second line goes on it.
#[test]
fn subsections_under_known_sections_and_no_headings_in_lower_case() {
    let mut p0 = vec![bold(line("A Paper About Levels of Headings", 0, 72.0, 60.0, 18.0))];
    p0.push(bold(line("Introduction", 0, 72.0, 100.0, 11.0)));
    p0.extend(para(LOREM, 0, 72.0, 120.0, 30, 90));
    let mut p1 = vec![bold(line("Methods", 1, 72.0, 100.0, 11.0))];
    p1.push(line("Experimental animals", 1, 72.0, 126.0, 11.0));
    p1.extend(para(LOREM, 1, 72.0, 146.0, 4, 90));
    p1.push(bold(line("Accelerated spinal cord atrophy in cases", 1, 72.0, 200.0, 9.5)));
    p1.push(bold(line("with brain lesions", 1, 72.0, 211.0, 9.5)));
    p1.extend(para(LOREM, 1, 72.0, 230.0, 4, 90));
    p1.push(bold(line("and can predict spinal cord degeneration", 1, 72.0, 290.0, 9.0)));
    p1.extend(para(LOREM, 1, 72.0, 305.0, 3, 90));
    p1.push(bold(line("Keywords: Neuroinflammation; Spinal cord", 1, 72.0, 350.0, 9.0)));
    p1.extend(para(LOREM, 1, 72.0, 365.0, 3, 90));
    p1.push(bold(line("Results", 1, 72.0, 420.0, 11.0)));
    p1.extend(para(LOREM, 1, 72.0, 440.0, 4, 90));
    p1.push(bold(line("11 www.ecancermedicalscience.com", 1, 72.0, 500.0, 11.0)));
    p1.extend(para(LOREM, 1, 72.0, 520.0, 4, 90));
    let (paras, _) = analyse(vec![
        Page { width: 612.0, height: 792.0, lines: p0, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
    ]);
    let heads: Vec<(usize, String)> = paras.iter().filter(|p| p.kind == Kind::Heading).map(|p| (p.level, p.text())).collect();
    assert_eq!(
        heads,
        vec![
            (1, "Introduction".to_string()),
            (1, "Methods".to_string()),
            (2, "Experimental animals".to_string()),
            (2, "Accelerated spinal cord atrophy in cases with brain lesions".to_string()),
            (1, "Results".to_string()),
        ]
    );
}

const REVIEW_BODY: &str = "Boxes are everywhere in science and their careful study rewards the patient reader with \
    insight into containers of every kind, from cardboard to the abstract sets used by mathematicians, and we \
    describe here a few simple experiments with grey rectangles drawn on a page, measured by a ruler and \
    recorded in a notebook for later analysis by the authors (Figure 1), who are grateful to everyone who \
    helped with the boxes during the long winter months of this year and the next (Figure 2).";
const REVIEW_LEGEND1: [&str; 3] = ["Figure 1. Two boxes side by side over", "a wide one.", "(A) The left box. (B) The right box. (C) The wide box below them."];
const REVIEW_LEGEND2: [&str; 3] = ["Figure 2. One narrow box over a wide", "one.", "(A) The narrow box. (B) The wide box, drawn last."];

/// A journal's review build, laid out as Editorial Manager makes them: the submission's form (in a
/// ruled table), the manuscript under its banner ("Manuscript" / "Click here to view linked
/// References"), double-spaced, its figure legends in the text; the figures one to a page under the
/// banner of their file ("Figure" / "Click here to access/download;Figure;Figures.pdf"), the first
/// labelled "Figure 1" at the foot of the page, its panels far apart, the second with no label; a
/// declaration form. The legends' titles run onto a second line. The same PDF as the Swift
/// `ReviewBuildTests`.
pub(crate) fn review_pdf() -> Vec<u8> {
    // (`top`: the top of the line's type, from the top of the page)
    fn t(font: &str, size: f64, x: f64, top: f64, s: &str) -> String {
        format!("BT /{font} {size} Tf {x} {} Td ({s}) Tj ET\n", 792.0 - top - size)
    }
    let mut form = t("F1", 16.0, 280.0, 40.0, "Journal of Tests") + &t("F2", 12.0, 250.0, 88.0, "--Manuscript Draft--");
    let rows = [
        ("Manuscript Number:", ""),
        ("Full Title:", "A Tiny Paper Under Review"),
        ("Article Type:", "Research Article"),
        ("Keywords:", "boxes; rectangles"),
        ("Order of Authors:", "Ada Lovelace"),
        ("Abstract:", "We describe boxes drawn on a page."),
    ];
    for (i, (k, v)) in rows.iter().enumerate() {
        let top = 120.0 + 40.0 * i as f64;
        form += &t("F2", 10.0, 50.0, top, k);
        form += &t("F2", 10.0, 190.0, top, v);
        form += &format!("0.5 w 44 {y} m 568 {y} l S\n", y = 792.0 - top - 20.0);
    }
    form += "0.5 w 44 412 524 280 re S 180 412 m 180 692 l S\n";
    let banner = |item: &str, right: &[&str]| {
        let mut s = t("F2", 9.4, 5.0, 4.7, item);
        for (i, r) in right.iter().enumerate() {
            s += &t("F2", 9.4, 306.0, 4.7 + 10.0 * i as f64, r);
        }
        s
    };
    let mut ms = banner("Manuscript", &["Click here to view linked References"])
        + &t("F1", 16.0, 160.0, 80.0, "A Tiny Paper Under Review")
        + &t("F2", 12.0, 210.0, 120.0, "Ada Lovelace and Alan Turing")
        + &t("F1", 12.0, 72.0, 170.0, "Introduction");
    let body = wrap(REVIEW_BODY, 80);
    for (i, l) in body.iter().enumerate() {
        ms += &t("F2", 12.0, 72.0, 200.0 + 21.0 * i as f64, l);
    }
    for (i, l) in body.iter().enumerate() {
        ms += &t("F2", 12.0, 72.0, 420.0 + 21.0 * i as f64, l);
    }
    let mut legends = t("F1", 12.0, 72.0, 72.0, "Figure legends");
    for (k, leg) in [REVIEW_LEGEND1, REVIEW_LEGEND2].iter().enumerate() {
        let top = 110.0 + 110.0 * k as f64;
        // (the title in bold on two lines, the rest in roman)
        legends += &t("F1", 12.0, 72.0, top, leg[0]);
        legends += &t("F1", 12.0, 72.0, top + 21.0, leg[1]);
        legends += &t("F2", 12.0, 72.0, top + 42.0, leg[2]);
    }
    legends += &t("F1", 12.0, 72.0, 360.0, "References");
    legends += &t("F2", 12.0, 72.0, 390.0, "1. Someone. A paper about boxes. Journal of Boxes 2020.");
    // (y of a box from its top and bottom, from the top of the page)
    let rect = |g: f64, x0: f64, top: f64, x1: f64, bottom: f64| format!("{g} g {x0} {} {} {} re f 0 g\n", 792.0 - bottom, x1 - x0, bottom - top);
    let fig1 = banner("Figure", &["Click here to", "access/download;Figure;Figures.pdf"])
        + &rect(0.4, 60.0, 60.0, 300.0, 300.0)
        + &rect(0.7, 320.0, 60.0, 550.0, 300.0)
        + &rect(0.5, 60.0, 520.0, 550.0, 700.0)
        + &t("F1", 12.0, 62.0, 44.0, "A")
        + &t("F1", 12.0, 322.0, 44.0, "B")
        + &t("F1", 12.0, 62.0, 504.0, "C")
        + &t("F1", 10.0, 528.0, 757.0, "Figure 1");
    let fig2 = rect(0.3, 150.0, 60.0, 460.0, 380.0) + &rect(0.6, 60.0, 400.0, 550.0, 720.0) + &t("F1", 12.0, 62.0, 44.0, "A");
    let decl = banner("Declaration of Interests form", &[])
        + &t("F1", 14.0, 72.0, 70.0, "DECLARATION OF INTERESTS FORM")
        + &t("F2", 12.0, 72.0, 110.0, "Please declare any competing interests of the authors on this form.");
    pdf_of(&[form, ms, legends, fig1, fig2, decl], "")
}

/// A review build: the form and the declaration are left out and the banners go, the title is the
/// manuscript's, and each figure page is one figure, all of the page but the banner, numbered by its
/// label or its place, where its legend is in the text with all of it as its caption.
#[test]
#[ignore]
fn pdfium_review_build_figures_with_their_legends() {
    let data = review_pdf();
    if let Some(keep) = std::env::var_os("P2E_TEST_PDF_DIR") {
        std::fs::write(PathBuf::from(keep).join("review.pdf"), &data).unwrap();
    }
    let opts = Options { offline: true, ..Default::default() };
    let book = build(&data, &PaperMeta::default(), &opts).unwrap();
    let html: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert_eq!(book.meta.title, "A Tiny Paper Under Review");
    for t in ["Manuscript Number", "Article Type", "Click here", "access/download", "DECLARATION", "competing interests"] {
        assert!(!html.contains(t) && !book.meta.affiliations_html.contains(t), "{t}: {html}");
    }
    let figs: Vec<&BookImage> = book.images.iter().filter(|i| !i.file_name.contains("cover")).collect();
    assert_eq!(figs.len(), 2, "{:?}", figs.iter().map(|i| &i.file_name).collect::<Vec<_>>());
    let caption = |n: usize| {
        let f = html.split("<figure>").nth(n).unwrap_or_default();
        let c = f.split("<figcaption>").nth(1).and_then(|c| c.split("</figcaption>").next()).unwrap_or_default();
        (f.split("src=\"../images/").nth(1).and_then(|s| s.split('"').next()).unwrap_or_default().to_string(), c.to_string())
    };
    let (img1, cap1) = caption(1);
    let (img2, cap2) = caption(2);
    assert!(img1.starts_with("p3-") && img2.starts_with("p4-"), "{img1} {img2}");
    // (the titles in bold)
    let plain = |s: &str| re!(r"<[^>]+>").replace_all(s, "").into_owned();
    assert!(cap1.starts_with("<strong>Figure 1."), "{cap1}");
    assert_eq!(plain(&cap1), REVIEW_LEGEND1.join(" "));
    assert_eq!(plain(&cap2), REVIEW_LEGEND2.join(" "));
    assert!(html.contains("alt=\"Figure 1\"") && html.contains("alt=\"Figure 2\""), "{html}");
    // (in the legends' place, and nothing else of them left in the text)
    assert!(html.find("Figure legends").unwrap() < html.find("<figure>").unwrap());
    assert_eq!(html.matches("The left box").count(), 1, "{html}");
    // Figure 1 is all of its page: panels A and B and, far below them, C (490 × 656 pt with its letters)
    let img = image::load_from_memory(&figs.iter().find(|i| i.file_name == img1).unwrap().data).unwrap();
    let ratio = img.height() as f64 / img.width() as f64;
    assert!(ratio > 1.25, "{} × {}", img.width(), img.height());
    assert!(!html.contains(">Figure 1<"), "the page's label is no caption: {html}");
}

/// The review build's pieces found on their own: the form, the banners, what is left out and what is a figure.
#[test]
fn review_build_banners_forms_and_figure_items() {
    let l = |t: &str, x: f64, y: f64| line(t, 0, x, y, 9.4);
    let page = |lines: Vec<PLine>| Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() };
    let b = review::prepare(vec![page(vec![l("Figure", 5.0, 4.7), l("Click here to", 306.0, 4.7), l("access/download;Figure;Figure3.tif", 306.0, 14.7)])]).1.unwrap();
    // (a banner, but no figure on a page without pictures)
    assert!(b.figures.is_empty() && b.kept == vec![0]);
    let form = vec![l("Manuscript Number:", 50.0, 120.0), l("Full Title: A Paper", 50.0, 160.0), l("Order of Authors:", 50.0, 200.0)];
    assert!(review::form_page(&form));
    assert!(!review::form_page(&[l("Abstract: we study boxes", 50.0, 100.0), l("Keywords: boxes", 50.0, 120.0)]));
    // (an ordinary paper is left as it is: no banner, no form)
    let (pages, r) = review::prepare(vec![page(vec![l("Abstract: we study boxes", 50.0, 100.0)])]);
    assert!(r.is_none() && pages.len() == 1);
    // the form, a cover letter and a response to the reviewers go; the manuscript stays, renumbered
    let (pages, r) = review::prepare(vec![
        page(form),
        page(vec![l("Cover Letter", 5.0, 4.7), l("Click here to access/download;Cover Letter;letter.pdf", 306.0, 4.7), l("Dear Editor,", 72.0, 100.0)]),
        page(vec![l("Manuscript", 5.0, 4.7), l("Click here to view linked References", 430.0, 4.7), l("A Paper", 72.0, 100.0)]),
        page(vec![l("Response to Reviewers", 5.0, 4.7), l("We thank the reviewers.", 72.0, 100.0)]),
    ]);
    let r = r.unwrap();
    assert_eq!(r.kept, vec![2]);
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), vec!["A Paper"]);
    assert_eq!(pages[0].lines[0].page, 0);
}

/// The names of a byline, each name's markers left off: a LaTeX technical report's superscripts
/// mixing digits, letters and symbols ("Ada Byron*,1", "Grace Hopper2,a", "Niklaus Wirth†,2,a,b"),
/// "and" before the last, an Elsevier byline's letters set apart, PLOS's full stops; never a
/// subtitle, an article type, a journal or the affiliations.
#[test]
fn byline_names_without_their_markers() {
    let names = |t: &str| byline_names(t, false);
    assert_eq!(
        names("Ada Byron*,1, Alan Turing*,1, Grace Hopper2,a, Donald E. Knuth3,‡, Niklaus Wirth†,2,a,b and Margaret Hamilton†,1").unwrap(),
        vec!["Ada Byron", "Alan Turing", "Grace Hopper", "Donald E. Knuth", "Niklaus Wirth", "Margaret Hamilton"]
    );
    // the next line of the same byline: one name with its markers, or none at all
    assert_eq!(byline_names("Barbara Liskov1,", true).unwrap(), vec!["Barbara Liskov"]);
    assert_eq!(names("Ada Byron a, Alan Turing b, ⁎").unwrap(), vec!["Ada Byron", "Alan Turing"]);
    assert_eq!(names("Ada Byron1., Alan Turing2., Jean-Pierre van der Berg1,3*").unwrap(), vec!["Ada Byron", "Alan Turing", "Jean-Pierre van der Berg"]);
    assert_eq!(names("Ada Byron, MD, PhD, and Martin L. King Jr.").unwrap(), vec!["Ada Byron", "Martin L. King Jr."]);
    assert_eq!(names("J.-P. Sartre¹, M. Curie²").unwrap(), vec!["J.-P. Sartre", "M. Curie"]);
    for t in [
        "1 Example Lab, 2 University of Somewhere, 3 Another Institute",
        "* These authors contributed equally. † These authors jointly supervised this work.",
        "Corresponding author(s): ada@example.org",
        "A Case Study",
        "Research Article",
        "Nature Communications",
        "Methods and Applications",
        "Ada Byron",
        "Deep Learning, Large Language Models and Cells",
    ] {
        assert_eq!(names(t), None, "{t}");
    }
    assert_eq!(iso_date("2026-12-01").as_deref(), Some("2026-12-01"));
    assert_eq!(iso_date("December 1, 2026").as_deref(), Some("2026-12-01"));
    assert_eq!(iso_date("1 December 2026").as_deref(), Some("2026-12-01"));
    assert_eq!(iso_date("Received 1 December 2026"), None);
    // a page of references gives many DOIs: none of them is the paper's
    assert_eq!(lone_doi("Cite this article: … https://doi.org/10.1000/own.2026.1 …").as_deref(), Some("10.1000/own.2026.1"));
    assert_eq!(lone_doi("1. A. Author. J. Chem. 2009. doi:10.1000/ref.2009.1\n2. B. Author. 2010. doi:10.1000/ref.2010.2"), None);
}

/// A LaTeX technical report's first page (as `report_pdf` draws it): the date in the corner above
/// the title, the byline of names with superscript markers, the affiliations, the note on who
/// contributed equally, "Corresponding author(s)", an abstract without a heading and the
/// affiliations' footnote at the foot. The authors and the date come from the page; the footnote is
/// front matter, not the abstract's last paragraph.
#[test]
fn a_reports_byline_and_date_on_the_first_page() {
    let mut p0 = vec![
        line("2026-12-01", 0, 500.0, 28.0, 9.0),
        bold(line("Forecasting Responses of Model Organisms", 0, 62.0, 85.0, 20.0)),
        bold(line("to Many Small Interventions", 0, 62.0, 109.0, 20.0)),
        bold(line("Ada Byron*,1, Alan Turing*,1, Grace Hopper2,a, Edsger Dijkstra2,b, Barbara Liskov1,", 0, 62.0, 145.0, 9.0)),
        bold(line("Donald E. Knuth3,‡, Frances Allen1, Niklaus Wirth†,2,a,b and Margaret Hamilton†,1", 0, 62.0, 158.0, 9.0)),
        line("1Example Lab, 2University of Somewhere, 3Another Institute", 0, 62.0, 182.0, 8.0),
        line("*These authors contributed equally. †These authors jointly supervised this work.", 0, 62.0, 202.0, 8.0),
        line("Corresponding author(s): ada@example.org, margaret@example.org", 0, 62.0, 214.0, 8.0),
    ];
    p0.extend(para(LOREM, 0, 62.0, 250.0, 8, 90));
    p0.push(line("aCardiac Institute; bCenter for Cell Therapy and Department of Pathology; cDepartment of Medicine,", 0, 62.0, 740.0, 6.5));
    p0.push(line("University of Somewhere. ‡Work conducted in collaboration with the Example Lab.", 0, 62.0, 748.0, 6.5));
    let mut p1 = vec![bold(line("1. Introduction", 1, 62.0, 87.0, 13.0))];
    for k in 0..4 {
        p1.extend(para(LOREM, 1, 62.0, 115.0 + 110.0 * k as f64, 8, 90).into_iter().map(|mut l| {
            l.size = 11.0;
            l
        }));
    }
    let pages = vec![
        Page { width: 595.0, height: 842.0, lines: p0, graphics: PageGraphics::default() },
        Page { width: 595.0, height: 842.0, lines: p1, graphics: PageGraphics::default() },
    ];
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages, &mut r, &log);
    let paras = an.analyze();
    let info = DocInfo { year: Some(2027), ..Default::default() };
    let m = an.meta_guess(&paras, &info, || None);
    assert_eq!(
        m.authors,
        vec![
            "Ada Byron", "Alan Turing", "Grace Hopper", "Edsger Dijkstra", "Barbara Liskov", "Donald E. Knuth", "Frances Allen", "Niklaus Wirth",
            "Margaret Hamilton"
        ]
    );
    assert_eq!(m.date, "2026-12-01");
    assert!(m.doi.is_empty());
    let kind = |s: &str| paras.iter().find(|p| p.text().contains(s)).map(|p| p.kind);
    for s in ["Ada Byron", "Example Lab", "contributed equally", "Corresponding author", "Cardiac Institute"] {
        assert_eq!(kind(s), Some(Kind::Front), "{s}");
    }
    assert_eq!(kind("quick brown fox"), Some(Kind::Abstract));
}

/// A LaTeX technical report of three pages (made-up names): the date in the top corner, a title of
/// two lines, a byline of nine names with superscript markers of digits, letters and symbols over
/// two lines, the affiliations, the notes on contributions, "Corresponding author(s)", an abstract
/// without a heading, the affiliations' footnote at the foot; the introduction; and references that
/// give DOIs on the last page. No DOI of its own, and no author in the document information that
/// the page names.
pub(crate) fn report_pdf() -> Vec<u8> {
    fn t(font: &str, size: f64, x: f64, y: f64, s: &str) -> String {
        format!("BT /{font} {size} Tf {x} {y} Td ({s}) Tj ET\n")
    }
    // a line of pieces, every other one raised in small type ("Ada Byron", "*,1", ", Alan Turing", …)
    fn sup(font: &str, size: f64, x: f64, y: f64, pieces: &[&str]) -> String {
        let mut s = format!("BT /{font} {size} Tf {x} {y} Td ");
        for (i, p) in pieces.iter().enumerate() {
            if i % 2 == 1 {
                s += &format!("/F2 {} Tf 3 Ts ({p}) Tj 0 Ts /{font} {size} Tf ", size * 0.7);
            } else {
                s += &format!("({p}) Tj ");
            }
        }
        s + "ET\n"
    }
    let prose = "Predicting how simple organisms respond to many small interventions is central to understanding them and to planning";
    let text = |y0: f64, n: usize, size: f64| -> String {
        (0..n).map(|i| t("F2", size, 62.0, y0 - (size + 2.0) * i as f64, if i + 1 == n { "experiments that test them." } else { prose })).collect()
    };
    let p1 = String::new()
        + &t("F2", 9.0, 500.0, 760.0, "2026-12-01")
        + &t("F1", 20.0, 62.0, 700.0, "Forecasting Responses of Model Organisms")
        + &t("F1", 20.0, 62.0, 676.0, "to Many Small Interventions")
        + &sup("F3", 9.0, 62.0, 640.0, &["Ada Byron", "*,1", ", Alan Turing", "*,1", ", Grace Hopper", "2,a", ", Edsger Dijkstra", "2,b", ", Barbara Liskov", "1", ","])
        + &sup("F3", 9.0, 62.0, 627.0, &["Donald E. Knuth", "3,\\207", ", Frances Allen", "1", ", Niklaus Wirth", "\\206,2,a,b", " and Margaret Hamilton", "\\206,1"])
        + &sup("F2", 8.0, 62.0, 605.0, &["", "1", "Example Lab, ", "2", "University of Somewhere, ", "3", "Another Institute"])
        + &sup("F2", 8.0, 62.0, 585.0, &["", "*", "These authors contributed equally. ", "\\206", "These authors jointly supervised this work."])
        + &t("F2", 8.0, 62.0, 573.0, "Corresponding author\\(s\\): ada@example.org, margaret@example.org")
        + &text(540.0, 10, 10.0)
        + &sup("F2", 6.5, 62.0, 48.0, &["", "a", "Cardiac Institute; ", "b", "Center for Cell Therapy and Department of Pathology; ", "c", "Department of Medicine,"])
        + &sup("F2", 6.5, 62.0, 40.0, &["University of Somewhere. ", "\\207", "Work conducted in collaboration with the Example Lab."]);
    let p2 = String::new() + &t("F1", 13.0, 62.0, 720.0, "1. Introduction") + &text(700.0, 30, 11.0);
    let p3 = String::new()
        + &t("F1", 13.0, 62.0, 720.0, "References")
        + &t("F2", 10.0, 62.0, 700.0, "[1] A. Writer. Boxes in solution. J. Chem. 4:1-9, 2009. doi:10.1000/ref.2009.1")
        + &t("F2", 10.0, 62.0, 686.0, "[2] B. Writer. More boxes. Nat. Boxes 2:3-4, 2010. https://doi.org/10.1000/ref.2010.2")
        + &t("F2", 10.0, 62.0, 672.0, "[3] C. Writer. The last box. Box Lett. 1:1, 2011. doi:10.1000/ref.2011.3");
    pdf_with_fonts(&[p1, p2, p3], "", &["Helvetica-Bold", "Times-Roman", "Times-Bold"])
}

/// [`report_pdf`] through PDFium: the authors and the full date from the first page, no DOI from
/// the references, and the front matter on the title page, the footnote not in the abstract.
/// `P2E_TEST_PDF_DIR` keeps the PDF there (to try it with the Swift converter).
#[test]
#[ignore]
fn pdfium_report_byline_date_and_no_doi_from_the_references() {
    let dir = tmp("report");
    let data = report_pdf();
    if let Some(d) = std::env::var_os("P2E_TEST_PDF_DIR") {
        std::fs::write(PathBuf::from(d).join("report.pdf"), &data).unwrap();
    }
    let pdf = dir.join("report.pdf");
    std::fs::write(&pdf, &data).unwrap();
    assert_eq!(doi_in_pdf(&data), None);
    let opts = Options { offline: true, ..Default::default() };
    let r = super::super::convert_file_with(&pdf, &dir, &opts).unwrap();
    assert_eq!(r.title, "Forecasting Responses of Model Organisms to Many Small Interventions");
    assert_eq!(
        r.meta.authors,
        vec![
            "Ada Byron", "Alan Turing", "Grace Hopper", "Edsger Dijkstra", "Barbara Liskov", "Donald E. Knuth", "Frances Allen", "Niklaus Wirth",
            "Margaret Hamilton"
        ]
    );
    assert_eq!(r.meta.date, "2026-12-01");
    assert_eq!(r.meta.doi, "");
    let mut z = zip::ZipArchive::new(std::fs::File::open(&r.file).unwrap()).unwrap();
    let title = read(&mut z, "EPUB/text/title.xhtml");
    for s in ["Example Lab", "contributed equally", "Corresponding author(s)", "Cardiac Institute"] {
        assert!(title.contains(s), "{s} missing from {title}");
    }
    let abs = read(&mut z, "EPUB/text/ch01.xhtml");
    assert!(abs.contains("Predicting how simple organisms"), "{abs}");
    assert!(!abs.contains("Cardiac Institute"), "{abs}");
    std::fs::remove_dir_all(dir).ok();
}

/// A manuscript's page as a word processor writes it (12 pt, lines 20.7 pt apart, each run placed
/// on its own): a superscript citation range broken over two lines, "41-" at one line's end and "45"
/// at the start of the next, drawn after the rest of that line; and a table whose identifier wraps in
/// its cell ("RRID:IMSR_JAX:00012" / "3"). The Swift converter's PDFTextTests draw the same page.
pub(crate) fn wrapped_pdf() -> Vec<u8> {
    fn t(font: &str, size: f64, x: f64, y: f64, s: &str) -> String {
        format!("BT /{font} {size} Tf 1 0 0 1 {x} {y} Tm ({s}) Tj ET\n")
    }
    let mut c = t("F1", 14.0, 72.0, 740.0, "Small Boxes in a Long Winter")
        + &t("F2", 12.0, 72.0, 716.0, "Ada Lovelace and Alan Turing")
        + &t("F1", 12.0, 72.0, 680.0, "Introduction")
        + &t("F2", 12.0, 72.0, 655.0, "Boxes have been studied for more than a century, and many groups have")
        + &t("F2", 12.0, 72.0, 634.3, "reported that small boxes last longer than large ones in the same room.")
        + &t("F2", 12.0, 72.0, 613.6, "Damp, light and the weight of other boxes all shape the outcome,")
        // (Times-Roman 12 pt: the line is 324.91 pt wide)
        + &t("F2", 12.0, 72.0, 592.9, "and each has been examined in several models of growth and decay")
        + &t("F2", 8.0, 396.91, 597.1, "41-")
        + &t("F2", 12.0, 80.0, 572.2, ". Here we ask whether the same holds for boxes, which have never")
        + &t("F2", 8.0, 72.0, 576.4, "45")
        + &t("F2", 12.0, 72.0, 551.5, "been studied in this way, and we find that dry boxes last longest.")
        + &t("F1", 12.0, 72.0, 515.0, "Key resources table")
        + &t("F1", 9.0, 72.0, 495.0, "REAGENT or RESOURCE")
        + &t("F1", 9.0, 260.0, 495.0, "SOURCE")
        + &t("F1", 9.0, 440.0, 495.0, "IDENTIFIER");
    for (k, (a, b, id, more)) in [
        ("Strain: grey boxes", "The Box Laboratory", "RRID:IMSR_JAX:00012", Some("3")),
        ("Strain: brown boxes", "Box Supplies", "RRID:RGD_734476", None),
        ("ImageJ", "Schneider et al.", "RRID:SCR_003070", None),
    ]
    .iter()
    .enumerate()
    {
        let y = 481.0 - 25.0 * k as f64;
        c += &(t("F2", 9.0, 72.0, y, a) + &t("F2", 9.0, 260.0, y, b) + &t("F2", 9.0, 440.0, y, id));
        if let Some(m) = more {
            c += &t("F2", 9.0, 440.0, y - 11.0, m);
        }
    }
    c += &t("F2", 12.0, 72.0, 390.0, "Boxes were kept in a dry room and weighed every morning.");
    pdf_of(&[c], "Small Boxes in a Long Winter")
}

/// The citation range broken over two lines is one superscript, "41-45" (its "45", a line of its own
/// in PDFium, was dropped as a page number); the identifier's wrapped "3" goes back on its end.
#[test]
#[ignore]
fn pdfium_a_citation_range_and_a_table_cell_wrapped_over_lines() {
    let dir = tmp("wrapped");
    let pdf = dir.join("wrapped.pdf");
    std::fs::write(&pdf, wrapped_pdf()).unwrap();
    if let Some(keep) = std::env::var_os("P2E_TEST_PDF_DIR") {
        std::fs::copy(&pdf, PathBuf::from(keep).join("wrapped.pdf")).unwrap();
    }
    let opts = Options { offline: true, ..Default::default() };
    let r = super::super::convert_file_with(&pdf, &dir, &opts).unwrap();
    let mut z = zip::ZipArchive::new(std::fs::File::open(&r.file).unwrap()).unwrap();
    let html: String = (1..=3).filter_map(|i| z.by_name(&format!("EPUB/text/ch{i:02}.xhtml")).ok().map(|mut f| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).unwrap();
        s
    })).collect();
    assert!(html.contains("growth and decay<sup>41-45</sup>. Here we ask"), "{html}");
    assert!(r.fulltext.contains("RRID:IMSR_JAX:000123"), "{}", r.fulltext);
    assert!(!r.fulltext.contains("RRID:IMSR_JAX:00012 "), "{}", r.fulltext);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn superscripts_and_cell_ends_on_lines_of_their_own_go_back() {
    // a marker raised at a line's start ("45" of "41-" / "45"), the end of an identifier wrapped in
    // its cell; not a column of plain numbers, nor a page number
    let mut ls = vec![
        line(". Here we ask whether the same holds", 0, 80.0, 100.0, 12.0),
        line("45", 0, 72.0, 98.0, 8.0),
        line("RRID:IMSR_JAX:00012", 0, 440.0, 200.0, 9.0),
        line("3", 0, 440.0, 211.0, 9.0),
        line("1234", 0, 300.0, 300.0, 9.0),
        line("5", 0, 300.0, 311.0, 9.0),
        line("12", 0, 300.0, 700.0, 9.0),
    ];
    ls[1].bbox = R::new(72.0, 98.0, 80.0, 106.0);
    ls[3].bbox = R::new(440.0, 211.0, 444.5, 221.0);
    ls[2].bbox.y1 = 210.0;
    notes::attach_markers(&mut ls, 12.0);
    let text: Vec<&str> = ls.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(text, [". Here we ask whether the same holds", "RRID:IMSR_JAX:000123", "1234", "5", "12"]);
    assert!(ls[0].spans[0].sup && ls[0].spans[0].text == "45", "{:?}", ls[0].spans);
    let p = Para::new(vec![ls[0].clone()], 0, Kind::Text);
    assert_eq!(styled(&p), "<sup>45</sup>. Here we ask whether the same holds");
}

#[test]
fn a_superscript_citation_broken_over_lines_is_one() {
    let mut a = line("models of growth and decay41-", 0, 72.0, 100.0, 12.0);
    a.spans = vec![Span { text: "models of growth and decay".into(), ..Default::default() }, Span { text: "41-".into(), sup: true, ..Default::default() }];
    let mut b = line(". Here we ask", 0, 80.0, 120.0, 12.0);
    b.spans = vec![Span { text: "45".into(), sup: true, ..Default::default() }, Span { text: ". Here we ask".into(), ..Default::default() }];
    let mut c = line("as before.1,", 0, 72.0, 140.0, 12.0);
    c.spans = vec![Span { text: "as before.".into(), ..Default::default() }, Span { text: "1,".into(), sup: true, ..Default::default() }];
    let mut d = line("2 Then", 0, 72.0, 160.0, 12.0);
    d.spans = vec![Span { text: "2".into(), sup: true, ..Default::default() }, Span { text: " Then".into(), ..Default::default() }];
    let p = Para::new(vec![a, b, c, d], 0, Kind::Text);
    assert_eq!(styled(&p), "models of growth and decay<sup>41-45</sup>. Here we ask as before.<sup>1,2</sup> Then");
}

/// A Nature comment: no "Abstract", a standfirst in larger type under the title, and the author list
/// printed at the end in bold, with the affiliations and an e-mail after it. The standfirst is the
/// abstract, the section headings after it stay headings, and the author list leaves the text: its
/// names are under the title already, the affiliations and e-mail go to the front matter.
#[test]
fn a_comments_standfirst_and_its_author_list_at_the_end() {
    let mut p1 = vec![
        line("Comment", 0, 72.0, 50.0, 9.0),
        bold(line("Boxes Come in Three Sizes", 0, 72.0, 80.0, 18.0)),
        line("Boxes are everywhere in the lab and yet nobody has counted them properly, so here we", 0, 72.0, 120.0, 12.0),
        line("count every box we could find and propose a scheme that sorts them into three sizes.", 0, 72.0, 135.0, 12.0),
    ];
    p1.extend(para(LOREM, 0, 72.0, 170.0, 8, 90));
    let mut p2 = vec![bold(line("Scale", 1, 72.0, 72.0, 11.0))];
    p2.extend(para(LOREM, 1, 72.0, 92.0, 6, 90));
    p2.push(bold(line("Ada Lovelace1,2 & Alan Turing2", 1, 72.0, 200.0, 10.0)));
    p2.push(line("1Department of Boxes, University of Somewhere, Somewhere, Nowhere.", 1, 72.0, 230.0, 8.0));
    p2.push(line("e-mail: ada@example.org", 1, 72.0, 245.0, 8.0));
    let pages = vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p2, graphics: PageGraphics::default() },
    ];
    let (paras, body) = analyse(pages);
    let extra = PaperMeta { title: "Boxes Come in Three Sizes".into(), authors: vec!["Ada Lovelace".into(), "Alan Turing".into()], ..Default::default() };
    let book = assemble(paras, PaperMeta::default(), &extra, body, &Options { offline: true, ..Default::default() }).unwrap();
    let titles: Vec<&str> = book.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles.first(), Some(&"Abstract"), "{titles:?}");
    assert!(book.chapters[0].html.contains("Boxes are everywhere in the lab"), "{}", book.chapters[0].html);
    assert!(book.chapters[0].html.contains("so here we count every box"), "{}", book.chapters[0].html);
    let all: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert!(all.contains(">Scale<"), "{titles:?}");
    assert!(!all.contains("Alan Turing") && !all.contains("Department of Boxes") && !all.contains("ada@example.org"), "{all}");
    assert!(book.meta.affiliations_html.contains("Department of Boxes"), "{}", book.meta.affiliations_html);
    assert!(book.meta.affiliations_html.contains("ada@example.org"), "{}", book.meta.affiliations_html);
}

/// Science's one-page summary draws vertical column-divider rules as thin full-height stencil
/// images; if they enter figure clustering, they merge the summary figure with the whole page and
/// the page-1 prose filter drops the figure, leaking all its labels into the text.
#[test]
fn summary_page_gutter_rule_images_do_not_swallow_the_figure() {
    let mut p1 = vec![
        bold(line("Single-cell profiling of myeloid cells", 0, 37.0, 105.0, 18.0)),
        line("Ada Lovelace and Alan Turing", 0, 37.0, 140.0, 8.0),
    ];
    p1.extend(para(LOREM, 0, 395.0, 220.0, 8, 42).into_iter().map(|mut l| {
        l.size = 8.0;
        l
    }));
    // Short labels inside the summary figure
    p1.push(line("Arachnoid mater", 0, 140.0, 470.0, 7.0));
    p1.push(line("Pia mater", 0, 140.0, 495.0, 7.0));
    p1.push(line("Microglia", 0, 220.0, 520.0, 7.0));
    // Caption below the summary figure
    p1.extend(para(LOREM, 0, 37.0, 580.0, 6, 55).into_iter().map(|mut l| {
        l.size = 8.0;
        l
    }));
    let mut g = PageGraphics::default();
    // Thin vertical column-divider and horizontal header-rule stencil images
    g.images.push(R::new(201.8, 50.1, 214.1, 717.3));
    g.images.push(R::new(379.8, 50.1, 392.2, 717.3));
    g.images.push(R::new(36.9, 28.3, 558.0, 40.6));
    // Summary figure image spanning across the x=202 column gutter
    g.images.push(R::new(120.0, 450.0, 300.0, 550.0));
    let p2 = Page { width: 594.0, height: 756.0, lines: para(LOREM, 1, 37.0, 80.0, 20, 45), graphics: PageGraphics::default() };
    let (paras, _) = analyse(vec![Page { width: 594.0, height: 756.0, lines: p1, graphics: g }, p2]);
    let figs: Vec<&Para> = paras.iter().filter(|p| p.page == 0 && p.kind == Kind::Figure).collect();
    assert_eq!(figs.len(), 1, "{:?}", figs.iter().map(|p| p.bbox()).collect::<Vec<_>>());
    let text: String = paras.iter().filter(|p| p.page == 0 && p.kind != Kind::Figure).map(|p| p.text()).collect::<Vec<_>>().join("\n");
    assert!(text.contains("Single-cell profiling of myeloid cells"), "{text}");
    assert!(!text.contains("Arachnoid mater") && !text.contains("Pia mater") && !text.contains("Microglia"), "{text}");
}

/// A preprint's long author list on page 1 is not its abstract (it became a first "Abstract" chapter, before the real
/// one); a summary paragraph, which has commas too, still is.
#[test]
fn a_long_author_list_is_not_the_abstract() {
    use super::layout::name_list;
    assert!(name_list("Dabin Jeong1+, Carlo Leonardi1+, Marta Rosa Sallese1,2+, Zichen He1,3+, James J. Sun3-6+, Shadi Shafighi1+, Yinshui Chang1+, Amirhossein Vahidi1+, Adam Boxall1+, Kevin Ly1, Marie Moullet1, Sevda Öğüt14, Liying Jin1, Kangjie Zheng1, Jonas Maaskola1, Mohammad Vali Sanian1,15,16, Sebastian Birk1, Yoh Zen5,6, Vijaya Baskar MS1, Ciro Ramírez-Suástegui1, Cecilia Kyany’a1, Foad J Rouhani3,5,6*, Thomas Mitchell10,11,20* and Mo Lotfollahi1,12,13*"));
    assert!(!name_list("Tissues are organized across spatial scales, from cell-to-cell contacts to multicellular niches and anatomical structures, and disease acts across these levels simultaneously. Routine histology captures tissue morphology, yet decisive molecular states often remain visually hidden, while single-scale models either dilute sparse cellular interactions at coarse scales or lose anatomical context at fine scales. Here, we present SIGMMA, a framework, linking morphology, molecular states, micro-, meso-, and macro-scales."));
    assert!(!name_list("Alpha, Beta, Gamma"));
}

/// A scanned paper: its two pages have no text of their own, only the lines an app recognized in
/// them (boxes of uneven height, no bold or italics, as OCR gives them). Read through
/// `recognized::apply`, they make the reading view as a text PDF's lines do: title, authors,
/// numbered headings in order, body text with its words.
#[test]
fn recognized_lines_make_the_reading_view_of_a_scanned_pdf() {
    use super::recognized::{apply, Recognized, RecognizedLine, RecognizedPage};
    let ocr = |text: &str, x: f64, y: f64, size: f64, k: usize| {
        // a recognized box: the line's height give or take a point or so
        let h = size * 1.2 + [0.0, 0.8, -0.6, 1.1, -0.3][k % 5];
        RecognizedLine { text: text.into(), x0: x, y0: y, x1: x + 0.5 * size * text.chars().count() as f64, y1: y + h }
    };
    let body = |page_lines: &mut Vec<RecognizedLine>, y: f64, n: usize| {
        for l in para(LOREM, 0, 72.0, y, n, 90) {
            let k = page_lines.len();
            page_lines.push(ocr(&l.text, 72.0, l.bbox.y0, 10.0, k));
        }
    };
    let mut p1 = vec![
        ocr("A Scanned Paper About Boxes", 150.0, 80.0, 18.0, 0),
        ocr("Ada Lovelace and Alan Turing", 200.0, 110.0, 11.0, 1),
        ocr("Abstract", 72.0, 150.0, 14.0, 2),
    ];
    body(&mut p1, 172.0, 4);
    p1.push(ocr("1 Introduction", 72.0, 240.0, 14.0, 3));
    body(&mut p1, 262.0, 5);
    let mut p2 = vec![ocr("2 Methods", 72.0, 72.0, 14.0, 4)];
    body(&mut p2, 94.0, 6);
    p2.push(ocr("References", 72.0, 200.0, 14.0, 0));
    p2.push(ocr("1. Someone. A paper. Journal 2020.", 72.0, 222.0, 10.0, 1));
    // the lines in the order an OCR engine may give them: not top to bottom
    p1.reverse();
    let rec: Recognized = [
        (0, RecognizedPage { width: 612.0, height: 792.0, lines: p1 }),
        (1, RecognizedPage { width: 612.0, height: 792.0, lines: p2 }),
    ]
    .into_iter()
    .collect();
    // the scanned pages as PDFium reads them: one picture each, no text
    let mut pages = vec![Page { width: 612.0, height: 792.0, ..Default::default() }; 2];
    for p in pages.iter_mut() {
        p.graphics.images.push(R::new(0.0, 0.0, 612.0, 792.0));
    }
    assert_eq!(apply(&mut pages, &rec), 2);
    assert!(pages.iter().all(|p| p.graphics.images.is_empty()), "a scanned page is not a figure");
    let (paras, body_size) = analyse(pages);
    let opts = Options { offline: true, ..Default::default() };
    let book = assemble(paras, PaperMeta::default(), &PaperMeta::default(), body_size, &opts).unwrap();
    assert_eq!(book.meta.title, "A Scanned Paper About Boxes");
    let titles: Vec<&str> = book.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, vec!["Abstract", "1 Introduction", "2 Methods", "References"]);
    assert!(book.chapters[1].html.contains("the quick brown fox jumps over the lazy dog"), "{}", book.chapters[1].html);
    assert!(book.images.is_empty());
}
