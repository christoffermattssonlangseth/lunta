use super::*;

fn tl(page: u32, text: &str, left: f64, top: f64) -> TextLine {
    TextLine { page, text: text.into(), left, top, right: left + 4.8 * text.chars().count() as f64, bottom: top + 10.0 }
}

fn hl(quote: &str, note: &str, color: &str, position: usize) -> Annotation {
    Annotation {
        id: format!("a{position}"),
        paper_id: "p".into(),
        kind: AnnotationKind::Highlight,
        color: color.into(),
        location: "epub".into(),
        position: position.to_string(),
        quote: quote.into(),
        prefix: String::new(),
        suffix: String::new(),
        note: note.into(),
        created: position as i64,
        modified: 0,
        spans: String::new(),
    }
}

fn meta() -> PaperMeta {
    PaperMeta {
        title: "Spatial maps of the mouse spinal cord".into(),
        authors: vec!["A. Author".into(), "B. Author".into()],
        journal: "Journal of Tests".into(),
        date: "2024".into(),
        doi: "10.1234/test.1".into(),
        ..Default::default()
    }
}

/// Body text of a page: 30 lines of filler, with `lines` (row, text) put in.
fn page(p: u32, lines: &[(usize, &str)], numbers: Option<u32>, printed: Option<&str>) -> Vec<TextLine> {
    let mut out = Vec::new();
    for row in 0..30 {
        let top = 80.0 + 20.0 * row as f64;
        let text = lines.iter().find(|l| l.0 == row).map(|l| l.1.to_string()).unwrap_or_else(|| format!("filler words on page {p} row {row} here"));
        out.push(tl(p, &text, 100.0, top));
        if let Some(n) = numbers {
            out.push(tl(p, &(n + row as u32).to_string(), 60.0, top));
        }
    }
    if let Some(n) = printed {
        out.push(tl(p, n, 290.0, 760.0));
    }
    out
}

fn opts() -> CommentsOptions {
    CommentsOptions::default()
}

fn doc(annotations: &[Annotation], xhtml: Option<&str>, lines: &[TextLine], o: &CommentsOptions) -> String {
    comments_document(&meta(), annotations, xhtml, lines, o, "2026-12-01").markdown
}

#[test]
fn printed_page_numbers_and_counted_lines() {
    let mut lines = Vec::new();
    lines.extend(page(0, &[], None, Some("12")));
    lines.extend(page(1, &[(2, "the cells were segmented with a new method")], None, Some("13")));
    lines.extend(page(2, &[], None, Some("14")));
    let a = hl("the cells were segmented with a new method", "", "blue", 10);
    let md = doc(&[a], None, &lines, &opts());
    assert!(md.contains("**p. 13, l. 3:** “the cells were segmented with a new method”"), "{md}"); // without a note: compact
    let a = hl("the cells were segmented with a new method", "Which method?", "blue", 10);
    let md = doc(&[a], None, &lines, &opts());
    assert!(md.contains("p. 13, l. 3"), "{md}");
    assert!(md.contains("the page number printed on the page"), "{md}");
    assert!(md.contains("counted from the top"), "{md}");
    assert!(md.starts_with("# Comments on Spatial maps of the mouse spinal cord\n"), "{md}");
    assert!(md.contains("1 December 2026"), "{md}");
}

#[test]
fn the_pdfs_own_pages_without_printed_numbers() {
    let mut lines = Vec::new();
    lines.extend(page(0, &[], None, None));
    lines.extend(page(1, &[(0, "a passage on the second page of the PDF")], None, None));
    let md = doc(&[hl("a passage on the second page of the PDF", "n", "yellow", 1)], None, &lines, &opts());
    assert!(md.contains("**p. 2, l. 1**"), "{md}");
    assert!(md.contains("the PDF's page"), "{md}");
}

