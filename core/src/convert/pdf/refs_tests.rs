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

/// An author–year list as Word sets it in a bioRxiv preprint ("Spatial cell type mapping of the
/// oligodendrocyte lineage…", 10.1101/2021.06.04.447052): every line at the margin, no gap between
/// entries, an entry's authors running over lines ending with "," or "&", and entries broken across
/// pages in their authors ("… Bleckert AA," / "Bodor AL, …"), before their year ("… Fancy SPJ" /
/// "(2019) Aberrant …") and in their title ("… Oligodendrocyte Precursor" / "Cells Sculpt …"). Its
/// 42 references were read as 5 entries.
fn author_year_entries() -> Vec<Vec<&'static str>> {
    vec![
        vec!["Asp M, Bergenstråhle J & Lundeberg J (2020) Spatially Resolved Transcriptomes-Next", "Generation Tools for Tissue Exploration. Bioessays News Rev Mol Cell Dev Biology: e1900221"],
        vec!["Barres BA, Hart IK, Coles HSR, Burne JF, Voyvodic JT, Richardson WD & Raff MC (1992) Cell", "death and control of cell survival in the oligodendrocyte lineage. Cell 70: 31–46"],
        vec!["Brink SC van den, Sage F, Vértesy Á, Spanjaard B, Peterson-Maduro J, Baron CS, Robin C &", "Oudenaarden A van (2017) Single-cell sequencing reveals dissociation-induced gene", "expression in tissue subpopulations. Nat Methods 14: 935–936"],
        vec!["Buchanan J, Elabaddy L, Collman F, Jorstad NL, Bakken TE, Ott C, Glatzer J, Bleckert AA,", "|", "Bodor AL, Brittan D, et al (2021) Oligodendrocyte precursor cells prune axons in the mouse", "neocortex."],
        vec!["Coffey JC & Mcdermott KW (1997) The regional distribution of myelin oligodendrocyte", "glycoprotein (MOG) in the developing rat CNS: an in vivo immunohistochemical study. J", "Neurocytol 26: 149–161"],
        vec!["Kinney HC, Brody BA, Kloman AS & Gilles FH (1988) Sequence of Central Nervous System", "Myelination in Human Infancy. II. Patterns of Myelination in Autopsied Infants.", "Plant J. 47: 217–234"],
        vec!["Niu J, Tsai H-H, Hoi KK, Huang N, Yu G, Kim K, Baranzini SE, Xiao L, Chan JR & Fancy SPJ", "|", "(2019) Aberrant oligodendroglial–vascular interactions disrupt the blood–brain barrier, triggering", "CNS inflammation. Nat Neurosci 22: 709–718"],
        vec!["Sturrock RR (1980) MYELINATION OF THE MOUSE CORPUS CALLOSUM. Neuropath Appl", "Neuro 6: 415–420"],
        vec!["Tsai H-H, Niu J, Munji R, Davalos D, Chang J, Zhang H, Tien A-C, Kuo CJ, Chan JR, Daneman", "R, et al (2016) Oligodendrocyte precursors migrate along vasculature in the developing nervous", "system. Science 351: 379–384"],
        vec!["Xiao Y, Hoodless LJ, Petrucco L, Portugues R & Czopka T (2021) Oligodendrocyte Precursor", "|", "Cells Sculpt the Visual System by Regulating Axonal Remodeling. Biorxiv: 2021.03.11.434829"],
        vec!["Yuste R, Hawrylycz M, Aalling N, Aguilar-Valles A, Arendt D, Arnedillo RA, Ascoli GA, Bielza C,", "Bokharaie V, Bergmann TB, et al (2020) A community-based transcriptomics classification and", "nomenclature of neocortical cell types. Nat Neurosci: 1–13"],
    ]
}

