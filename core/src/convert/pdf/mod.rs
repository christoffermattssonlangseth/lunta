//! PDF → book without AI: a port of `PDFAnalyzer.swift` / `PDFContent.swift` and the PDF parts
//! of `Converter.swift` (feature "pdf").
//!
//! PDFium (via `pdfium-render`) stands in for PDFKit: per-character text, bounds, font names
//! and sizes, image and path objects, document info and page rendering. The library is loaded
//! at run time — see [`pdfium`] for where it is looked for. The layout heuristics live in
//! [`layout`] and do not touch PDFium.

pub mod book;
pub mod code;
pub mod equations;
pub mod extract;
pub mod layout;
pub mod notes;
pub mod recognized;
pub mod refs;
pub mod review;
pub mod symbols;

use super::{esc, fail, net, Book, BookImage, Chapter, ConvertError, Heading, Options, PaperMeta, Result};
use layout::{re, styled, Analyzer, Kind, Para};
use pdfium_render::prelude::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Where PDFium is looked for, in order: `$PDFIUM_PATH` (the library file or its folder), next
/// to the executable (and in `../lib`, `../lib/Lunta`, `../Frameworks`, `../Resources` from it), then the
/// system library search path.
pub fn pdfium() -> Result<&'static Pdfium> {
    static P: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
    P.get_or_init(load_pdfium).as_ref().map_err(|e| ConvertError::Message(e.clone()))
}

fn candidate_paths() -> Vec<PathBuf> {
    let name = Pdfium::pdfium_platform_library_name();
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("PDFIUM_PATH").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        if p.is_dir() {
            out.push(p.join(&name));
            out.push(p.join("lib").join(&name));
        } else {
            out.push(p);
        }
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())) {
        out.push(dir.join(&name));
        // ../lib/Lunta: the Linux app's resources (.deb, AppImage), for lunta-mcp beside it in bin/
        for sub in ["../lib", "../lib/Lunta", "../Frameworks", "../Resources", "lib"] {
            out.push(dir.join(sub).join(&name));
        }
    }
    out
}

fn load_pdfium() -> std::result::Result<Pdfium, String> {
    let mut tried = Vec::new();
    for p in candidate_paths() {
        if !p.exists() {
            continue;
        }
        match Pdfium::bind_to_library(&p) {
            Ok(b) => return Ok(Pdfium::new(b)),
            Err(e) => tried.push(format!("{}: {e:?}", p.display())),
        }
    }
    match Pdfium::bind_to_system_library() {
        Ok(b) => Ok(Pdfium::new(b)),
        Err(_) => {
            tried.push("the system library path".into());
            let name = Pdfium::pdfium_platform_library_name();
            let looked: Vec<String> = candidate_paths().iter().map(|p| p.display().to_string()).collect();
            Err(format!(
                "PDF conversion needs the PDFium library ({}), which was not found. Set PDFIUM_PATH to it (or to \
                 its folder), or put it next to the program; prebuilt libraries: \
                 https://github.com/bblanchon/pdfium-binaries. Looked in: {}; {}",
                name.to_string_lossy(),
                if looked.is_empty() { "-".to_string() } else { looked.join(", ") },
                tried.join("; ")
            ))
        }
    }
}

fn open<'a>(p: &'a Pdfium, data: &'a [u8]) -> Result<PdfDocument<'a>> {
    match p.load_pdf_from_byte_slice(data, None) {
        Ok(d) => Ok(d),
        Err(PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)) => {
            Err(fail("The PDF is password-protected."))
        }
        Err(_) => Err(fail("Could not open the PDF.")),
    }
}

/// Read a DOI from the first pages, last page or document info, then try page one's arXiv ID.
fn quick_doi_doc(doc: &PdfDocument, data: &[u8]) -> Option<String> {
    let n = doc.pages().len() as usize;
    if n == 0 {
        return None;
    }
    let first = extract::page_text(doc, 0);
    let second = if n > 1 { extract::page_text(doc, 1) } else { String::new() };
    quick_doi_text(&first, &second, &extract::doc_info(doc).subject, data, || {
        // the last page's DOI ("Cite this article: …"), not one of a reference list's
        if n > 2 { lone_doi(&extract::page_text(doc, n - 1)) } else { None }
    })
}

fn quick_doi_text(first: &str, second: &str, subject: &str, data: &[u8], last_doi: impl FnOnce() -> Option<String>) -> Option<String> {
    if let Some(d) = super::resolver::doi_in(&format!("{subject} {first} {second}")).or_else(last_doi) {
        return Some(d);
    }
    let id = arxiv_on_first_page(first)?;
    // Keep the converter's XMP / Info DOI fallback ahead of a DOI inferred from a stamp.
    Some(super::resolver::doi_in_pdf_metadata(data).unwrap_or_else(|| format!("10.48550/arXiv.{id}")))
}

/// A rotated stamp may come out last in the text. Without its date, only trust a label
/// at the top of page one, before the abstract, body or references.
fn arxiv_on_first_page(first: &str) -> Option<String> {
    const LABEL: &str = r"arxiv:\s*([0-9]{4}\.[0-9]{4,5}|[a-z]+(?:-[a-z]+)?(?:\.[a-z]{2})?/[0-9]{7})(?:v[0-9]+)?\b";
    const DATE: &str = r"\s*[0-9]{1,2}\s+[a-z]{3}\s+[0-9]{4}\b";
    // Older stamps have no subject in brackets. Require those to start a line.
    let stamp = re!(&format!(r"(?i)\b{LABEL}\s*\[[a-z.-]+\]{DATE}"));
    if let Some(c) = stamp.captures(first) {
        return crate::metadata::arxiv_in(&c[1]);
    }
    if let Some(c) = re!(&format!(r"(?im)^[ \t]*{LABEL}{DATE}")).captures(first) {
        return crate::metadata::arxiv_in(&c[1]);
    }
    let mut remaining = 500usize;
    for line in first.lines().map(str::trim).filter(|s| !s.is_empty()).take(8) {
        if remaining == 0 || re!(r"(?i)^(?:\d+\.?\s+)?(?:abstract|introduction|references|bibliography|works cited)\b").is_match(line) {
            break;
        }
        if let Some(c) = re!(&format!("(?i)^{LABEL}")).captures(line) {
            return crate::metadata::arxiv_in(&c[1]);
        }
        remaining = remaining.saturating_sub(line.chars().count());
    }
    None
}

/// The DOI a text gives when it gives only one (a page of references gives many).
pub fn lone_doi(text: &str) -> Option<String> {
    let mut found: Vec<String> = Vec::new();
    for m in layout::re!(r"(?i)10\.\d{4,9}/\S+").find_iter(text) {
        if let Some(d) = super::resolver::doi_in(m.as_str()) {
            if !found.iter().any(|f| f.eq_ignore_ascii_case(&d)) {
                found.push(d);
            }
        }
    }
    if found.len() == 1 { found.pop() } else { None }
}

/// The PDF's DOI, including one inferred from the first page's arXiv ID.
pub fn doi_in_pdf(data: &[u8]) -> Option<String> {
    let p = pdfium().ok()?;
    let doc = p.load_pdf_from_byte_slice(data, None).ok()?;
    quick_doi_doc(&doc, data)
}