#[test]
fn margin_line_numbers_are_used() {
    let mut lines = Vec::new();
    lines.extend(page(0, &[], Some(1), Some("1")));
    lines.extend(page(1, &[(4, "expression of the marker genes was quantified"), (5, "in every sample by two observers")], Some(31), Some("2")));
    let md = doc(&[hl("expression of the marker genes was quantified in every sample", "n", "yellow", 1)], None, &lines, &opts());
    assert!(md.contains("**p. 2, l. 35–36**"), "{md}");
    assert!(md.contains("line number (in the margin)"), "{md}");
}

#[test]
fn margin_line_numbers_read_as_part_of_the_line() {
    // PDFKit may give "35 expression of …" as one line
    let mut lines = Vec::new();
    for p in 0..2u32 {
        for row in 0..30usize {
            let n = 1 + 30 * p + row as u32;
            let text = if p == 1 && row == 4 { "expression of the marker genes was quantified".to_string() } else { format!("filler words row {row}") };
            lines.push(tl(p, &format!("{n} {text}"), 60.0, 80.0 + 20.0 * row as f64));
        }
    }
    let md = doc(&[hl("expression of the marker genes", "n", "yellow", 1)], None, &lines, &opts());
    assert!(md.contains("**p. 2, l. 35**"), "{md}");
}

#[test]
fn numbered_every_fifth_line() {
    let mut lines = Vec::new();
    for row in 0..30usize {
        let top = 80.0 + 20.0 * row as f64;
        let text = if row == 7 { "the passage on the eighth line".to_string() } else { format!("filler words row {row}") };
        lines.push(tl(0, &text, 100.0, top));
        if (row + 1) % 5 == 0 {
            lines.push(tl(0, &(row + 1).to_string(), 60.0, top));
        }
    }
    let md = doc(&[hl("the passage on the eighth line", "n", "yellow", 1)], None, &lines, &opts());
    assert!(md.contains("l. 8**"), "{md}");
}

#[test]
fn hyphenated_across_lines() {
    let lines = page(0, &[(9, "Nuclei were first seg-"), (10, "mented and then the ﬁeld of view stitched")], None, None);
    let md = doc(&[hl("Nuclei were first segmented and then the field of view stitched", "Tiles?", "yellow", 1)], None, &lines, &opts());
    assert!(md.contains("**p. 1, l. 10–11**"), "{md}");
}

const XHTML: &str = r#"<html><body><h1>Spatial maps of the mouse spinal cord</h1>
<h2>Introduction</h2><p>Intro text about the cord.</p>
<h2>Results</h2><h3>Cell segmentation</h3><p>We segmented cells with a watershed on the nuclear stain and then grew them.</p>
<figure><img src="../images/f2.png"/><figcaption>Figure 2. Cell types of the dorsal horn. (A) Overview of the section. (B) Clusters in a UMAP. (C) Marker genes of each cluster shown as dots, with expression in colour.</figcaption></figure>
<figure><img src="../images/f5.png"/><figcaption>Figure 5. Validation. (A–F) Smaller panels. (G and H) Quantification of the in situ signal across animals.</figcaption></figure>
<h2>Discussion</h2><p>A missing sentence here.</p>
</body></html>"#;

fn pos(q: &str) -> usize {
    let t = crate::highlight::dom_text(XHTML);
    let b = t.find(q).unwrap();
    t[..b].encode_utf16().count()
}