fn author_year_pages() -> Vec<Page> {
    let wide = |mut l: PLine| {
        l.bbox.x1 = l.bbox.x0 + 468.0;
        l
    };
    let body_lines = |page: usize, y: f64, n: usize| {
        let mut ls = body(page, 72.0, y, n);
        let last = ls.len() - 1;
        for (k, l) in ls.iter_mut().enumerate() {
            l.size = 11.0;
            l.bbox.y1 = l.bbox.y0 + 13.2;
            if k < last {
                l.bbox.x1 = l.bbox.x0 + 468.0;
            }
        }
        ls
    };
    let mut pages: Vec<Vec<PLine>> = vec![vec![bold(line("Spatial Mapping of Cells in a Test Paper", 0, 100.0, 60.0, 16.0))], vec![]];
    pages[0].extend(body_lines(0, 100.0, 40));
    pages[1].extend(body_lines(1, 72.0, 30));
    pages[1].push(bold(line("REFERENCES", 1, 72.0, 480.0, 11.0)));
    let (mut page, mut y) = (1, 505.0);
    for e in author_year_entries() {
        let last = e.len() - 1;
        for (k, t) in e.into_iter().enumerate() {
            if t == "|" || y > 700.0 {
                page += 1;
                y = 72.0;
                pages.push(vec![]);
                if t == "|" {
                    continue;
                }
            }
            let l = line(t, page, 72.0, y, 11.0);
            let l = if k < last { wide(l) } else { l };
            pages[page].push(l);
            y += 14.5;
        }
    }
    pages.into_iter().map(|lines| Page { width: 612.0, height: 792.0, lines, graphics: PageGraphics::default() }).collect()
}

#[test]
fn an_author_year_list_without_indents_or_gaps_is_one_entry_per_reference() {
    let mut r = White;
    let log = |_: &str| {};
    let mut an = Analyzer::new(author_year_pages(), &mut r, &log);
    let paras = an.analyze();
    let opts = Options { offline: true, ..Default::default() };
    let book = assemble(paras, PaperMeta::default(), &PaperMeta::default(), an.body_size, &opts).unwrap();
    let html: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    let items: Vec<String> = list_items(&html).iter().map(|li| re!(r"<[^>]+>").replace_all(li, "").replace("&amp;", "&")).collect();
    let want = ["Asp M,", "Barres BA,", "Brink SC van den,", "Buchanan J,", "Coffey JC", "Kinney HC,", "Niu J,", "Sturrock RR", "Tsai H-H,", "Xiao Y,", "Yuste R,"];
    assert_eq!(items.len(), want.len(), "{items:#?}");
    for (li, w) in items.iter().zip(want) {
        assert!(li.starts_with(w), "{li}");
    }
    assert!(items[3].contains("Bleckert AA, Bodor AL, Brittan D, et al (2021)"), "{}", items[3]);
    assert!(items[5].ends_with("Plant J. 47: 217–234"), "{}", items[5]);
    assert!(items[6].contains("Fancy SPJ (2019) Aberrant"), "{}", items[6]);
    assert!(items[9].ends_with("Precursor Cells Sculpt the Visual System by Regulating Axonal Remodeling. Biorxiv: 2021.03.11.434829"), "{}", items[9]);
}

fn para(lines: Vec<PLine>, kind: Kind) -> Para {
    let page = lines[0].page;
    let mut p = Para::new(lines, page, kind);
    if kind == Kind::Heading {
        p.level = 1;
    }
    p
}