/// Every page's lines with where they are (top-left page coordinates), for finding the reference
/// a citation points to (`refcite`). Each page's media box is in `boxes`: (left, top) in PDF user
/// space, to turn a destination into these coordinates.
pub fn text_lines(data: &[u8]) -> Result<(Vec<crate::refcite::TextLine>, Vec<(f64, f64)>)> {
    let p = pdfium()?;
    let doc = open(p, data)?;
    let mut out = Vec::new();
    let mut boxes = Vec::new();
    for (pno, page) in doc.pages().iter().enumerate() {
        let mb = extract::media_box(&page);
        boxes.push(mb.origin());
        let Ok(text) = page.text() else { continue };
        let (_, hidden) = extract::graphics(&page, &mb);
        for l in extract::extract_lines(&text, &mb, pno, &hidden) {
            out.push(crate::refcite::TextLine {
                page: pno as u32,
                text: l.text,
                left: l.bbox.x0,
                top: l.bbox.y0,
                right: l.bbox.x1,
                bottom: l.bbox.y1,
            });
        }
    }
    Ok((out, boxes))
}

/// Plain text of the first pages of a PDF (for matching a PDF to a known paper by its title).
pub fn first_pages_text(data: &[u8], pages: usize) -> String {
    let Ok(p) = pdfium() else { return String::new() };
    let Ok(doc) = p.load_pdf_from_byte_slice(data, None) else { return String::new() };
    let n = (doc.pages().len() as usize).min(pages);
    (0..n).map(|i| extract::page_text(&doc, i)).collect::<Vec<_>>().join(" ")
}

