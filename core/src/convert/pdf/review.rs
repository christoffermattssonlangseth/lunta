//! A journal's review build: the PDF an editorial system (Editorial Manager) makes of a submission
//! for its reviewers (Swift's `PDFReview.swift`). A form with the submission's details may come
//! first ("Manuscript Number:", "Full Title:", "Article Type:", "Order of Authors:"), then each file
//! of the submission, the first page of each under a banner that names it: the file's item type at
//! the top left ("Manuscript", "Figure", "Table S1", "Supplemental figure"), and at the right "Click
//! here to view linked References" or "Click here to access/download;Figure;Figures.pdf". The
//! manuscript has its figure legends in the text ("Figure 1. …" under "Figure legends"); the figures
//! follow one to a page without them, perhaps with "Figure 3" in a corner; declarations, a cover
//! letter or the response to the reviewers may be files too.
//!
//! [`prepare`] leaves out the form and the files that are not the paper, takes the banners away, and
//! makes each page of a figure file without a legend of its own one figure: the whole page but the
//! banner, numbered by the label on the page, the file's name or the figures' order. The assembly
//! ([`place_figures`]) puts each where its legend is in the text, with the legend as its caption.

use super::layout::{count, is_prose, re, trim, Kind, PLine, Page, Para, R};
use std::collections::{HashMap, HashSet};

/// What [`prepare`] found in a review build.
#[derive(Debug, Default, Clone)]
pub struct Review {
    /// The pages kept, by their index in the PDF (all of them when none was left out).
    pub kept: Vec<usize>,
    /// The pages that are one figure each (by their index among the pages kept): the figure's label
    /// ("Figure 3", "Figure S2") and the part of the page it fills.
    pub figures: HashMap<usize, (String, R)>,
}

/// The banner at the top of a file's first page.
struct Banner {
    /// the file's item type, as the submission named it: "Figure", "Table S1", "Cover Letter"
    item: String,
    /// the file's name, when the banner gives it ("Figure1.tif")
    file: String,
    /// its lines (to leave out)
    lines: Vec<usize>,
    bottom: f64,
}

/// The banner on a page: lines in the top 4% of the page in small type with "Click here to
/// access/download" or "Click here to view linked References"; in a review build (`review`) the item
/// type alone at the top left corner too.
fn banner(p: &Page, review: bool) -> Option<Banner> {
    let mut top: Vec<usize> =
        (0..p.lines.len()).filter(|&i| p.lines[i].bbox.y1 <= 0.04 * p.height && p.lines[i].size <= 12.0).collect();
    if top.is_empty() {
        return None;
    }
    top.sort_by(|&a, &b| (p.lines[a].bbox.y0, p.lines[a].bbox.x0).partial_cmp(&(p.lines[b].bbox.y0, p.lines[b].bbox.x0)).unwrap());
    let all = top.iter().map(|&i| trim(&p.lines[i].text)).collect::<Vec<_>>().join(" ");
    let click = re!(r"(?i)\bclick here to (?:access/)?(?:download|view)\b").is_match(&all);
    let left = top
        .iter()
        .copied()
        .filter(|&i| p.lines[i].bbox.x0 < 0.1 * p.width && p.lines[i].bbox.y0 < 0.025 * p.height && count(&p.lines[i].text) <= 80)
        .min_by(|&a, &b| p.lines[a].bbox.x0.total_cmp(&p.lines[b].bbox.x0));
    if !click && !(review && left.is_some()) {
        return None;
    }
    let item = left
        .map(|i| {
            let t = &p.lines[i].text;
            let t = re!(r"(?i)\s*\bclick here\b.*$").replace(t, "");
            trim(&t).to_string()
        })
        .unwrap_or_default();
    let file = re!(r"(?i)access/download\s*;[^;]*;\s*(.+)$").captures(&all).map(|c| trim(&c[1]).to_string()).unwrap_or_default();
    let bottom = top.iter().map(|&i| p.lines[i].bbox.y1).fold(0.0, f64::max);
    Some(Banner { item, file, lines: top, bottom })
}