/// Frontiers' author–year list: each entry's first line indented, its other lines at the column's
/// edge, and the list's next column read after "Data availability statement" and "Author
/// contributions" (PMC10999593: 93 references in one entry; PMC8789677: the list ended after 7,
/// the other 101 loose paragraphs of later sections).
#[test]
fn an_author_year_list_with_indented_first_lines_and_its_column_read_late() {
    let l = |t: &str, x: f64, y: f64| line(t, 13, x, y, 8.0);
    let entries = para(
        vec![
            l("Abdulkader, R. C. R. M., Ho, Y. L., Santos, S., de, S., Caires, R., et al.", 56.1, 381.0),
            l("(2010). Characteristics of acute kidney injury in patients infected with the 2009", 49.6, 389.0),
            l("influenza A (H1N1) virus. CJASN 5, 1916–1921. doi: 10.2215/CJN.00840110", 49.6, 397.0),
            l("Baer, P. C., Nockher, W. A., Haase, W., and Scherberich, J. E. (1997). Isolation of", 56.1, 408.0),
            l("proximal and distal tubule cells from human kidney by immunomagnetic separation:", 49.6, 416.0),
            l("Technical Note. Kidney Int. 52, 1321–1331. doi: 10.1038/ki.1997.457", 49.6, 424.0),
            l("Chen, Q., Shi, P., Wang, Y., Zou, D., Wu, X., Wang, D., et al. (2018). GSDMB", 56.1, 435.0),
            l("promotes non-canonical pyroptosis by enhancing caspase-4 activity. J. Mol. Cell Biol.", 49.6, 443.0),
            l("11, 496–508. doi: 10.1093/jmcb/mjy056", 49.6, 451.0),
            l("Faust, H., and Mangalmurti, N. S. (2020). Collateral damage: necroptosis in the", 56.1, 462.0),
            l("development of lung injury. Am. J. Physiol. 318, L215–L225. doi: 10.1152/ajplung.00065.2019", 49.6, 470.0),
        ],
        Kind::Text,
    );
    let prose = |t: &str, y: f64| para(vec![l(t, 304.9, y)], Kind::Text);
    let stray = |a: &str, b: &str, y: f64| para(vec![l(a, 311.4, y), l(b, 304.9, y + 8.0)], Kind::Text);
    let paras = vec![
        para(vec![l("References", 49.6, 351.0)], Kind::Heading),
        entries,
        para(vec![l("Data availability statement", 304.9, 100.0)], Kind::Heading),
        prose("The data that support the findings of this study are available from the corresponding author on request, and we have shared them.", 110.0),
        para(vec![l("Author contributions", 304.9, 150.0)], Kind::Heading),
        prose("JS wrote the manuscript and was responsible for the analysis that we described; all authors have read it.", 160.0),
        stray("Feng, Y., Li, M., Yangzhong, X., Zhang, X., Zu, A., Hou, Y., et al. (2022). Pyroptosis in", "inflammation-related respiratory disease. J. Physiol. Biochem. 78, 721–737. doi: 10.1007/s13105-022-00909-1", 381.0),
        stray("Gamboa, E. T., Eastwood, A. B., Hays, A. P., Maxwell, J., and Penn, A. S. (1979).", "Isolation of influenza virus from muscle in myoglobinuric polymyositis. Neurology 29, 1323–1335.", 400.0),
        stray("Ge, S. X., Jung, D., and Yao, R. (2019). ShinyGO: a graphical gene-set enrichment", "tool for animals and plants. Bioinformatics 36, 2628–2629. doi: 10.1093/bioinformatics/btz931", 420.0),
    ];
    let (out, flags) = mark(paras, 10.0);
    let items: Vec<String> = out.iter().zip(&flags).filter(|x| *x.1).map(|x| x.0.text()).collect();
    let firsts: Vec<&str> = items.iter().map(|t| t.split(',').next().unwrap()).collect();
    assert_eq!(firsts, ["Abdulkader", "Baer", "Chen", "Faust", "Feng", "Gamboa", "Ge"], "{items:#?}");
    assert!(items[0].ends_with("doi: 10.2215/CJN.00840110"), "{}", items[0]);
    // the sections after the list keep their own paragraphs
    let after: Vec<String> = out.iter().zip(&flags).skip_while(|x| !*x.1).filter(|x| !*x.1).map(|x| x.0.text()).collect();
    assert_eq!(after.len(), 4, "{after:#?}");
    assert!(after[0].starts_with("Data availability") && after[3].starts_with("JS wrote"), "{after:#?}");
}

#[test]
fn authors_and_entry_ends() {
    assert!(author_start("Brink SC van den, Sage F, Vértesy Á"));
    assert!(author_start("Tsai H-H, Niu J, Munji R"));
    assert!(author_start("Sturrock RR (1980) MYELINATION OF THE MOUSE"));
    assert!(!author_start("Cells Sculpt the Visual System"));
    assert!(!authors_line("Plant J. 50, 649–659."));
    assert!(authors_line("Barres BA, Hart IK, Coles HSR, Burne JF"));
    assert!(line_ends_entry("Cell 70: 31–46") && line_ends_entry("doi: 10.1093/bioinformatics/") && line_ends_entry("Neuron 77: 873–885."));
    assert!(!line_ends_entry("Glatzer J, Bleckert AA,") && !line_ends_entry("Robin C &") && !line_ends_entry("Oligodendrocyte Precursor"));
    assert!(authors_go_on("Buchanan J, Elabaddy L, Bleckert AA,") && !authors_go_on("Smith J (2020) Title,"));
    assert!(continues("(2019) Aberrant oligodendroglial–vascular interactions"));
}
