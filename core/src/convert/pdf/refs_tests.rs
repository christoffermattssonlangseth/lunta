//! Reference lists cut into entries: a numbered list in two columns, across pages and a page of
//! figures, with numbers the PDF gives as lines of their own and entries that start with "de",
//! "van der" or a title (eBioMedicine, "Brain and spinal cord chronic neuroinflammation in multiple
//! sclerosis", Stölting et al. 2026: references 14, 18, 25, 29–31 ran into the entry before them,
//! and on Mac, iPhone and iPad every two-digit number was dropped as a page number, the list
//! ending at 35).

use super::super::layout::*;
use super::super::{assemble, Options, PaperMeta};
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

const LOREM: &str = "the quick brown fox jumps over the lazy dog while seven wizards quietly judge boxing matches";

/// `n` lines of body text in a column at `x0`, from `y`.
fn body(page: usize, x0: f64, y: f64, n: usize) -> Vec<PLine> {
    let words: Vec<&str> = LOREM.split(' ').collect();
    (0..n)
        .map(|i| {
            let mut s = String::new();
            let mut k = i * 3;
            while s.chars().count() < 45 {
                if !s.is_empty() {
                    s.push(' ');
                }
                s += words[k % words.len()];
                k += 1;
            }
            if i == n - 1 {
                s.push('.');
            }
            let mut l = line(&s, page, x0, y + 11.0 * i as f64, 9.0);
            l.bbox.x1 = x0 + 210.0;
            l
        })
        .collect()
}

struct White;
impl Renderer for White {
    fn render(&mut self, _page: usize, r: R, scale: f64) -> Option<image::RgbImage> {
        let (w, h) = ((r.w() * scale).round() as u32, (r.h() * scale).round() as u32);
        Some(image::RgbImage::from_pixel(w.max(1), h.max(1), image::Rgb([255, 255, 255])))
    }
}

/// The entries' text after their numbers (`{n}` stands for the number).
fn entry(n: usize) -> String {
    match n {
        14 => "de Boer A, van den Bosch AMR, Mekkes NJ, et al. Disentangling the heterogeneity of multiple sclerosis. Acta Neuropathol. 2024;147:90.".into(),
        18 => "van den Bosch AMR, van der Poel M, Fransen NL, et al. Profiling of microglia nodules in multiple sclerosis. Nat Commun. 2024;15:1667.".into(),
        25 => "R: A Language and Environment for Statistical Computing; 2023. https://cran.r-project.org.".into(),
        26 => "Capitaine L, Genuer R, Thiébaut R. Random forests for high-dimensional longitudinal data. Stat Methods Med Res. 2021;30:166–184.".into(),
        29 => "van der Vliet D, Di X, Shamorkina TM, et al. Foamy microglia link oxylipins to disease progression. Nat Neurosci. 2026;29:1585–1598.".into(),
        30 => "van den Bosch A, Fransen N, Mason M, et al. Neurofilament light chain levels in multiple sclerosis. Neurol Neuroimmunol Neuroinflamm. 2022;9:e1154.".into(),
        31 => "van den Bosch A, Khoo JH, Lu Z, et al. Microglial states associate with lesion dynamics in multiple sclerosis. Cell Rep. 2026;45:117538.".into(),
        36 => "Kindred JH, Koo PJ, Rudroff T. Glucose uptake of the spinal cord in patients with multiple sclerosis. Spinal Cord. 2014;52:S11–S13.".into(),
        _ => format!("Lesion{n} AB, Other CD, Third EF, et al. A study of lesions in multiple sclerosis number {n}. Ann Neurol. 2020;{n}:100–110."),
    }
}