/// The editorial system's form with the submission's details: three of its fields or more.
pub fn form_page(lines: &[PLine]) -> bool {
    let field = re!(concat!(
        r"(?i)(?:^|[\s-])(Manuscript Number|Full Title|Article Type|Section/Category|Corresponding Author|Order of Authors|",
        r"First Author|Manuscript Region of Origin|Suggested Reviewers|Opposed Reviewers|Funding Information|",
        r"Additional Information|Manuscript Classifications)\s*:"
    ));
    let mut seen = HashSet::new();
    for l in lines {
        for c in field.captures_iter(&l.text) {
            seen.insert(c[1].to_lowercase());
        }
    }
    seen.len() >= 3
}

/// A file of the submission that is not the paper: a cover letter, the response to the reviewers,
/// a declaration or form.
fn not_the_paper(item: &str) -> bool {
    re!(concat!(
        r"(?i)cover\s*letter|response\s+to\s+(?:the\s+)?(?:reviewers?|referees?|editors?|comments)|rebuttal|",
        r"repl(?:y|ies)\s+to\s+(?:the\s+)?(?:reviewers?|referees?)|reviewers?'?\s+comments|declaration|",
        r"competing\s+interests?|conflicts?\s+of\s+interests?|interests?\s+form|checklist|reporting\s+summary|",
        r"author\s+agreement|copyright|licen[cs]e\s+(?:form|agreement)|permissions?\b"
    ))
    .is_match(item)
}

/// A file of figures: the paper's ("Figure", "Figures", "Figure 3") or supplementary ones.
fn figure_item(item: &str) -> Option<bool> {
    if re!(r"(?i)^(?:main\s+|revised\s+)?fig(?:ure)?s?\.?(?:\s*\d+[a-z]?)?$").is_match(item) {
        return Some(false);
    }
    if re!(r"(?i)^(?:supplementa(?:l|ry)|supporting|extended\s+data)\s+(?:fig(?:ure)?s?|information|materials?)\b").is_match(item) {
        return Some(true);
    }
    None
}

/// "Figure 3" (or "Fig. S2") on a line of its own: a figure page's label.
fn page_label(t: &str) -> Option<String> {
    re!(r"(?i)^(?:supplementa(?:l|ry)\s+)?(?:figure|fig\.?)\s*(S?\d+[A-Za-z]?)\.?$")
        .captures(trim(t))
        .map(|c| format!("Figure {}", c[1].to_uppercase()))
}

/// A legend on the page itself ("Figure S1. Experimental design…"): the page is not a figure alone.
fn own_legend(t: &str) -> bool {
    re!(r"(?i)^(?:supplementa(?:l|ry)\s+|extended\s+data\s+)?(?:figure|fig\.?)\s*S?\d+[A-Za-z]?\s*(?:[.:|—–-]\s*\S|\s+\(?[A-Z])")
        .is_match(trim(t))
}

