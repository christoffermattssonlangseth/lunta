//! Scanned PDFs: text recognized on the device (OCR) read in place of a page's missing text layer,
//! as the Swift converter does it (`apple/Paper2EpubKit/.../PDFRecognized.swift`). An app that
//! recognizes a scanned PDF's pages passes their lines in [`super::super::Options::recognized`];
//! `build` reads each page that has (almost) no text of its own from them. The desktop app draws
//! the pages to read with [`page_images`] (PDFium); the Android app draws them itself and finds
//! the pages to read with [`pages_without_text`].

use super::layout::{PLine, Page, PageGraphics, Span, R};
use super::{extract, open, pdfium};
use crate::convert::Result;
use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A line of text recognized in a scanned page, and where it is: points from the top left of its
/// page (as [`RecognizedPage`] is drawn).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct RecognizedLine {
    pub text: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// A scanned page's recognized lines and the size of the page as they were read on it (points; a
/// page turned by its /Rotate is read as shown, so width and height may be swapped).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecognizedPage {
    pub width: f64,
    pub height: f64,
    pub lines: Vec<RecognizedLine>,
}

/// Recognized text by page index (from 0).
pub type Recognized = HashMap<usize, RecognizedPage>;

/// A scanned page's recognized lines as an app passes them over UniFFI: the page's index (from
/// 0), its size as it was read (points) and its lines.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScannedPage {
    pub index: u32,
    pub width: f64,
    pub height: f64,
    pub lines: Vec<RecognizedLine>,
}

/// The apps' scanned pages by page index.
pub fn from_scanned(pages: Vec<ScannedPage>) -> Recognized {
    pages.into_iter().map(|p| (p.index as usize, RecognizedPage { width: p.width, height: p.height, lines: p.lines })).collect()
}

/// The PDF has no text layer, or almost none (fewer than 40 letters and digits a page on its
/// first 12 pages): Recognize Text is offered for it (the Swift `needsTextRecognition`). A PDF
/// that can't be read is not.
pub fn needs_recognition(data: &[u8]) -> bool {
    let Ok(p) = pdfium() else { return false };
    let Ok(doc) = open(p, data) else { return false };
    let n = (doc.pages().len() as usize).min(12);
    if n == 0 {
        return false;
    }
    let letters: usize = (0..n).map(|i| extract::page_text(&doc, i).chars().filter(|c| c.is_alphanumeric()).count()).sum();
    letters < 40 * n
}

/// The pages (from 0) with too little text of their own: the ones Recognize Text reads.
pub fn pages_without_text(data: &[u8]) -> Result<Vec<usize>> {
    let p = pdfium()?;
    let doc = open(p, data)?;
    Ok((0..doc.pages().len() as usize).filter(|&i| lacks_text(&extract::page_text(&doc, i))).collect())
}

/// Draws each of `pages` as shown (turned by its /Rotate) in grey at `dpi` dots an inch, at
/// most `max_side` pixels on its longer side, on white, and hands it to `read` with the page's
/// index and the scale (pixels a point) it was drawn at. `read` returning an error stops there.
pub fn page_images(
    data: &[u8],
    pages: &[usize],
    dpi: f64,
    max_side: u32,
    read: &mut dyn FnMut(usize, image::GrayImage, f64) -> std::result::Result<(), String>,
) -> Result<()> {
    let p = pdfium()?;
    let doc = open(p, data)?;
    for &i in pages {
        let Ok(page) = doc.pages().get(i as i32) else { continue };
        let (w, h) = (page.width().value as f64, page.height().value as f64);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let scale = (dpi / 72.0).min(max_side as f64 / w.max(h));
        let cfg = PdfRenderConfig::new().scale_page_by_factor(scale as f32).render_form_data(true);
        let img = page
            .render_with_config(&cfg)
            .map_err(|e| crate::convert::fail(&format!("Couldn't draw page {}: {e:?}", i + 1)))?
            .as_image()
            .map_err(|e| crate::convert::fail(&format!("Couldn't draw page {}: {e:?}", i + 1)))?;
        // the scale the picture came out at (its width over the page's, as shown)
        let shown = if img.width() >= img.height() { w.max(h) } else { w.min(h) };
        read(i, img.to_luma8(), img.width() as f64 / shown).map_err(|e| crate::convert::fail(&e))?;
    }
    Ok(())
}

/// A page with too little text of its own for recognized lines to be second best.
pub fn lacks_text(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() < 40
}