#[test]
fn sections_and_figure_legends() {
    let lines = page(
        0,
        &[
            (3, "We segmented cells with a water-"),
            (4, "shed on the nuclear stain and then grew them."),
            (12, "Figure 2. Cell types of the dorsal horn. (A) Overview of the section. (B) Clusters in"),
            (13, "a UMAP. (C) Marker genes of each cluster shown as dots, with expression in colour."),
            (20, "Figure 5. Validation. (A–F) Smaller panels. (G and H) Quantification of the in situ"),
            (21, "signal across animals."),
        ],
        None,
        Some("7"),
    );
    let mut lines = lines;
    lines.extend(page(1, &[], None, Some("8")));
    let q1 = "watershed on the nuclear stain";
    let q2 = "Marker genes of each cluster";
    let q3 = "shown as dots, with expression in colour";
    let q4 = "Quantification of the in situ signal";
    let q5 = "A missing sentence here";
    let anns = vec![
        hl(q1, "Which marker?", "blue", pos(q1)),
        hl(q2, "Which genes?", "blue", pos(q2)),
        hl(q3, "Colour scale?", "yellow", pos(q3)),
        hl(q4, "n?", "blue", pos(q4)),
        hl(q5, "Gone from the PDF", "yellow", pos(q5)),
    ];
    let md = doc(&anns, Some(XHTML), &lines, &opts());
    assert!(md.contains("**p. 7, l. 4–5 · Cell segmentation**"), "{md}");
    assert!(md.contains("**Figure 2C (legend) · p. 7, l. 14**"), "{md}");
    // mid-legend: the last panel before the passage
    assert!(md.contains("**Figure 2C (legend) · p. 7, l. 14**\n\n> shown as dots"), "{md}");
    assert!(md.contains("**Figure 5G/H (legend) · p. 7, l. 21–22**"), "{md}");
    assert!(md.contains("**Discussion · location in the PDF not found**"), "{md}");
    // reading order
    let i1 = md.find(q1).unwrap();
    let i4 = md.find(q4).unwrap();
    let i5 = md.find(q5).unwrap();
    assert!(i1 < i4 && i4 < i5);
    let ex = comments_document(&meta(), &anns, Some(XHTML), &lines, &opts(), "2026-12-01");
    assert_eq!((ex.comments, ex.not_located), (5, 1));
}

#[test]
fn no_pdf_sections_only() {
    let q = "watershed on the nuclear stain";
    let md = doc(&[hl(q, "Which marker?", "blue", pos(q))], Some(XHTML), &[], &opts());
    assert!(md.contains("**Cell segmentation**"), "{md}");
    assert!(md.contains("placed by section only"), "{md}");
}

#[test]
fn panels() {
    let at_end = |t: &str| panel(t, t.len());
    assert_eq!(at_end("Figure 2. Title. (A) One. (C) Three"), Some("C".into()));
    assert_eq!(at_end("(G and H) Quant"), Some("G/H".into()));
    assert_eq!(at_end("(D–F) UMAPs"), Some("D–F".into()));
    assert_eq!(at_end("(a, b) Two"), Some("a/b".into()));
    assert_eq!(at_end("Figure 3 | Atlas. a, Schematic of the cord. b, UMAP"), Some("b".into()));
    assert_eq!(at_end("Figure 2. a) Viability of the cells. b) Uptake"), Some("b".into()));
    assert_eq!(at_end("Figure 2. Cells (n = 3) in total"), None);
    // a passage running from panel c into d
    let t = "Figure 1. a) One. c) TEM images (scale bar 50 nm). d) UV–vis spectra";
    assert_eq!(panel(t, t.find("TEM").unwrap() + 4), Some("c–d".into()));
    assert_eq!(panel(t, t.find("(scale").unwrap()), Some("c–d".into()));
    // the label itself at the passage's start
    assert_eq!(panel("Figure 2. (A) One. (C) Marker genes", "Figure 2. (A) One. ".len()), Some("C".into()));
    assert_eq!(caption_label("Figure 2. Cell types"), "Figure 2");
    assert_eq!(caption_label("Fig. 3c shows"), "Figure 3");
    assert_eq!(caption_label("Extended Data Fig. 4 | x"), "Extended Data Figure 4");
    assert_eq!(caption_label("Supplementary Figure S2. x"), "Supplementary Figure S2");
    assert_eq!(caption_label("Table 1. Antibodies"), "Table 1");
}