/// Finds a review build's banners, form and files and makes its figure pages figures (see the
/// module's comment). Returns the pages to analyse (renumbered when some are left out) and what
/// was found; `None` for any other PDF, whose pages come back as they were.
pub fn prepare(mut pages: Vec<Page>) -> (Vec<Page>, Option<Review>) {
    let banners: Vec<bool> = pages.iter().map(|p| banner(p, false).is_some()).collect();
    let review = banners.iter().any(|&b| b);
    let form0 = pages.first().is_some_and(|p| form_page(&p.lines));
    if !review && !form0 {
        return (pages, None);
    }
    let n = pages.len();
    let mut drop = vec![false; n];
    let mut figures: HashMap<usize, (String, R)> = HashMap::new();
    // (the form and its continuation, up to the first banner)
    if form0 {
        let first = banners.iter().position(|&b| b).unwrap_or(1);
        for d in drop.iter_mut().take(first.max(1)) {
            *d = true;
        }
    }
    let mut item: Option<(String, String)> = None;
    let mut first_of_item = false;
    let (mut main_no, mut supp_no) = (0u32, 0u32);
    for pno in 0..n {
        if drop[pno] {
            continue;
        }
        let mut banner_bottom = 0.0;
        if review {
            if let Some(b) = banner(&pages[pno], true) {
                banner_bottom = b.bottom;
                let lines = std::mem::take(&mut pages[pno].lines);
                pages[pno].lines = lines.into_iter().enumerate().filter(|(i, _)| !b.lines.contains(i)).map(|x| x.1).collect();
                item = Some((b.item, b.file));
                first_of_item = true;
            } else {
                first_of_item = false;
            }
        }
        let Some((label, file)) = item.clone() else { continue };
        if not_the_paper(&label) {
            drop[pno] = true;
            continue;
        }
        let Some(supp) = figure_item(&label) else { continue };
        if let Some((fig, crop)) = figure_page(&pages[pno], banner_bottom, supp) {
            // its number: on the page, in the item's name or the file's, or the next one
            let named = || {
                first_of_item
                    .then(|| {
                        re!(r"(?i)fig(?:ure)?s?\.?[\s_\-]*(S?\d+)\b")
                            .captures(&label)
                            .or_else(|| re!(r"(?i)fig(?:ure)?[\s_\-]*(S?\d+)").captures(&file))
                            .map(|c| format!("Figure {}", c[1].to_uppercase()))
                    })
                    .flatten()
            };
            let label = fig.or_else(named).unwrap_or_else(|| {
                if supp {
                    format!("Figure S{}", supp_no + 1)
                } else {
                    format!("Figure {}", main_no + 1)
                }
            });
            if let Some(k) = re!(r"^Figure (S?)(\d+)").captures(&label) {
                let k_no: u32 = k[2].parse().unwrap_or(0);
                if k[1].is_empty() {
                    main_no = k_no;
                } else {
                    supp_no = k_no;
                }
            }
            pages[pno].lines.clear();
            figures.insert(pno, (label, crop));
        }
    }
    // (never all of it)
    if drop.iter().all(|&d| d) {
        drop.iter_mut().for_each(|d| *d = false);
    }
    let kept: Vec<usize> = (0..n).filter(|&i| !drop[i]).collect();
    let mut out = Vec::with_capacity(kept.len());
    let mut figs = HashMap::new();
    for (k, page) in pages.into_iter().enumerate() {
        if drop[k] {
            continue;
        }
        let at = out.len();
        let mut page = page;
        for l in page.lines.iter_mut() {
            l.page = at;
        }
        if let Some(f) = figures.remove(&k) {
            figs.insert(at, f);
        }
        out.push(page);
    }
    (out, Some(Review { kept, figures: figs }))
}

/// A page of a figure file that is one figure: pictures or drawings over much of it, no legend of
/// its own and (in a supplementary file) no running text. Its label if the page gives one, and the
/// part of the page it is in: all of the page but the banner and the label (what is drawn there may
/// not all be found, so the picture is cut to its ink when it is rendered).
fn figure_page(p: &Page, banner_bottom: f64, supp: bool) -> Option<(Option<String>, R)> {
    // (clear of the 4 pt the crop is rendered with around it)
    let mut page = R::new(0.0, banner_bottom + 6.0, p.width, p.height);
    let parea = p.width * p.height;
    let marks: Vec<R> = p
        .graphics
        .images
        .iter()
        .chain(&p.graphics.drawings)
        .filter(|r| r.area() < 0.9 * parea)
        .map(|r| r.intersection(&page))
        .filter(|r| r.w() > 0.0 && r.h() > 0.0)
        .collect();
    if marks.is_empty() || p.lines.iter().any(|l| own_legend(&l.text)) {
        return None;
    }
    if supp && p.lines.iter().filter(|l| count(&l.text) > 60 && is_prose(&l.text)).count() >= 4 {
        return None;
    }
    let drawn = R::union_all(&marks);
    // (over much of the page, and pictures, several shapes or a few large ones: not a couple of rules)
    let solid = marks.iter().map(|r| r.area()).sum::<f64>() >= 0.05 * parea;
    if drawn.area() < 0.15 * parea || (p.graphics.images.is_empty() && marks.len() < 3 && !solid) {
        return None;
    }
    // (the label in the top or bottom margin, left out when nothing else is beyond it)
    let label = p.lines.iter().find_map(|l| {
        let margin = l.bbox.y0 < 0.12 * p.height || l.bbox.y1 > 0.88 * p.height;
        page_label(&l.text).filter(|_| margin).map(|t| (t, l.bbox))
    });
    if let Some((_, b)) = &label {
        let rest = || marks.iter().chain(p.lines.iter().map(|l| &l.bbox).filter(|r| *r != b));
        if b.y0 > 0.5 * p.height && !rest().any(|r| r.y1 > b.y0) {
            page.y1 = b.y0 - 6.0;
        } else if b.y1 < 0.5 * p.height && !rest().any(|r| r.y0 < b.y1) {
            page.y0 = page.y0.max(b.y1 + 6.0);
        }
    }
    Some((label.map(|l| l.0), page))
}