/// Title, authors, journal and date from Crossref.
pub fn crossref(doi: &str) -> Option<PaperMeta> {
    let j = net::json(&format!("https://api.crossref.org/works/{}", net::encode_path(doi))).ok()?;
    let m = j.get("message")?.as_object()?;
    let strs = |k: &str| -> Vec<String> {
        m.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    let mut meta = PaperMeta { doi: doi.to_string(), ..Default::default() };
    meta.title = re!(r"<[^>]+>").replace_all(strs("title").first().map(|s| s.as_str()).unwrap_or(""), "").into_owned();
    meta.authors = m
        .get("author")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let s = [x.get("given"), x.get("family")]
                        .iter()
                        .filter_map(|v| v.and_then(|v| v.as_str()))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if s.is_empty() {
                        x.get("name").and_then(|v| v.as_str()).map(String::from)
                    } else {
                        Some(s)
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    meta.journal = strs("container-title").into_iter().next().unwrap_or_default();
    if let Some(parts) = m
        .get("issued")
        .and_then(|v| v.get("date-parts"))
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_array())
    {
        let p: Vec<i64> = parts.iter().filter_map(|x| x.as_i64()).collect();
        if let Some(y) = p.first() {
            meta.date = if p.len() >= 3 { format!("{:04}-{:02}-{:02}", y, p[1], p[2]) } else { y.to_string() };
        }
    }
    if let Some(lic) = m.get("license").and_then(|v| v.as_array()).and_then(|a| {
        a.iter().filter_map(|x| x.get("URL").and_then(|u| u.as_str())).find(|u| u.contains("creativecommons"))
    }) {
        meta.license = lic.to_string();
    }
    Some(meta)
}

/// The DOI of a PDF, for the XML-first lookup in `convert::build`.
pub(crate) fn quick_doi(data: &[u8]) -> Result<Option<String>> {
    let p = pdfium()?;
    let doc = open(p, data)?;
    Ok(quick_doi_doc(&doc, data))
}

/// Analyses the PDF and assembles the book (Swift's `PDFBook.build`).
pub fn build(data: &[u8], extra: &PaperMeta, opts: &Options) -> Result<Book> {
    let p = pdfium()?;
    let doc = open(p, data)?;
    let n = doc.pages().len() as usize;
    if n == 0 {
        return Err(fail("The PDF has no pages."));
    }
    opts.log(&format!("Analysing {n} pages"));
    let log = |m: &str| opts.log(m);
    let mut pages = extract::pages(&doc, &log);
    // a scanned PDF: the pages without text read from the text the app recognized in them
    let read = recognized::apply(&mut pages, &opts.recognized);
    if read > 0 {
        opts.log(&format!("Reading the recognized text of {read} page(s)"));
    }
    let info = extract::doc_info(&doc);
    let heights: Vec<f64> = pages.iter().map(|p| p.height).collect();
    let mut outline = outline(&doc, &heights);
    // (a journal's review build: its form and letters left out, its pages of figure made figures)
    let (pages, review) = review::prepare(pages);
    let mut renderer = extract::PdfiumRenderer::new(&doc);
    let mut an = Analyzer::new(pages, &mut renderer, &log);
    if let Some(r) = review {
        opts.log(&format!("Review build: {} of {n} pages, {} pages of figure", r.kept.len(), r.figures.len()));
        if r.kept.len() < n {
            // (the outline's pages among those kept: an entry on a page left out goes to the next kept)
            outline.retain_mut(|e| match r.kept.iter().position(|&k| k >= e.page) {
                Some(i) => {
                    e.page = i;
                    true
                }
                None => false,
            });
            an.page_map = r.kept;
        }
        an.review_figures = r.figures;
    }
    an.book.outline = outline;
    an.work_type = opts.work_type.clone().unwrap_or_default();
    let paras = an.analyze();
    let guessed = an.meta_guess(&paras, &info, || quick_doi_doc(&doc, data));
    let body_size = an.body_size;
    let book = std::mem::take(&mut an.book);
    drop(an);
    assemble_book(paras, guessed, extra, body_size, opts, &book)
}

/// The PDF's outline (bookmarks) as a flat list in reading order, levels from 1, `y` from the top
/// of the page (0 when the destination gives none). A lone top entry with entries below it (the
/// book's title) is skipped; a part's chapters stay chapters ("PART I …" at the same level). Up to
/// three levels.
fn outline(doc: &PdfDocument, heights: &[f64]) -> Vec<book::OutlineEntry> {
    use pdfium_render::prelude::{PdfBookmark, PdfDestinationViewSettings};
    fn walk(b: Option<PdfBookmark>, level: usize, heights: &[f64], out: &mut Vec<book::OutlineEntry>, budget: &mut usize) {
        let mut cur = b;
        while let Some(bm) = cur {
            if *budget == 0 || level > 3 {
                return;
            }
            *budget -= 1;
            let title = bm.title().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(d) = bm.destination() {
                if let Ok(pi) = d.page_index() {
                    let page = pi as usize;
                    if page < heights.len() && !title.is_empty() {
                        let h = heights[page];
                        let y = match d.view_settings() {
                            Ok(PdfDestinationViewSettings::SpecificCoordinatesAndZoom(_, Some(y), _)) => {
                                let y = y.value as f64;
                                if y.is_finite() && y >= -1.0 && y <= h + 1.0 { (h - y).max(0.0) } else { 0.0 }
                            }
                            _ => 0.0,
                        };
                        out.push(book::OutlineEntry { title: title.clone(), level, page, y });
                    }
                }
            }
            let part = level == 1 && bm.first_child().is_some() && book::is_part_title(&title);
            walk(bm.first_child(), if part { level } else { level + 1 }, heights, out, budget);
            cur = bm.next_sibling();
        }
    }
    let bookmarks = doc.bookmarks();
    let mut root = bookmarks.root();
    // a lone top entry with several below it: the book's title
    while let Some(r) = &root {
        if r.next_sibling().is_none() && r.children_len() > 1 {
            root = r.first_child();
        } else {
            break;
        }
    }
    let mut out = Vec::new();
    let mut budget = 5000;
    walk(root, 1, heights, &mut out, &mut budget);
    let mut ix: Vec<usize> = (0..out.len()).collect();
    ix.sort_by_key(|&i| (out[i].page, i));
    ix.into_iter().map(|i| out[i].clone()).collect()
}

/// How far a caption is from a figure: the vertical gap for one above or below it; for one beside it (a
/// book's margin caption, level with its figure) the horizontal gap, so that a paragraph below the
/// figure isn't taken for its caption.
fn caption_gap(c: &layout::R, f: &layout::R) -> f64 {
    let vertical = (c.y0 - f.y1).abs().min((f.y0 - c.y1).abs());
    let overlap = c.y1.min(f.y1) - c.y0.max(f.y0);
    if overlap > 0.5 * (c.y1 - c.y0) && (c.x0 >= f.x1 - 2.0 || c.x1 <= f.x0 + 2.0) {
        return vertical.min((c.x0 - f.x1).max(f.x0 - c.x1).max(0.0));
    }
    vertical
}

/// The figures in the PDF by their label ([`super::jats::figure_key`]: "fig 3", "extended data
/// fig 2", "supplementary fig 1"): to fill in figures another source (an XML version without its
/// images) doesn't have. Empty when the PDF can't be read.
///
/// Matched by page, not through caption detection: a figure is the page with a line that starts
/// its caption ("Fig. 3 | …", "Extended Data Fig. 2 | See next page for caption"), and the image
/// is all figure areas on that page together (figures are often found in pieces). With several
/// captions on a page, each area goes to the nearest one, and no image reaches into a caption. A
/// page of figure without a caption (a full-page figure) has its caption at the top of the next
/// page or the foot of the previous one, when that page has another caption for its own figure.
pub fn figures_by_label(data: &[u8], log: &dyn Fn(&str)) -> std::collections::HashMap<String, super::BookImage> {
    use std::collections::HashMap;
    let mut out = HashMap::new();
    let Ok(p) = pdfium() else { return out };
    let Ok(doc) = open(p, data) else { return out };
    if doc.pages().is_empty() {
        return out;
    }
    let pages = extract::pages(&doc, log);
    let mut renderer = extract::PdfiumRenderer::new(&doc);
    let mut an = Analyzer::new(pages, &mut renderer, log);
    let paras = an.analyze();
    let mut areas: HashMap<usize, Vec<layout::R>> = HashMap::new();
    for p in paras.iter().filter(|p| p.kind == Kind::Figure) {
        areas.entry(p.page).or_default().push(p.bbox());
    }
    // caption starts: the label, then a separator (not "Fig. 5a)" in the text)
    // (a dot or en dash into a digit is the number's: "Fig. 1.2 |", not "Fig. 1" + ".2")
    let head = re!(concat!(
        r"(?i)^(?:Extended\s+Data\s+|Supplementary\s+|Supporting\s+)?(?:Figure|Fig\.?)\s*",
        layout::label_number!(),
        r"\s*(?:[|:—]|[.–](?:$|\D)|\s-\s)"
    ));
    // (each with its caption's box: the paragraph the line starts, else the line; on the pages with figures,
    // then on the pages next to them: a caption on its own beside a full page of figure)
    let mut heads: HashMap<usize, Vec<(String, layout::R)>> = HashMap::new();
    let mut seen = std::collections::HashSet::new();
    let mut order: Vec<usize> = areas.keys().copied().collect();
    order.sort_unstable();
    let mut near: Vec<usize> = order
        .iter()
        .flat_map(|&p| [p.wrapping_sub(1), p + 1])
        .filter(|q| *q < an.pages.len() && !areas.contains_key(q))
        .collect();
    near.sort_unstable();
    near.dedup();
    order.extend(near);
    for pno in order {
        for l in &an.pages[pno].lines {
            let t = layout::line_ends_cleaned(super::trim_ws(&l.text));
            let Some(key) = super::jats::figure_key(&t) else { continue };
            if seen.contains(&key) {
                continue;
            }
            let para = paras
                .iter()
                .find(|p| p.page == pno && p.kind != Kind::Figure && p.kind != Kind::Table && p.bbox().contains(&l.bbox, 1.0));
            // (or with no separator, "Fig. 1 Cross-platform workflow…", where the line starts a caption)
            let starts = para.is_some_and(|p| p.kind == Kind::Caption && p.lines.first().is_some_and(|f| f.bbox == l.bbox));
            if !head.is_match(&t) && !starts {
                continue;
            }
            seen.insert(key.clone());
            heads.entry(pno).or_default().push((key, para.map(|p| p.bbox()).unwrap_or(l.bbox)));
        }
    }
    let captions: HashMap<usize, Vec<layout::R>> = heads.iter().map(|(k, v)| (*k, v.iter().map(|h| h.1).collect())).collect();
    // a page of figure without a caption: the first caption of the next page, above its figures there, or
    // the last of the previous page, below its figures (one that page's own figure doesn't need)
    let mut bare: Vec<usize> = areas.keys().copied().filter(|p| !heads.contains_key(p)).collect();
    bare.sort_unstable();
    for pno in bare {
        let figs = &areas[&pno];
        let spare = |heads: &HashMap<usize, Vec<(String, layout::R)>>, q: usize| {
            heads.get(&q).map_or(0, |h| h.len()) >= 2 || !areas.contains_key(&q)
        };
        let at = |key: String| (key, layout::R::new(figs[0].x0, 1e9, figs[0].x1, 1e9));
        let next = heads.get(&(pno + 1)).and_then(|hs| hs.iter().min_by(|a, b| a.1.y0.total_cmp(&b.1.y0))).cloned();
        if let Some(h) = next.filter(|h| {
            spare(&heads, pno + 1) && areas.get(&(pno + 1)).is_none_or(|fs| fs.iter().all(|f| f.y0 >= h.1.y1 - 2.0))
        }) {
            heads.get_mut(&(pno + 1)).unwrap().retain(|x| x.0 != h.0);
            heads.insert(pno, vec![at(h.0)]);
            continue;
        }
        let prev = (pno > 0)
            .then(|| heads.get(&(pno - 1)).and_then(|hs| hs.iter().max_by(|a, b| a.1.y1.total_cmp(&b.1.y1))).cloned())
            .flatten();
        if let Some(h) = prev.filter(|h| {
            spare(&heads, pno - 1) && areas.get(&(pno - 1)).is_none_or(|fs| fs.iter().all(|f| f.y1 <= h.1.y0 + 2.0))
        }) {
            heads.get_mut(&(pno - 1)).unwrap().retain(|x| x.0 != h.0);
            heads.insert(pno, vec![at(h.0)]);
        }
    }
    let mut pages: Vec<usize> = heads.keys().copied().collect();
    pages.sort_unstable();
    for pno in pages {
        let hs = &heads[&pno];
        if hs.is_empty() {
            continue;
        }
        let mut rects: Vec<(String, layout::R)> = Vec::new();
        for a in areas.get(&pno).map(|v| v.as_slice()).unwrap_or(&[]) {
            // the caption nearest by the gap between them, not by their middles (a tall figure's caption
            // below it is nearer than the caption above it, which ends a figure on the page before)
            let Some(near) = hs.iter().min_by(|x, y| {
                (caption_gap(&x.1, a), (x.1.y0 - a.y0).abs()).partial_cmp(&(caption_gap(&y.1, a), (y.1.y0 - a.y0).abs())).unwrap_or(std::cmp::Ordering::Equal)
            }) else {
                continue;
            };
            match rects.iter_mut().find(|r| r.0 == near.0) {
                Some(r) => r.1 = r.1.union(a),
                None => rects.push((near.0.clone(), *a)),
            }
        }
        for (key, mut r) in rects {
            // never into a caption, another figure's or its own drawn over the picture's white (a figure
            // placed with its caption's room): cut at it
            for o in captions.get(&pno).map(|v| v.as_slice()).unwrap_or(&[]) {
                if o.intersects(&r, 0.0) && o.x1.min(r.x1) - o.x0.max(r.x0) > 0.5 * o.w() {
                    if (o.y0 + o.y1) / 2.0 < (r.y0 + r.y1) / 2.0 {
                        r.y0 = r.y0.max(o.y1);
                    } else {
                        r.y1 = r.y1.min(o.y0);
                    }
                }
            }
            // (and the margin the picture is drawn with stops at the text around it)
            for l in &an.pages[pno].lines {
                if l.bbox.x1.min(r.x1) - l.bbox.x0.max(r.x0) <= 0.0 || r.contains(&l.bbox, 0.0) {
                    continue;
                }
                if l.bbox.y1 <= r.y0 + 1.0 && l.bbox.y1 > r.y0 - 4.0 {
                    r.y0 = l.bbox.y1 + 4.0;
                }
                if l.bbox.y0 >= r.y1 - 1.0 && l.bbox.y0 < r.y1 + 4.0 {
                    r.y1 = l.bbox.y0 - 4.0;
                }
            }
            if r.h() <= 20.0 {
                continue;
            }
            // (a picture that fills it, if cut from a larger one)
            let photo = an.pages[pno].graphics.images.iter().any(|g| r.intersection(g).area() > 0.3 * r.area());
            let name = format!("p{}-{}", pno + 1, super::slug(&key, 60));
            if let Some(img) = an.render(pno, r, photo, &name) {
                out.insert(key, img);
            }
        }
    }
    out
}

/// Debug listing of the analysed paragraphs (set `P2E_DEBUG`), in the Swift converter's format.
fn debug_dump(paras: &[Para]) {
    for p in paras {
        let b = p.bbox();
        let text: String = p.text().chars().take(70).collect();
        println!(
            "p{:<2} {:<9} L{} sz{:4.1} bold{:.2} ({:3.0},{:3.0})-({:3.0},{:3.0}) {}",
            p.page + 1,
            format!("{:?}", p.kind).to_lowercase(),
            p.level,
            p.size(),
            p.lines.first().map(|l| l.bold).unwrap_or(0.0),
            b.x0,
            b.y0,
            b.x1,
            b.y1,
            text
        );
    }
}

/// The notes at the end of the chapters their markers are in, each as an `<aside>` whose label leads
/// back to the marker; a note whose marker wasn't found goes to the chapter it was found in.
/// (`notes`: id, label, the note's HTML, the chapter it was found in.)
pub fn place_footnotes(notes: &[(String, String, String, usize)], chapters: &mut [Chapter]) {
    if notes.is_empty() || chapters.is_empty() {
        return;
    }
    let mut by_chapter: Vec<(usize, String)> = Vec::new();
    for (id, label, html, home) in notes {
        let k = chapters.iter().position(|c| c.html.contains(&format!("href=\"#{id}\""))).unwrap_or((*home).min(chapters.len() - 1));
        let label = if chapters[k].html.contains(&format!("id=\"fnref-{id}\"")) {
            format!("<a href=\"#fnref-{id}\">{}</a>", esc(label))
        } else {
            format!("<span class=\"fn-label\">{}</span>", esc(label))
        };
        let aside = format!("<aside epub:type=\"footnote\" role=\"doc-footnote\" id=\"{id}\" class=\"footnote\"><p>{label} {html}</p></aside>");
        match by_chapter.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.1 += &aside,
            None => by_chapter.push((k, aside)),
        }
    }
    for (k, html) in by_chapter {
        let h = &mut chapters[k].html;
        let block = format!("<div class=\"footnotes\">{html}</div>");
        if h.ends_with("</section>") {
            h.truncate(h.len() - "</section>".len());
            *h += &block;
            *h += "</section>";
        } else {
            *h += &block;
        }
    }
}