#[test]
fn summary_mark_bare_and_options() {
    let note = Annotation { quote: String::new(), note: "Overall a solid paper.\n\nMajor: the controls.".into(), kind: AnnotationKind::Note, ..hl("", "", "yellow", 0) };
    let region = FigureRegion { figure: "Figure 3".into(), x: 0.05, y: 0.1, w: 0.2, h: 0.2, shape: "rect".into(), start: pos("Figure 5") as u64, ..Default::default() };
    let mark = Annotation {
        kind: AnnotationKind::FigureMark,
        location: "figure".into(),
        position: serde_json::to_string(&region).unwrap(),
        quote: "Figure 3 (region)".into(),
        note: "Scale bar missing".into(),
        ..hl("", "", "pink", 99)
    };
    let q = "watershed on the nuclear stain";
    let bare = hl(q, "", "yellow", pos(q));
    let all = vec![note.clone(), mark.clone(), bare.clone()];
    let md = doc(&all, Some(XHTML), &[], &opts());
    let s = md.find("## Summary").unwrap();
    assert!(md[s..].starts_with("## Summary\n\nOverall a solid paper.\n\nMajor: the controls.\n\n## Comments"), "{md}");
    assert!(md.contains("**Figure 3, marked region (upper left)**\n\nScale bar missing"), "{md}");
    assert!(md.contains("**Cell segmentation:** “watershed on the nuclear stain”"), "{md}");
    assert!(md.find(q).unwrap() < md.find("Figure 3, marked").unwrap());

    // without the bare highlight, grouped by colour, without the title
    let o = CommentsOptions { include_bare: false, group_by_colour: true, leave_out_title: true, letter: true, include_explanations: true };
    let md = doc(&all, Some(XHTML), &[], &o);
    assert!(md.starts_with("# Review comments\n"), "{md}");
    assert!(!md.contains("Spatial maps") && !md.contains("A. Author") && !md.contains("10.1234"), "{md}");
    assert!(!md.contains(q), "{md}");
    assert!(md.contains("## Pink\n\n**Figure 3, marked region"), "{md}");
    let ex = comments_document(&meta(), &all, Some(XHTML), &[], &o, "2026-12-01");
    assert_eq!(ex.file_name, "Review comments");
    assert!(!String::from_utf8_lossy(&ex.pdf).contains("Spatial maps"));
}

#[test]
fn group_by_colour_keeps_reading_order_in_each() {
    let q1 = "watershed on the nuclear stain";
    let q2 = "Marker genes of each cluster";
    let q3 = "A missing sentence here";
    let anns = vec![hl(q3, "y2", "yellow", pos(q3)), hl(q2, "b", "blue", pos(q2)), hl(q1, "y1", "yellow", pos(q1))];
    let o = CommentsOptions { group_by_colour: true, ..opts() };
    let md = doc(&anns, Some(XHTML), &[], &o);
    let y = md.find("## Yellow").unwrap();
    let b = md.find("## Blue").unwrap();
    assert!(y < b);
    assert!(md.find(q1).unwrap() < md.find(q3).unwrap() && md.find(q3).unwrap() < b);
}