/// The figure pages of a review build ([`Para::figure_label`]), each put where its legend is in the
/// text, with the legend as its caption: the paragraph that starts it ("Figure 3. …") and those that
/// go on with it (text, or a line that only looks like a caption, "Table 2. …", after a
/// paragraph that stops mid-sentence), up to a heading or the next legend. Returns the paragraphs
/// and the (figure, caption) pairs; a figure without a legend in the text stays where it is.
pub fn place_figures(paras: Vec<Para>) -> (Vec<Para>, Vec<(usize, usize)>) {
    let figs: Vec<usize> = (0..paras.len()).filter(|&i| paras[i].figure_label.is_some()).collect();
    if figs.is_empty() {
        return (paras, Vec::new());
    }
    let first_fig_page = figs.iter().map(|&i| paras[i].page).min().unwrap_or(0);
    let ends_sentence = |t: &str| {
        let t = t.trim_end();
        t.ends_with('.') || t.ends_with('?') || t.ends_with('!') || t.ends_with(':')
    };
    // legend start → (figure, the legend's paragraphs)
    let mut legend: HashMap<usize, (usize, Vec<usize>)> = HashMap::new();
    let mut taken: HashSet<usize> = HashSet::new();
    for &f in &figs {
        let Some(key) = paras[f].figure_label.as_deref().and_then(super::super::jats::figure_key) else { continue };
        let start = (0..paras.len()).find(|&j| {
            !taken.contains(&j)
                && paras[j].page < first_fig_page
                && matches!(paras[j].kind, Kind::Caption | Kind::Text)
                && super::super::jats::figure_key(&paras[j].text()).as_deref() == Some(key.as_str())
                && own_legend(&paras[j].lines[0].text)
        });
        let Some(start) = start else { continue };
        let mut parts = vec![start];
        let mut k = start + 1;
        while k < paras.len() && k < start + 60 {
            let q = &paras[k];
            let prev = &paras[*parts.last().unwrap()];
            if q.page > prev.page + 1 || q.page >= first_fig_page {
                break;
            }
            let goes_on = match q.kind {
                Kind::Text => super::super::jats::figure_key(&q.text()).is_none() || !own_legend(&q.lines[0].text),
                Kind::Caption => super::super::jats::figure_key(&q.text()).is_none() && !ends_sentence(&prev.text()),
                // (a running head or page number between: past it)
                Kind::Front | Kind::Footnote => {
                    k += 1;
                    continue;
                }
                _ => false,
            };
            if !goes_on {
                break;
            }
            parts.push(k);
            k += 1;
        }
        taken.extend(parts.iter().copied());
        legend.insert(start, (f, parts));
    }
    if legend.is_empty() {
        return (paras, Vec::new());
    }
    let moved: HashSet<usize> = legend.values().map(|v| v.0).collect();
    let mut slots: Vec<Option<Para>> = paras.into_iter().map(Some).collect();
    let mut out: Vec<Para> = Vec::new();
    let mut pairs = Vec::new();
    for i in 0..slots.len() {
        if let Some((f, parts)) = legend.get(&i) {
            let fig = slots[*f].take().unwrap();
            let lines: Vec<PLine> = parts.iter().flat_map(|&k| slots[k].take().map(|p| p.lines).unwrap_or_default()).collect();
            let page = lines.first().map(|l| l.page).unwrap_or(fig.page);
            out.push(fig);
            out.push(Para::new(lines, page, Kind::Caption));
            pairs.push((out.len() - 2, out.len() - 1));
            continue;
        }
        if moved.contains(&i) {
            continue;
        }
        if let Some(p) = slots[i].take() {
            out.push(p);
        }
    }
    (out, pairs)
}