/// The paragraph among the last few that stops in the middle of a word ("… and possi-") on the page
/// of `p` or the one before, for `p` starting in lower case ("bility of …") to go on.
fn broken_word_before(merged: &[Para], p: &Para) -> Option<usize> {
    if !p.text().starts_with(|c: char| c.is_lowercase()) {
        return None;
    }
    let mut seen = 0;
    for (k, q) in merged.iter().enumerate().rev() {
        if matches!(q.kind, Kind::Footnote | Kind::Sidenote) || q.boxed != p.boxed {
            continue;
        }
        seen += 1;
        if seen > 8 || q.page + 1 < p.page {
            return None;
        }
        let t = q.text();
        if matches!(q.kind, Kind::Text | Kind::Abstract) && t.chars().count() >= 100 && re!(r"\p{Ll}\p{Ll}[-\u{AD}]$").is_match(t.trim_end()) {
            return Some(k);
        }
    }
    None
}

/// A PDF's reference list: its entries keep the numbers they are printed with.
const REFS_OL: &str = "<ol class=\"refs\" style=\"list-style-type: none; padding-left: 0\">";

/// Turns analysed paragraphs into chapters (the rest of Swift's `PDFBook.build`).
pub fn assemble(paras: Vec<Para>, guessed: PaperMeta, extra: &PaperMeta, body_size: f64, opts: &Options) -> Result<Book> {
    assemble_book(paras, guessed, extra, body_size, opts, &book::BookInfo::default())
}