/// Entry `n` in a column at `x0` from `y`: its number, then its text at the hanging indent (14 pt
/// in), in lines of about 50 characters ("longi-tudinal" broken across two). A number of two digits
/// is a line of its own, as PDFKit reads eBioMedicine's; one digit is on its line.
fn push_entry(lines: &mut Vec<PLine>, n: usize, page: usize, x0: f64, y: &mut f64) {
    let text = entry(n);
    let mut rows: Vec<String> = vec![String::new()];
    if n == 26 {
        rows = vec!["Capitaine L, Genuer R, Thiébaut R. Random forests for high-dimensional longi-".into(), String::new()];
    }
    let text = if n == 26 { text.split_once("longi").unwrap().1.to_string() } else { text };
    for w in text.split(' ') {
        if rows.last().unwrap().chars().count() > 50 {
            rows.push(String::new());
        }
        let r = rows.last_mut().unwrap();
        if !r.is_empty() {
            r.push(' ');
        }
        *r += w;
    }
    let last = rows.len() - 1;
    for (k, r) in rows.iter().enumerate() {
        let mut l = if k == 0 && n < 10 { line(&format!("{n} {r}"), page, x0, *y, 7.0) } else { line(r, page, x0 + 14.0, *y, 7.0) };
        l.bbox.x1 = if k < last { x0 + 210.0 } else { l.bbox.x1.min(x0 + 200.0) };
        if n == 25 && k == 0 {
            // the title in italics
            let (title, rest) = r.split_once(';').unwrap();
            l.spans = vec![Span { text: title.into(), italic: true, ..Default::default() }, Span { text: format!(";{rest}"), ..Default::default() }];
        }
        if k == 0 && n >= 10 {
            lines.push(line(&n.to_string(), page, x0, *y, 7.0));
        }
        lines.push(l);
        *y += 9.0;
    }
}

/// Body on pages 1–2, "References" and entries 1–10 in the second column of page 2, a page of
/// figures, then 11–23 and 24–37 in the two columns of page 4.
fn pages() -> Vec<Page> {
    let mut p1 = vec![
        bold(line("Brain and Spinal Cord Lesions in a Test Paper", 0, 100.0, 60.0, 16.0)),
        line("Ada Lovelace and Alan Turing", 0, 200.0, 90.0, 10.0),
        bold(line("Introduction", 0, 40.0, 120.0, 10.0)),
    ];
    p1.extend(body(0, 40.0, 135.0, 55));
    p1.extend(body(0, 266.0, 120.0, 56));
    let mut p2 = body(1, 40.0, 60.0, 56);
    p2.extend(body(1, 266.0, 60.0, 20));
    p2.push(bold(line("References", 1, 266.0, 290.0, 7.0)));
    let mut y = 302.0;
    for n in 1..=10 {
        push_entry(&mut p2, n, 1, 266.0, &mut y);
    }
    let p3 = vec![line("Fig. 3: Lesions in the brain and the spinal cord of each donor.", 2, 40.0, 600.0, 8.0)];
    let mut g3 = PageGraphics::default();
    g3.drawings.push(R::new(40.0, 60.0, 560.0, 590.0));
    let mut p4 = Vec::new();
    let mut y = 60.0;
    for n in 11..=23 {
        push_entry(&mut p4, n, 3, 40.0, &mut y);
    }
    let mut y = 60.0;
    for n in 24..=37 {
        push_entry(&mut p4, n, 3, 266.0, &mut y);
    }
    p4.push(line("10", 3, 300.0, 760.0, 8.0)); // page number
    vec![
        Page { width: 612.0, height: 792.0, lines: p1, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p2, graphics: PageGraphics::default() },
        Page { width: 612.0, height: 792.0, lines: p3, graphics: g3 },
        Page { width: 612.0, height: 792.0, lines: p4, graphics: PageGraphics::default() },
    ]
}

fn list_items(html: &str) -> Vec<String> {
    let Some(ol) = html.split("<ol class=\"refs\"").nth(1) else { return vec![] };
    let ol = ol.split("</ol>").next().unwrap();
    ol.split("<li>").skip(1).map(|li| li.split("</li>").next().unwrap().to_string()).collect()
}

#[test]
fn labels_before_lower_case_names_and_titles() {
    assert_eq!(label("14 de Boer A, van den Bosch AMR, Mekkes NJ, et al."), Some(14));
    assert_eq!(label("29 van der Vliet D, Di X, Shamorkina TM"), Some(29));
    assert_eq!(label("12 d'Amico E, Patti F."), Some(12));
    assert_eq!(label("25 R: A Language and Environment for Statistical Computing; 2023."), Some(25));
    assert_eq!(label("[36] de Boer A, Smith B."), Some(36));
    assert_eq!(label("36. van den Bosch A, Fransen N."), Some(36));
    assert_eq!(label("36 Kindred JH, Koo PJ."), Some(36));
    // the text of an entry, not its number
    assert_eq!(label("12 de novo mutations in the cohort"), None);
    assert_eq!(label("2021;30:166–184."), None);
    assert_eq!(label("15 patients were included"), None);
}