/// The type size of each line from its height. OCR boxes vary from line to line (capitals,
/// descenders), so lines within a quarter of the typical height get the typical size (the body
/// text's); sizes are rounded to half a point, so headings and small print still differ.
pub fn sizes(heights: &[f64]) -> Vec<f64> {
    let mut sorted: Vec<f64> = heights.iter().copied().filter(|h| *h > 0.0).collect();
    if sorted.is_empty() {
        return heights.iter().map(|_| 10.0).collect();
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let typical = sorted[sorted.len() / 2];
    let size = |h: f64| (h * 0.85 * 2.0).round() / 2.0;
    heights.iter().map(|&h| if (h - typical).abs() <= 0.25 * typical { size(typical) } else { size(h) }).collect()
}

/// A page's lines from its recognized lines (`sizes`: from [`sizes`], in the same order), top to
/// bottom and left to right.
pub fn lines(page: &RecognizedPage, sizes: &[f64], pno: usize) -> Vec<PLine> {
    let mut out: Vec<PLine> = page
        .lines
        .iter()
        .zip(sizes)
        .filter_map(|(l, &size)| {
            let text = l.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() || l.x1 <= l.x0 || l.y1 <= l.y0 {
                return None;
            }
            Some(PLine {
                spans: vec![Span { text: text.clone(), ..Default::default() }],
                text,
                bbox: R { x0: l.x0, y0: l.y0, x1: l.x1, y1: l.y1 },
                size,
                bold: 0.0,
                math: 0.0,
                page: pno,
                cmr: 0.0,
                mono: 0.0,
                tag_split: false,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        let same = (a.bbox.y0 - b.bbox.y0).abs() <= 0.5 * (a.bbox.y1 - a.bbox.y0).min(b.bbox.y1 - b.bbox.y0);
        if same { a.bbox.x0.total_cmp(&b.bbox.x0) } else { a.bbox.y0.total_cmp(&b.bbox.y0) }
    });
    out
}

/// Puts the recognized lines in place of the text of the pages that lack their own; such a page
/// has no figures (it is one picture of itself) and takes the size it was read at. Returns how
/// many pages were read from recognized text.
pub fn apply(pages: &mut [Page], recognized: &Recognized) -> usize {
    if recognized.is_empty() {
        return 0;
    }
    let mut order: Vec<usize> = recognized.keys().copied().filter(|k| *k < pages.len()).collect();
    order.sort_unstable();
    let heights: Vec<f64> = order.iter().flat_map(|k| recognized[k].lines.iter().map(|l| l.y1 - l.y0)).collect();
    let all = sizes(&heights);
    let mut at = 0;
    let mut used = 0;
    for k in order {
        let r = &recognized[&k];
        let n = r.lines.len();
        let own: String = pages[k].lines.iter().map(|l| l.text.as_str()).collect();
        if !r.lines.is_empty() && lacks_text(&own) {
            pages[k] = Page { width: r.width, height: r.height, lines: lines(r, &all[at..at + n], k), graphics: PageGraphics::default() };
            used += 1;
        }
        at += n;
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(t: &str, y: f64, h: f64) -> RecognizedLine {
        RecognizedLine { text: t.into(), x0: 72.0, y0: y, x1: 72.0 + 6.0 * t.len() as f64, y1: y + h }
    }

    #[test]
    fn typical_heights_are_one_size() {
        let s = sizes(&[12.0, 13.5, 12.5, 14.0, 20.0, 12.0]);
        assert!(s[0] == s[1] && s[1] == s[2] && s[2] == s[3] && s[3] == s[5], "{s:?}");
        assert!(s[4] > s[0] + 3.0);
        assert!(sizes(&[]).is_empty());
    }

    #[test]
    fn recognized_lines_replace_a_page_without_text() {
        let mut pages = vec![Page { width: 612.0, height: 792.0, ..Default::default() }, Page::default()];
        // the second page has its own text: it keeps it
        pages[1].lines = lines(
            &RecognizedPage { width: 612.0, height: 792.0, lines: vec![line("A page with its own text layer, long enough to count as text.", 100.0, 12.0)] },
            &[10.0],
            1,
        );
        let page = |ls: Vec<RecognizedLine>| RecognizedPage { width: 612.0, height: 792.0, lines: ls };
        let rec: Recognized = [
            (0, page(vec![line("second  line", 130.0, 13.0), line("Introduction", 100.0, 20.0), line("first", 116.0, 12.0)])),
            (1, page(vec![line("not used", 100.0, 12.0)])),
            (7, page(vec![line("no such page", 100.0, 12.0)])),
        ]
        .into_iter()
        .collect();
        assert_eq!(apply(&mut pages, &rec), 1);
        let texts: Vec<&str> = pages[0].lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, vec!["Introduction", "first", "second line"]);
        assert!(pages[0].lines[0].size > pages[0].lines[1].size);
        assert_eq!(pages[0].lines[1].page, 0);
        assert!(pages[1].lines[0].text.starts_with("A page with its own text"));
        // JSON as an app passes it
        let json = r#"{"width":612,"height":792,"lines":[{"text":"Hej","x0":1,"y0":2,"x1":3,"y1":4}]}"#;
        let p: RecognizedPage = serde_json::from_str(json).unwrap();
        assert_eq!(p.lines[0].text, "Hej");
    }
}