/// [`assemble`] for a paper or a book (`info` from the analyzer: kind, outline, index pages).
pub fn assemble_book(
    paras: Vec<Para>,
    guessed: PaperMeta,
    extra: &PaperMeta,
    body_size: f64,
    opts: &Options,
    info: &book::BookInfo,
) -> Result<Book> {
    let is_book = info.kind.is_book_like();
    let mut meta = guessed.clone();
    if !extra.title.is_empty() || !extra.authors.is_empty() {
        meta = extra.clone();
        meta.merge(&guessed);
    }
    if !meta.doi.is_empty() && meta.arxiv.is_empty() && !opts.offline {
        if let Some(mut cr) = crossref(&meta.doi) {
            opts.log(&format!("Found metadata for doi:{}", meta.doi));
            cr.merge(&meta);
            meta = cr;
        }
    }
    if is_book && meta.authors.is_empty() {
        meta.authors = book::title_page_authors(&paras);
    }
    // (a book's year is the one its copyright page gives, not the date the PDF was made: a draft's
    // build date, "February 8, 2026", for a book "released … in December 2023")
    if is_book {
        if let Some(y) = book::copyright_year(&paras) {
            if meta.date.is_empty() || meta.date.get(..4).and_then(|d| d.parse::<i32>().ok()).is_none_or(|d| y < d) {
                meta.date = y.to_string();
            }
        }
    }
    if std::env::var_os("P2E_DEBUG").is_some() {
        debug_dump(&paras);
    }
    let ends_sentence = |t: &str| t.ends_with('.') || t.ends_with('?') || t.ends_with('!') || t.ends_with(':');
    let caption_pages: HashSet<_> = paras
        .iter()
        .filter(|p| p.kind == Kind::Caption)
        .flat_map(|p| [p.page.saturating_sub(1), p.page, p.page + 1])
        .collect();
    // A short sequence of letters can also be part of a formula on a page without figures.
    let is_detached_label = |p: &Para| {
        if p.lines.len() > 4 {
            return false;
        }
        let text = p.text();
        let text = text.trim();
        text == "npg" || (caption_pages.contains(&p.page) && re!(r"^[A-Za-z](?:\s+[A-Za-z]){0,3}$").is_match(text))
    };
    // merge paragraphs split across columns/pages
    let mut merged: Vec<Para> = Vec::new();
    for p in paras {
        let text = p.text();
        if p.kind == Kind::Text && is_detached_label(&p) {
            merged.push(p);
            continue;
        }
        // A caption can wrap into a separate block with a slight font-size change.
        if p.kind == Kind::Text && text.starts_with(|c: char| c.is_lowercase()) {
            if let Some(caption) = merged.last_mut().filter(|q| q.kind == Kind::Caption && q.page == p.page && !ends_sentence(&q.text())) {
                if let (Some(last), Some(first)) = (caption.lines.last(), p.lines.first()) {
                    if first.size <= caption.size() + 0.1
                        && (first.size - last.size).abs() <= 1.0
                        && (first.bbox.x0 - last.bbox.x0).abs() < 2.0
                        && (first.bbox.y0 - last.bbox.y1).abs() <= 0.4 * first.size
                    {
                        caption.lines.extend(p.lines);
                        continue;
                    }
                }
            }
        }
        // (a caption's bold title going on on the line right under it: "Figure 3. Boxes drawn in" / "grey")
        if p.kind == Kind::Text && p.lines.len() == 1 && text.chars().next().is_some_and(|c| c.is_lowercase()) {
            if let Some(c) = merged.last_mut().filter(|c| c.kind == Kind::Caption && c.page == p.page) {
                let (first, last, l) = (&c.lines[0], c.lines.last().unwrap(), &p.lines[0]);
                if l.bold > 0.5
                    && last.bold > 0.5
                    && l.bbox.y0 >= last.bbox.y1 - 1.0
                    && l.bbox.y0 - last.bbox.y1 < 1.5 * l.size
                    && (l.bbox.x0 - first.bbox.x0).abs() < 2.0
                {
                    c.lines.extend(p.lines);
                    continue;
                }
            }
        }
        if p.kind == Kind::Text && text.chars().next().is_some_and(|c| c.is_lowercase()) {
            // (and past a figure's legend set as text in smaller type right after its caption, as many
            // lines as it has: "… at a" / [Figure 2, its caption, (A–D) …, (E) …] / "range of …"; not
            // smaller text that follows no caption, a box's first line in smaller type: "▲ Caution …";
            // one figure after another: each caption with the legend after it)
            let ps = p.size();
            let mut legends: HashSet<usize> = HashSet::new();
            let mut k = merged.len();
            loop {
                let mut small = Vec::new();
                while k > 0 && merged[k - 1].kind == Kind::Text
                    && (is_detached_label(&merged[k - 1]) || (merged[k - 1].size() > 0.0 && merged[k - 1].size() < ps - 0.8))
                {
                    small.push(k - 1);
                    k -= 1;
                }
                if k == 0 || !matches!(merged[k - 1].kind, Kind::Caption | Kind::Figure) {
                    break;
                }
                legends.extend(small);
                while k > 0 && matches!(merged[k - 1].kind, Kind::Caption | Kind::Figure) {
                    k -= 1;
                }
            }
            // (past figures, legends, front matter, notes and boxes set between the columns)
            let skip = |i: usize, q: &Para| {
                let short_label = q.kind == Kind::Text
                    && q.page != p.page
                    && q.lines.len() == 1
                    && q.size() < ps - 0.8
                    && layout::count(&q.text()) < 40;
                matches!(q.kind, Kind::Figure | Kind::Table | Kind::Caption | Kind::Front | Kind::Footnote | Kind::Sidenote | Kind::Code)
                    || q.boxed != p.boxed
                    // (and a piece of a line cropped as a formula, a lone "∗")
                    || (q.kind == Kind::Equation && q.eq_label.is_none() && layout::count(layout::trim(&q.text())) <= 3)
                    || legends.contains(&i)
                    || (q.kind == Kind::Text && is_detached_label(q))
                    || short_label
            };
            if let Some(j) = merged.iter().enumerate().rposition(|(i, q)| !skip(i, q)) {
                let between = (j + 1..merged.len())
                    .filter(|&i| !legends.contains(&i) && merged[i].boxed == p.boxed && !matches!(merged[i].kind, Kind::Footnote | Kind::Sidenote))
                    .count();
                let q = &mut merged[j];
                if q.kind == Kind::Text && between <= 8 && !ends_sentence(&q.text()) {
                    q.lines.extend(p.lines);
                    continue;
                }
                // (past a figure's own text too, its title and legend set as text, when the paragraph
                // before stops in the middle of a word: "… and possi-" / "bility of …")
                if let Some(k) = broken_word_before(&merged, &p) {
                    merged[k].lines.extend(p.lines);
                    continue;
                }
            }
        }
        merged.push(p);
    }
    // figure legends continue after the caption title in smaller type: fold them into the caption
    // (in a book only what follows right below it: its exercises and notes are set in that type too)
    let adjacent = |p: &Para, c: &Para| -> bool {
        let (Some(last), Some(first)) = (c.lines.last(), p.lines.first()) else { return false };
        p.page == c.page
            && first.bbox.y0 >= last.bbox.y0
            && first.bbox.y0 - last.bbox.y1 < 1.2 * p.size().max(1.0)
            && first.bbox.x0 < last.bbox.x1
            && first.bbox.x1 > last.bbox.x0
    };
    let mut folded: Vec<Para> = Vec::new();
    for p in merged {
        let text = p.text();
        let t = super::trim_ws(&text);
        let legend_like = re!(r"^\([A-Z][A-Za-z]{0,3}\)\s|^See also Figure|^Scale bars?").is_match(t);
        if p.kind == Kind::Text && p.boxed.is_none() && p.size() < body_size - 0.4 {
            if let Some(j) = folded.iter().rposition(|q| q.kind == Kind::Caption) {
                // a legend's "(D) …" panels continue after the page's body text when it runs onto the next page
                if (folded.len() - j <= 8 || legend_like)
                    && folded[j].page.abs_diff(p.page) <= 1
                    && (p.size() - folded[j].size()).abs() < 0.8
                    && (legend_like || j == folded.len() - 1)
                    && (!is_book || adjacent(&p, &folded[j]))
                {
                    let q = &mut folded[j];
                    let mut lines = std::mem::take(&mut q.lines);
                    lines.extend(p.lines);
                    *q = Para::new(lines, q.page, Kind::Caption);
                    continue;
                }
            }
        }
        folded.push(p);
    }
    let merged = folded;
    // the reference list: one entry per reference
    let (merged, ref_entry) = refs::mark(merged, body_size);
    // a review build's figures where their legends are in the text, the legends their captions
    let (merged, mut cap_of) = review::place_figures(merged);
    // attach captions to the nearest figure/table on the same page
    // (not to a review build's figure page: its legend is in the text, or it has none)
    let is_table_caption = |c: &Para| re!(r"(?i)^(supplementary\s+)?table").is_match(&c.text());
    let used = |cap_of: &Vec<(usize, usize)>, j: usize| cap_of.iter().any(|x| x.1 == j);
    for (i, p) in merged.iter().enumerate() {
        if !matches!(p.kind, Kind::Figure | Kind::Table | Kind::Code) || p.figure_label.is_some() {
            continue;
        }
        let mut best: Option<usize> = None;
        let mut bd = f64::MAX;
        for (j, c) in merged.iter().enumerate().take(i + 5).skip(i.saturating_sub(4)) {
            if c.kind != Kind::Caption || c.page != p.page || used(&cap_of, j) {
                continue;
            }
            if (p.kind == Kind::Table) != is_table_caption(c) {
                continue;
            }
            // (an algorithm's caption heads its box)
            if c.text().starts_with("Algorithm") && c.bbox().y0 > p.bbox().y0 {
                continue;
            }
            let (cb, pb) = (c.bbox(), p.bbox());
            let d = caption_gap(&cb, &pb);
            // (beside it only if no other figure on the page is nearer: not the next column's caption)
            if d < (cb.y0 - pb.y1).abs().min((pb.y0 - cb.y1).abs())
                && merged.iter().enumerate().any(|(k, q)| k != i && q.kind == p.kind && q.page == p.page && caption_gap(&cb, &q.bbox()) < d)
            {
                continue;
            }
            if d < bd && d < 120.0 {
                best = Some(j);
                bd = d;
            }
        }
        if let Some(b) = best {
            cap_of.push((i, b));
        }
    }
    // a full page of figure without a caption, and on the next page a caption above a figure that has another
    // one below it: the caption at the top is the full page's (Fig. 1 on its own page, its caption at the top
    // of the next one over Fig. 2, Fig. 2's caption under it)
    for (i, p) in merged.iter().enumerate() {
        if p.kind != Kind::Figure || p.figure_label.is_some() || cap_of.iter().any(|x| x.0 == i) || !p.region.map(|r| r.area() > 40000.0).unwrap_or(false) {
            continue;
        }
        let Some(k) = cap_of.iter().position(|&(g, c)| {
            merged[g].kind == Kind::Figure && merged[g].figure_label.is_none()
                && merged[g].page == p.page + 1
                && merged[c].bbox().y1 <= merged[g].bbox().y0 + 2.0
                && !merged.iter().any(|q| q.page == p.page + 1 && q.kind == Kind::Figure && q.bbox().y0 < merged[c].bbox().y0)
        }) else {
            continue;
        };
        let (g, c) = cap_of[k];
        let qb = merged[g].bbox();
        let other = merged.iter().enumerate().position(|(j, o)| {
            o.kind == Kind::Caption
                && o.page == merged[g].page
                && j != c
                && !used(&cap_of, j)
                && o.bbox().y0 >= qb.y1 - 2.0
                && caption_gap(&o.bbox(), &qb) < 120.0
                && !is_table_caption(o)
        });
        if let Some(other) = other {
            cap_of[k] = (g, other);
            cap_of.push((i, c));
        }
    }
    for (i, p) in merged.iter().enumerate() {
        if !matches!(p.kind, Kind::Figure | Kind::Table)
            || p.figure_label.is_some()
            || cap_of.iter().any(|x| x.0 == i)
            || !p.region.map(|r| r.area() > 40000.0).unwrap_or(false)
        {
            continue;
        }
        let mut best: Option<usize> = None;
        let mut bd = usize::MAX;
        for (j, c) in merged.iter().enumerate().take(i + 13).skip(i.saturating_sub(12)) {
            if c.kind != Kind::Caption || c.page.abs_diff(p.page) != 1 || used(&cap_of, j) {
                continue;
            }
            if (p.kind == Kind::Table) != is_table_caption(c) {
                continue;
            }
            if j.abs_diff(i) < bd {
                best = Some(j);
                bd = j.abs_diff(i);
            }
        }
        if let Some(b) = best {
            cap_of.push((i, b));
        }
    }

    // a book: chapters from its outline
    let plan = if is_book && !info.outline.is_empty() { Some(book::plan(&merged, &info.outline)) } else { None };
    let outline_sections = plan.as_ref().map(|p| p.entries.iter().any(|e| e.level >= 2)).unwrap_or(false);
    let mut next_entry = 0;
    let mut index_opened = false;
    let mut chapter_label: Option<String> = None;
    struct Cur {
        title: String,
        html: String,
        headings: Vec<Heading>,
    }
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut cur: Option<Cur> = None;
    let mut images: Vec<BookImage> = Vec::new();
    let mut eq_ids: HashSet<String> = HashSet::new();
    // an index line's level by where it starts in its column: 0 an entry, 1 a sub-entry, 2 set in further
    let mut index_lefts: std::collections::HashMap<usize, Vec<f64>> = Default::default();
    if is_book {
        for p in merged.iter().filter(|p| info.on_index_page(p.page)) {
            for l in &p.lines {
                index_lefts.entry(l.page).or_default().push(l.bbox.x0);
            }
        }
    }
    let index_level = |l: &layout::PLine| -> usize {
        let mut xs = index_lefts.get(&l.page).cloned().unwrap_or_default();
        xs.sort_by(|a, b| a.total_cmp(b));
        // the column's entries' left edge: the leftmost start within 60 pt left of this line
        let Some(left) = xs.iter().copied().find(|&x| x > l.bbox.x0 - 60.0 && x <= l.bbox.x0 + 1.0) else { return 0 };
        let d = l.bbox.x0 - left;
        if d < 4.0 {
            return 0;
        }
        // the sub-entries' indent: the most common indent in the column (to the nearest 2 pt)
        let mut counts: std::collections::HashMap<i64, usize> = Default::default();
        for x in xs.iter().filter(|&&x| x - left >= 4.0 && x - left < 60.0) {
            *counts.entry(((x - left) / 2.0).round() as i64).or_default() += 1;
        }
        let step = counts.iter().max_by_key(|(k, v)| (**v, -**k)).map(|(k, _)| *k as f64 * 2.0).unwrap_or(d);
        if d < step + 4.0 { 1 } else { 2 }
    };
    let mut front = String::new();
    // the author list printed in the text, and what follows it (`in_author_block`)
    let mut in_author_block = false;
    let mut late_front = String::new();
    let mut auto_id = 0;
    let mut next_id = || {
        auto_id += 1;
        format!("s{auto_id}")
    };
    fn close(cur: &mut Option<Cur>, chapters: &mut Vec<Chapter>) {
        if let Some(c) = cur.take() {
            chapters.push(Chapter { title: c.title, html: format!("<section>{}</section>", layout::bullet_lists(&c.html)), headings: c.headings });
        }
    }
    let open = |title: &str, id: String, cur: &mut Option<Cur>, chapters: &mut Vec<Chapter>| {
        close(cur, chapters);
        *cur = Some(Cur {
            title: title.to_string(),
            html: format!("<h1 id=\"{id}\">{}</h1>", esc(title)),
            headings: vec![Heading { level: 1, id, title: title.to_string() }],
        });
    };

    let has_intro = merged
        .iter()
        .any(|p| p.kind == Kind::Heading && re!(r"(?i)introduction|background").is_match(&p.text()));
    let mut abstract_done = false;
    let mut intro_done = false;
    let mut last_kind: Option<Kind> = None;
    let missing_title = meta.title.is_empty();
    let mut open_box: Option<usize> = None;
    let mut in_list = false;
    // footnotes: each goes to the end of the chapter its marker is in (else the one it was found in)
    let mut footnotes: Vec<(String, String, String, usize)> = Vec::new();
    for (i, p) in merged.iter().enumerate() {
        // appends to the current chapter, opening "Main text" if there is none
        macro_rules! append {
            ($html:expr) => {{
                let h: String = $html;
                if cur.is_none() {
                    let id = next_id();
                    open(if is_book { "Front matter" } else { "Main text" }, id, &mut cur, &mut chapters);
                }
                cur.as_mut().unwrap().html += &h;
            }};
        }
        if let Some(plan) = &plan {
            // the outline's entries that start here
            while next_entry < plan.entries.len() && !book::before(p, &plan.entries[next_entry]) {
                if in_list {
                    append!("</ol>".to_string());
                    in_list = false;
                }
                if open_box.is_some() {
                    append!("</div>".to_string());
                    open_box = None;
                }
                let (e, title) = (&plan.entries[next_entry], &plan.titles[next_entry]);
                let id = next_id();
                if e.level <= 1 {
                    open(title, id, &mut cur, &mut chapters);
                } else {
                    let h = e.level.min(3);
                    append!(format!("<h{h} id=\"{id}\">{}</h{h}>", esc(title)));
                    if h == 2 {
                        cur.as_mut().unwrap().headings.push(Heading { level: 2, id, title: title.clone() });
                    }
                }
                next_entry += 1;
            }
            if plan.consumed.contains(&i) {
                continue;
            }
        }
        // a book's index: one entry (line) per paragraph, in one chapter
        if is_book && info.on_index_page(p.page) && matches!(p.kind, Kind::Text | Kind::Heading | Kind::Caption | Kind::Front | Kind::Title) {
            if in_list {
                append!("</ol>".to_string());
                in_list = false;
            }
            if plan.is_none() && !index_opened {
                let id = next_id();
                open("Index", id, &mut cur, &mut chapters);
                index_opened = true;
            }
            if book::is_index_title(&p.text()) {
                continue;
            }
            for l in &p.lines {
                let t = l.text.replace(layout::GLUE, "").replace(layout::HARD_HYPHEN, "-");
                let t = t.trim();
                if t.is_empty() {
                    continue;
                }
                // (a sub-entry is set in from its column's entries; set in further, a sub-entry's sub-entry,
                // or, starting with a page number, the entry's numbers going on)
                match index_level(l) {
                    1 => append!(format!("<p class=\"index sub\">{}</p>", esc(t))),
                    2 if t.starts_with(|c: char| c.is_ascii_digit()) && cur.as_ref().is_some_and(|c| c.html.ends_with("</p>")) => {
                        let c = cur.as_mut().unwrap();
                        c.html.truncate(c.html.len() - 4);
                        c.html += &format!(" {}</p>", esc(t));
                    }
                    2 => append!(format!("<p class=\"index sub sub2\">{}</p>", esc(t))),
                    _ => append!(format!("<p class=\"index\">{}</p>", esc(t))),
                }
            }
            continue;
        }
        // the author list printed in the text (a Nature comment's, at the end of the last page, in bold:
        // no headings), and the affiliation numbers it leaves on lines of their own ("2,4,5 &"): the
        // names are under the title already; the affiliations and e-mail after it go to the front matter
        if !is_book && matches!(p.kind, Kind::Heading | Kind::Text) && p.char_count() < 400 {
            let text = p.text();
            if layout::is_author_list_piece(&text, &meta.authors, in_author_block) {
                in_author_block = in_author_block || text.chars().any(char::is_alphabetic);
                continue;
            }
        }
        if in_author_block {
            let starts_sup = p.lines.first().and_then(|l| l.spans.first()).is_some_and(|s| s.sup);
            if matches!(p.kind, Kind::Text | Kind::Front)
                && (re!(r"(?i)^\s*(\d{1,2}\s*\p{Lu}|e-?mail|correspond|\*\s*corresp|these authors|present address)").is_match(&p.text()) || starts_sup)
            {
                late_front += &format!("<p>{}</p>", styled(p));
                continue;
            }
            in_author_block = false;
        }
        if p.kind == Kind::Footnote {
            if let Some(id) = &p.note_id {
                footnotes.push((id.clone(), p.note_label.clone().unwrap_or_default(), styled(p), chapters.len()));
            }
            continue;
        }
        // reference entries: one list item each (numbered as printed)
        if in_list && !ref_entry[i] {
            append!("</ol>".to_string());
            in_list = false;
        }
        if p.kind == Kind::Sidenote {
            append!(format!("<aside class=\"sidenote\" role=\"note\"><p>{}</p></aside>", styled(p)));
            continue;
        }
        if ref_entry[i] {
            if !in_list {
                append!(REFS_OL.to_string());
                in_list = true;
            }
            append!(format!("<li>{}</li>", styled(p)));
            continue;
        }
        // a box's paragraphs, kept together
        if p.boxed != open_box {
            if open_box.is_some() {
                append!("</div>".to_string());
            }
            if p.boxed.is_some() {
                append!("<div class=\"box\">".to_string());
            }
            open_box = p.boxed;
        }
        match p.kind {
            Kind::Figure | Kind::Table => {
                let cap = cap_of.iter().find(|x| x.0 == i).map(|x| styled(&merged[x.1])).unwrap_or_default();
                if let Some(img) = p.asset.clone() {
                    let src = format!("../images/{}", img.file_name);
                    images.push(img);
                    if p.kind == Kind::Table {
                        let c = if cap.is_empty() { String::new() } else { format!("<p class=\"caption\">{cap}</p>") };
                        append!(format!("<div class=\"table-wrap\">{c}<img src=\"{src}\" alt=\"Table\"/></div>"));
                    } else {
                        let c = if cap.is_empty() { String::new() } else { format!("<figcaption>{cap}</figcaption>") };
                        let alt = esc(p.alt.as_deref().unwrap_or("Figure"));
                        append!(format!("<figure><img src=\"{src}\" alt=\"{alt}\"/>{c}</figure>"));
                    }
                }
            }
            Kind::Code => {
                // a listing: its lines as they are set, under its caption ("Figure 7.8 Sample code…")
                let code = format!("<pre><code>{}</code></pre>", esc(&code::code_text(p)));
                match cap_of.iter().find(|x| x.0 == i) {
                    Some(x) => append!(format!("<figure class=\"code\">{code}<figcaption>{}</figcaption></figure>", styled(&merged[x.1]))),
                    None => append!(code),
                }
            }
            _ if used(&cap_of, i) => {}
            Kind::Title => {
                if missing_title {
                    meta.title = layout::without_title_label(&p.text());
                }
            }
            Kind::Heading if is_book => {
                let text = p.text();
                let mut t = super::trim_ws(&text).to_string();
                if plan.is_some() {
                    // the outline gives the chapters: a heading it doesn't list is a sub-heading
                    // (and a chapter's Notes, Problems, Exercises: sections of it, in the navigation)
                    let section = (!outline_sections && re!(r"^(\d{1,3}|[A-Z])\.\d{1,3}\.?\s+\S").is_match(&t)) || book::is_end_section(&t);
                    // (the title page's author and date lines are no headings)
                    if !section && p.page <= 2 && (meta.authors.iter().any(|a| layout::similar(a, &t)) || book::is_date_line(&t)) {
                        append!(format!("<p class=\"titlepage\">{}</p>", esc(&t)));
                        continue;
                    }
                    let id = next_id();
                    let h = if section { 2 } else { 3 };
                    append!(format!("<h{h} id=\"{id}\">{}</h{h}>", esc(&t)));
                    if section {
                        cur.as_mut().unwrap().headings.push(Heading { level: 2, id, title: t });
                    }
                } else if let (Some(l), true) = (book::chapter_label(&t), merged.get(i + 1).is_some_and(|q| q.kind == Kind::Heading)) {
                    // no outline: "Chapter 3" over the chapter's title makes one title
                    chapter_label = Some(l);
                } else if let Some(l) = chapter_label.take() {
                    t = format!("{l} {t}");
                    let id = next_id();
                    open(&t, id, &mut cur, &mut chapters);
                } else if p.level <= 1 {
                    let id = next_id();
                    open(&t, id, &mut cur, &mut chapters);
                } else {
                    let id = next_id();
                    let h = p.level.min(3);
                    append!(format!("<h{h} id=\"{id}\">{}</h{h}>", esc(&t)));
                    if h == 2 {
                        cur.as_mut().unwrap().headings.push(Heading { level: 2, id, title: t });
                    }
                }
            }
            Kind::Heading => {
                let text = p.text();
                let t = super::trim_ws(&text);
                if t.to_lowercase().starts_with("abstract") {
                    abstract_done = true;
                }
                if p.level <= 1 {
                    let id = next_id();
                    open(t, id, &mut cur, &mut chapters);
                } else {
                    let id = next_id();
                    let h = p.level.min(3);
                    append!(format!("<h{h} id=\"{id}\">{}</h{h}>", esc(t)));
                    if h == 2 {
                        cur.as_mut().unwrap().headings.push(Heading { level: 2, id, title: t.to_string() });
                    }
                }
            }
            Kind::Front => {
                // (the author list is on the title page already, from the metadata: its lines here would only
                // repeat it, split where ORCID icons sit and mixed with a side column of dates)
                if !(!meta.title.is_empty() && layout::similar(&p.text(), &meta.title))
                    && !layout::is_author_list_piece(&p.text(), &meta.authors, false)
                {
                    front += &format!("<p>{}</p>", styled(p));
                }
            }
            Kind::Abstract => {
                if !abstract_done {
                    let id = next_id();
                    open("Abstract", id, &mut cur, &mut chapters);
                    abstract_done = true;
                }
                let s = styled(p);
                let s = re!(r"(?i)^(<strong>)?Abstract(</strong>)?[.:]?(</strong>)?\s*").replace(&s, "").into_owned();
                // (a paragraph that goes on from the one before: "… three axes:" | "experimental scale, …")
                let goes_on = last_kind == Some(Kind::Abstract)
                    && s.starts_with(|c: char| c.is_lowercase())
                    && cur.as_ref().is_some_and(|c| {
                        c.html.strip_suffix("</p>").is_some_and(|h| !h.ends_with('.') && !h.ends_with('?') && !h.ends_with('!'))
                    });
                if goes_on {
                    let c = cur.as_mut().unwrap();
                    c.html.truncate(c.html.len() - 4);
                    c.html += &format!(" {s}</p>");
                } else {
                    append!(format!("<p>{s}</p>"));
                }
            }
            Kind::Equation => {
                if let Some(img) = p.asset.clone() {
                    let src = format!("../images/{}", img.file_name);
                    images.push(img);
                    let wem = p.ink_width.map(|w| w + 4.0).unwrap_or(p.bbox().w() + 8.0) / body_size.max(6.0) * 0.95;
                    // its text as the alternative (search, VoiceOver); its number as text, for references
                    let alt = equations::equation_text(p);
                    let alt = if alt.is_empty() { "equation".to_string() } else { alt };
                    let img = format!("<img class=\"equation\" src=\"{src}\" alt=\"{}\" style=\"width: {wem:.1}em\"/>", esc(&alt));
                    if let Some(label) = &p.eq_label {
                        let key = label.replace('.', "-");
                        let mut eid = format!("eq-{key}");
                        let mut k = 1;
                        while eq_ids.contains(&eid) {
                            k += 1;
                            eid = format!("eq-{key}-{k}");
                        }
                        eq_ids.insert(eid.clone());
                        append!(format!("<div class=\"equation\" id=\"{eid}\"><span class=\"eqlabel eqno\">({})</span>{img}</div>", esc(label)));
                    } else {
                        append!(format!("<div class=\"equation\">{img}</div>"));
                    }
                }
            }
            Kind::Caption => {
                let cap = styled(p);
                // A figure's legend that wasn't paired with it (on the next page, or too far below
                // it) but comes right after it and says it is a figure's: into that figure, so the
                // reader knows the figure by its number ("Fig. 2b" links to it).
                let plain: String = {
                    let mut out = String::new();
                    let mut tag = false;
                    for ch in cap.chars() {
                        match ch {
                            '<' => tag = true,
                            '>' => tag = false,
                            c if !tag => out.push(c),
                            _ => {}
                        }
                    }
                    out
                };
                let figure_legend = plain.trim_start().starts_with("Fig") || plain.trim_start().starts_with("FIG");
                let into = cur.as_mut().filter(|_| figure_legend).and_then(|c| {
                    let start = c.html.rfind("<figure")?;
                    (c.html.ends_with("</figure>") && !c.html[start..].contains("<figcaption>")).then_some(c)
                });
                match into {
                    Some(c) => {
                        let at = c.html.len() - "</figure>".len();
                        c.html.insert_str(at, &format!("<figcaption>{cap}</figcaption>"));
                    }
                    None => append!(format!("<p class=\"caption\">{cap}</p>")),
                }
            }
            Kind::Footnote | Kind::Sidenote => {}
            Kind::Text => {
                if abstract_done && !intro_done && last_kind == Some(Kind::Abstract) && !has_intro && p.boxed.is_none() {
                    let id = next_id();
                    open("Introduction", id, &mut cur, &mut chapters);
                }
                intro_done = intro_done || last_kind == Some(Kind::Heading);
                append!(format!("<p>{}</p>", styled(p)));
            }
        }
        if !matches!(p.kind, Kind::Front | Kind::Footnote | Kind::Sidenote) {
            last_kind = Some(p.kind);
        }
    }
    if let Some(c) = cur.as_mut() {
        if in_list {
            c.html += "</ol>";
        }
        if open_box.is_some() {
            c.html += "</div>";
        }
    }
    close(&mut cur, &mut chapters);
    place_footnotes(&footnotes, &mut chapters);
    if is_book {
        // outline entries with nothing under them (a "Contents" entry, its pages left out)
        chapters.retain(|c| re!(r"<(p|img|li|figure|table|div)\b").is_match(&c.html));
    }
    front += &late_front;
    if !front.is_empty() && meta.affiliations_html.is_empty() {
        meta.affiliations_html = layout::bullet_lists(&front);
    }
    if chapters.is_empty() {
        return Err(fail("Could not find any text in the PDF (is it a scanned image?)."));
    }
    let mut notes = vec!["Converted from the PDF without AI: equations and tables are kept as images.".to_string()];
    if is_book {
        notes.push(format!(
            "Converted as a {}{}: {}.",
            info.kind.as_str(),
            if plan.is_some() { ", chapters from the PDF's outline" } else { "" },
            info.reasons.join("; ")
        ));
    }
    Ok(Book {
        meta,
        chapters,
        images,
        source_label: "PDF (layout analysis)".into(),
        notes,
        kind: info.kind,
        kind_reasons: info.reasons.clone(),
    })
}

#[cfg(test)]
mod tests;