#[test]
fn a_number_on_a_line_of_its_own_goes_back_in_front_of_its_entry() {
    let mut ls = vec![line("10", 0, 345.7, 723.8, 7.0), line("Mina Y, Azodi S, Dubuche T, et al. Cervical and thoracic cord", 0, 359.7, 723.8, 7.0)];
    ls.push(line("atrophy in multiple sclerosis phenotypes.", 0, 359.7, 731.8, 7.0));
    join_labels(&mut ls);
    assert_eq!(ls.len(), 2);
    assert_eq!(ls[0].text, "10 Mina Y, Azodi S, Dubuche T, et al. Cervical and thoracic cord");
    assert_eq!(ls[0].spans[0].text, "10 ");
    assert!((ls[0].bbox.x0 - 345.7).abs() < 0.01);
    // a preprint's line numbers stay apart (and are dropped as noise later)
    let mut ls: Vec<PLine> = (0..4)
        .flat_map(|k| {
            let y = 100.0 + 12.0 * k as f64;
            [line(&(k + 1).to_string(), 0, 50.0, y, 10.0), line("the quick brown fox jumps over the lazy dog", 0, 62.0, y, 10.0)]
        })
        .collect();
    join_labels(&mut ls);
    assert_eq!(ls.len(), 8);
    // a number far from the text beside it is not its label
    let mut ls = vec![line("12", 0, 40.0, 100.0, 9.0), line("Table of values", 0, 120.0, 100.0, 9.0)];
    join_labels(&mut ls);
    assert_eq!(ls.len(), 2);
}

#[test]
fn a_number_a_tab_away_with_the_entry_under_it_goes_in_front_of_its_entry() {
    // bioRxiv 10.64898/2026.09.06.749692 (Word): "1.<tab>Valletta M, …", the entry's other lines
    // at the margin under the number; each entry ended with the next one's number
    let mut ls = Vec::new();
    for (k, y) in [(1, 94.7), (2, 134.9)] {
        ls.push(line(&format!("{k}."), 0, 70.8, y, 11.0));
        ls.push(line("Valletta M, Briel N, Yuksekel I, et al. Fluid biomarkers for", 0, 136.0, y, 11.0));
        ls.push(line("diseases: a comprehensive update. Alzheimers Res Ther. 2025;18(1):12.", 0, 70.8, y + 13.4, 11.0));
        ls.push(line("doi:10.1186/s13195-025-01919-z", 0, 70.8, y + 26.8, 11.0));
    }
    join_labels(&mut ls);
    assert_eq!(ls.len(), 6);
    assert!(ls[0].text.starts_with("1. Valletta M,"));
    assert!(ls[3].text.starts_with("2. Valletta M,"));
    // not without the entry's next line under the number, nor beside text that isn't an entry
    let mut ls = vec![line("1.", 0, 70.8, 94.7, 11.0), line("Valletta M, Briel N, Yuksekel I, et al.", 0, 136.0, 94.7, 11.0)];
    join_labels(&mut ls);
    assert_eq!(ls.len(), 2);
    let mut ls = vec![
        line("3.", 0, 70.8, 94.7, 11.0),
        line("Table of values for the cohort", 0, 136.0, 94.7, 11.0),
        line("the quick brown fox jumps over the lazy dog", 0, 70.8, 108.1, 11.0),
    ];
    join_labels(&mut ls);
    assert_eq!(ls.len(), 3);
}

#[test]
fn a_numbered_list_across_columns_pages_and_figures_keeps_every_number() {
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(pages(), &mut r, &log);
    let paras = an.analyze();
    let opts = Options { offline: true, ..Default::default() };
    let book = assemble(paras, PaperMeta::default(), &PaperMeta::default(), an.body_size, &opts).unwrap();
    let html: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    let items = list_items(&html);
    let numbers: Vec<String> = items.iter().map(|li| li.split(' ').next().unwrap_or("").to_string()).collect();
    let want: Vec<String> = (1..=37).map(|n| n.to_string()).collect();
    assert_eq!(numbers, want, "{items:#?}");
    assert!(items[13].starts_with("14 de Boer A,"), "{}", items[13]);
    assert!(items[24].starts_with("25 <em>R: A Language"), "{}", items[24]);
    assert!(items[25].contains("high-dimensional longitudinal data."), "{}", items[25]);
    assert!(items[28].starts_with("29 van der Vliet D,"), "{}", items[28]);
    assert!(items[35].starts_with("36 Kindred JH,") && items[35].ends_with("2014;52:S11–S13."), "{}", items[35]);
    // nothing of the next entry in any
    for (k, li) in items.iter().enumerate().take(36) {
        let next = format!("{} {}", k + 2, entry(k + 2).split(',').next().unwrap());
        assert!(!li.contains(&next) && !li[1..].contains(&entry(k + 2)[..20]), "{li}");
    }
}