#[test]
fn pdf_is_a_pdf() {
    let q = "watershed on the nuclear stain";
    let long = "A note with Greek α and β, µm, ≤ 0.05, an em dash — and a very long URL https://example.org/a/very/long/path/that/does/not/fit/on/one/line/at/all/and/must/be/broken/somewhere";
    let mut anns: Vec<Annotation> = (0..60).map(|i| hl(q, &format!("{long} {i}"), "yellow", pos(q))).collect();
    anns.push(hl(q, "中文", "yellow", pos(q)));
    let ex = comments_document(&meta(), &anns, Some(XHTML), &[], &opts(), "2026-12-01");
    let s = String::from_utf8_lossy(&ex.pdf);
    assert!(s.starts_with("%PDF-1.4"));
    assert!(s.trim_end().ends_with("%%EOF"));
    let pages = s.matches("/Type /Page ").count();
    assert!(pages >= 3, "{pages}");
    assert!(s.contains(&format!("({pages}) Tj")));
    // xref offsets point at the objects
    let b = &ex.pdf;
    let find = |pat: &[u8]| (0..b.len()).rev().find(|&i| b[i..].starts_with(pat)).unwrap();
    let xref = find(b"\nxref\n") + 1;
    let tail = String::from_utf8_lossy(&b[find(b"startxref\n") + 10..]).to_string();
    let start: usize = tail.lines().next().unwrap().parse().unwrap();
    assert_eq!(start, xref);
    let table = String::from_utf8_lossy(&b[xref..]).to_string();
    for (i, l) in table.lines().skip(3).take(5).enumerate() {
        let off: usize = l[..10].parse().unwrap();
        assert!(b[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
    }
}

/// The PDF read back with PDFium: its text is the document's (`PDFIUM_PATH=… cargo test comments -- --ignored`).
#[cfg(feature = "pdf")]
#[test]
#[ignore]
fn pdfium_reads_the_pdf_back() {
    let q = "watershed on the nuclear stain";
    let ex = comments_document(&meta(), &[hl(q, "Which marker, µm and α?", "yellow", pos(q))], Some(XHTML), &[], &opts(), "2026-12-01");
    let (lines, _) = crate::convert::pdf::text_lines(&ex.pdf).unwrap();
    let text: Vec<&str> = lines.iter().map(|l| l.text.trim()).collect();
    assert!(text.contains(&"Comments on Spatial maps of the mouse spinal cord"), "{text:?}");
    assert!(text.contains(&"Which marker, µm and α?"), "{text:?}");
    assert!(text.contains(&"1 / 1"), "{text:?}");
}

/// A real PDF made with PDFium's help: a manuscript page with line numbers in the margin and a page
/// number at the foot, read with `text_lines` as the desktop and Android apps read it.
#[cfg(feature = "pdf")]
#[test]
#[ignore]
fn pdfium_manuscript_with_line_numbers() {
    let mut content = String::new();
    let mut pages = Vec::new();
    for p in 0..2 {
        content.clear();
        for row in 0..30 {
            let y = 740 - 22 * row;
            let n = 1 + 30 * p + row;
            let text = if p == 1 && row == 6 { "Cells were counted by two blinded obser-".to_string() } else if p == 1 && row == 7 { "vers in every fifth section.".to_string() } else { format!("Filler line {row} of the manuscript text on this page.") };
            content += &format!("BT /F1 9 Tf 50 {y} Td ({n}) Tj ET\nBT /F1 11 Tf 90 {y} Td ({text}) Tj ET\n");
        }
        content += &format!("BT /F1 10 Tf 300 40 Td ({}) Tj ET\n", p + 1);
        pages.push(content.clone());
    }
    let data = tiny_pdf(&pages);
    let (lines, _) = crate::convert::pdf::text_lines(&data).unwrap();
    let md = doc(&[hl("Cells were counted by two blinded observers", "How many?", "yellow", 1)], None, &lines, &opts());
    assert!(md.contains("**p. 2, l. 37–38**"), "{md}\n{lines:?}");
}

#[cfg(feature = "pdf")]
fn tiny_pdf(pages: &[String]) -> Vec<u8> {
    let n = pages.len();
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect::<Vec<_>>().join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    for (i, c) in pages.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", 5 + 2 * i));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

#[test]
fn page_number_beside_a_running_head() {
    // NIH author manuscripts: "Singh et al." and "Page 4" on the same row at the top
    let mut lines = Vec::new();
    for p in 0..3u32 {
        let mut pg = page(p, &[(5, "the passage on page three")], None, None);
        if p != 2 {
            pg.retain(|l| !l.text.starts_with("the passage"));
        }
        pg.push(tl(p, "Singh et al.", 78.0, 37.5));
        pg.push(tl(p, &format!("Page {}", p + 1), 500.0, 37.5));
        lines.extend(pg);
    }
    let md = doc(&[hl("the passage on page three", "n", "yellow", 1)], None, &lines, &opts());
    // the running head's row is the first line
    assert!(md.contains("**p. 3, l. 7**"), "{md}");
    assert!(md.contains("printed on the page"), "{md}");
}
