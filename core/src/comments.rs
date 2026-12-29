//! **Export Comments…**: a paper's highlights and notes as a document to hand to co-reviewers or a
//! supervisor (Markdown and PDF), each with where it is in the paper.
//!
//! - Notes on the whole paper (an empty quote) come first, as "Summary".
//! - Then every highlight in reading order: a location line ("p. 21, l. 3 · Cell segmentation",
//!   "Figure 2C (legend) · p. 15, l. 6"), the passage quoted, the note. Highlights without a note
//!   are shown compactly (or left out). Figure marks: "Figure 3, marked region (upper left)".
//! - Optionally grouped by colour, and without the paper's title and authors (a confidential
//!   manuscript under review).
//!
//! Where a passage is:
//! - **page and line**, from the PDF's lines (PDFKit on the Mac and iPhone, PDFium elsewhere; see
//!   `refcite::TextLine`): the passage is found in the page text ignoring whitespace, hyphens,
//!   punctuation, case, accents and ligatures (the quote comes from the reading view, which joins
//!   hyphenated words and lines). The page is the number printed on the page when the PDF has
//!   them (a lone number at the top or bottom of the pages, in step with the PDF's pages), else
//!   the PDF's page. The line is the manuscript's own line number when it has them in the margin
//!   (a column of increasing numbers beside the text), else counted from the top of the page (of
//!   the column, on a page in two columns).
//! - **section and figure**, from the reading view: the nearest heading before the passage, and
//!   for a passage in a figure's legend the figure ("Figure 2") and panel: the last "(C)",
//!   "(G and H)", "(D–F)" or "c," at or before the passage.
//!
//! Nothing here touches the network.

use crate::model::*;
use crate::refcite::TextLine;
use crate::Library;
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
#[cfg(feature = "pdf")]
use std::path::Path;
use std::sync::OnceLock;

#[path = "comments_pdf.rs"]
mod pdf;
#[path = "comments_locate.rs"]
mod locate;
pub use locate::{check_claim, parse_claimed, ClaimCheck, ClaimedPlace, LineKind, PdfLocator, PdfQuote, PdfQuoteStatus, PdfSpot};
#[cfg(test)]
#[path = "comments_tests.rs"]
mod tests;

macro_rules! re {
    ($p:expr) => {{
        static R: OnceLock<Regex> = OnceLock::new();
        R.get_or_init(|| Regex::new($p).unwrap())
    }};
}

/// What the person chose in the Export Comments sheet.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CommentsOptions {
    /// "Review comments" instead of "Comments on <title>", no authors or journal (a confidential
    /// manuscript).
    pub leave_out_title: bool,
    /// Highlights without a note too (compactly, one paragraph each).
    pub include_bare: bool,
    /// A heading for each colour ("Blue", "Yellow"), the highlights of that colour under it.
    pub group_by_colour: bool,
    /// US Letter (the US, Canada and a few more) rather than A4.
    pub letter: bool,
    /// Explanations (Explain in the reading view) too, each under its passage and marked as a
    /// language model's.
    #[uniffi(default = true)]
    pub include_explanations: bool,
}

impl Default for CommentsOptions {
    fn default() -> Self {
        CommentsOptions { leave_out_title: false, include_bare: true, group_by_colour: false, letter: false, include_explanations: true }
    }
}

/// The document made.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CommentsExport {
    pub markdown: String,
    pub pdf: Vec<u8>,
    /// A file name without its extension ("Comments on Spatial maps of …").
    pub file_name: String,
    /// Highlights (and marks) in the document.
    pub comments: u32,
    /// Those whose place in the PDF wasn't found (shown with their section only).
    pub not_located: u32,
}

// ---------------------------------------------------------------- matching text

/// Text folded for matching: lowercase letters and digits only (accents, ligatures and
/// superscript digits made plain), each char with where it came from.
struct Folded<T: Copy> {
    chars: Vec<char>,
    from: Vec<T>,
}

impl<T: Copy> Folded<T> {
    fn new() -> Self {
        Folded { chars: Vec::new(), from: Vec::new() }
    }

    fn push_str(&mut self, s: &str, at: T) {
        for c in s.chars() {
            self.push_char(c, at);
        }
    }

    fn push_char(&mut self, c: char, at: T) {
        let lig = match c {
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            'ﬅ' | 'ﬆ' => "st",
            'µ' => "μ",
            'ß' => "ss",
            _ => "",
        };
        if !lig.is_empty() {
            for l in lig.chars() {
                self.chars.push(l);
                self.from.push(at);
            }
            return;
        }
        let sup = "⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉";
        if let Some(i) = sup.chars().position(|s| s == c) {
            self.chars.push(char::from_digit((i % 10) as u32, 10).unwrap());
            self.from.push(at);
            return;
        }
        if !c.is_alphanumeric() {
            return;
        }
        let folded = if c.is_ascii() { c.to_ascii_lowercase().to_string() } else { crate::export::ascii_fold(&c.to_string()).to_lowercase() };
        for f in folded.chars().filter(|f| f.is_alphanumeric()) {
            self.chars.push(f);
            self.from.push(at);
        }
    }
}

fn fold(s: &str) -> Vec<char> {
    let mut f: Folded<()> = Folded::new();
    f.push_str(s, ());
    f.chars
}

fn find_all(hay: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    (0..=hay.len() - needle.len()).filter(|&i| hay[i] == needle[0] && hay[i..i + needle.len()] == *needle).collect()
}

/// Where a quote is in folded text: (start, end) indices of its first and last char. Tries the
/// passage with the words around it (`prefix`, `suffix`) first, to pick one of several
/// occurrences; then the passage alone, preferring an occurrence at or after `after` (the
/// highlights before it in reading order); then, for a passage that differs here and there (a
/// running head inside it, a symbol read differently), pieces of it: the first piece found gives
/// the start, the last the end.
fn find_quote(hay: &[char], quote: &str, prefix: &str, suffix: &str, after: usize) -> Option<(usize, usize)> {
    let q = fold(quote);
    if q.is_empty() {
        return None;
    }
    let p = fold(prefix);
    let s = fold(suffix);
    let p: Vec<char> = p[p.len().saturating_sub(24)..].to_vec();
    let s: Vec<char> = s[..s.len().min(24)].to_vec();
    let pick = |hits: Vec<usize>| -> Option<usize> { hits.iter().copied().find(|&h| h >= after).or_else(|| hits.first().copied()) };
    // with the words around it
    for (with_p, with_s) in [(true, true), (true, false), (false, true)] {
        if (with_p && p.len() < 6) || (with_s && s.len() < 6) {
            continue;
        }
        let mut n = Vec::new();
        if with_p {
            n.extend_from_slice(&p);
        }
        n.extend_from_slice(&q);
        if with_s {
            n.extend_from_slice(&s);
        }
        let hits = find_all(hay, &n);
        if hits.len() == 1 {
            let st = hits[0] + if with_p { p.len() } else { 0 };
            return Some((st, st + q.len() - 1));
        }
    }
    if let Some(h) = pick(find_all(hay, &q)) {
        return Some((h, h + q.len() - 1));
    }
    // pieces of it
    const PIECE: usize = 20;
    if q.len() < 2 * PIECE {
        // a short passage: its two halves
        if q.len() < 16 {
            return None;
        }
        let half = q.len() / 2;
        let a = pick(find_all(hay, &q[..half]));
        let b = find_all(hay, &q[half..]);
        return match a {
            Some(a) => Some((a, b.iter().copied().find(|&x| x >= a && x <= a + 2 * q.len()).map(|x| x + q.len() - half - 1).unwrap_or(a + half - 1))),
            None => pick(b).map(|b| (b.saturating_sub(half), b + q.len() - half - 1)),
        };
    }
    let offsets: Vec<usize> = (0..=(q.len() - PIECE) / PIECE).map(|k| k * PIECE).collect();
    let mut start: Option<usize> = None;
    for &o in &offsets {
        let hits = find_all(hay, &q[o..o + PIECE]);
        if let Some(h) = pick(hits) {
            start = Some(h.saturating_sub(o));
            break;
        }
    }
    let start = start?;
    // the end: the last piece found after the start, near it
    let limit = start + 2 * q.len() + 200;
    let mut end = None;
    let last = q.len() - PIECE;
    for o in std::iter::once(last).chain(offsets.iter().rev().copied()) {
        if let Some(h) = find_all(hay, &q[o..o + PIECE]).into_iter().find(|&h| h >= start && h < limit) {
            end = Some((h + PIECE - 1 + (q.len() - o - PIECE)).min(hay.len() - 1));
            break;
        }
    }
    Some((start, end.unwrap_or((start + q.len() - 1).min(hay.len() - 1))))
}

// ---------------------------------------------------------------- the PDF's pages and lines

/// A line of a page, as counted.
#[derive(Debug, Clone)]
struct Line {
    page: usize,
    text: String,
    top: f64,
    bottom: f64,
    /// 0 across the page (or a page in one column), 1 the left column, 2 the right
    col: u8,
    /// counted from the top of the page (of its column)
    count: u32,
    /// the manuscript's line number, when it has them
    number: Option<u32>,
}

impl Line {
    fn mid(&self) -> f64 {
        (self.top + self.bottom) / 2.0
    }
    fn h(&self) -> f64 {
        (self.bottom - self.top).max(1.0)
    }
}

/// The PDF's text: its lines, in reading order, with their numbers.
struct PdfText {
    lines: Vec<Line>,
    /// each page's printed number, when the PDF has them
    printed: HashMap<usize, String>,
    /// the PDF has line numbers in the margin
    numbered: bool,
    hay: Folded<usize>,
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Numbers mostly increasing down the page.
fn increasing(v: &[u32]) -> bool {
    if v.len() < 2 {
        return false;
    }
    let up = v.windows(2).filter(|w| w[1] > w[0]).count();
    up * 10 >= (v.len() - 1) * 8
}

/// A page number on a line of its own: "12", "Page 12", "12 of 30", "- 12 -", "p. 12".
fn page_number(t: &str) -> Option<i64> {
    re!(r"(?i)^(?:[-–—]\s*)?(?:page\s+|p\.\s*)?(\d{1,5})(?:\s*(?:of|/)\s*\d{1,5})?(?:\s*[-–—])?$")
        .captures(t.trim())
        .and_then(|c| c[1].parse().ok())
}

impl PdfText {
    fn new(all: &[TextLine]) -> PdfText {
        let mut by_page: BTreeMap<usize, Vec<&TextLine>> = BTreeMap::new();
        for l in all {
            if !l.text.trim().is_empty() {
                by_page.entry(l.page as usize).or_default().push(l);
            }
        }
        struct PageWork {
            lines: Vec<Line>,
            margin: Vec<(u32, f64, f64)>, // value, mid, height
            cands: Vec<(i64, usize)>,     // a page number and its line
        }
        let mut pages: BTreeMap<usize, PageWork> = BTreeMap::new();
        for (&pno, ls) in &by_page {
            let bare = |t: &str| re!(r"^\d{1,4}$").is_match(t.trim());
            let body: Vec<&&TextLine> = ls.iter().filter(|l| !bare(&l.text)).collect();
            let ml = median(body.iter().map(|l| l.left).collect());
            let mr = median(body.iter().map(|l| l.right).collect());
            // line numbers on lines of their own, left (or right) of the text
            let mut margin: Vec<(u32, f64, f64, usize)> = ls
                .iter()
                .enumerate()
                .filter(|(_, l)| bare(&l.text) && (l.right <= ml + 2.0 || l.left >= mr - 2.0))
                .map(|(i, l)| (l.text.trim().parse().unwrap_or(0), (l.top + l.bottom) / 2.0, (l.bottom - l.top).max(1.0), i))
                .collect();
            margin.sort_by(|a, b| a.1.total_cmp(&b.1));
            let mut strip_prefix = false;
            let values: Vec<u32> = margin.iter().map(|m| m.0).collect();
            if margin.len() < 5 || !increasing(&values) {
                margin.clear();
                // line numbers read as part of their lines ("12 The cells were …")
                let mut pre: Vec<(u32, f64, f64, usize)> = ls
                    .iter()
                    .enumerate()
                    .filter_map(|(i, l)| {
                        let c = re!(r"^(\d{1,4})\s+\S").captures(l.text.trim())?;
                        Some((c[1].parse().ok()?, (l.top + l.bottom) / 2.0, (l.bottom - l.top).max(1.0), i))
                    })
                    .collect();
                pre.sort_by(|a, b| a.1.total_cmp(&b.1));
                let v: Vec<u32> = pre.iter().map(|m| m.0).collect();
                let steps: Vec<f64> = v.windows(2).map(|w| w[1] as f64 - w[0] as f64).collect();
                if pre.len() >= 5 && pre.len() * 10 >= ls.len() * 4 && increasing(&v) && median(steps).abs() <= 5.0 {
                    margin = pre;
                    strip_prefix = true;
                }
            }
            let margin_lines: Vec<usize> = if strip_prefix { Vec::new() } else { margin.iter().map(|m| m.3).collect() };
            let prefixed: Vec<usize> = if strip_prefix { margin.iter().map(|m| m.3).collect() } else { Vec::new() };
            let mut lines: Vec<(Line, f64, f64)> = Vec::new();
            for (i, l) in ls.iter().enumerate() {
                if margin_lines.contains(&i) {
                    continue;
                }
                let mut text = l.text.trim().to_string();
                if prefixed.contains(&i) {
                    text = re!(r"^\d{1,4}\s+").replace(&text, "").to_string();
                }
                lines.push((Line { page: pno, text, top: l.top, bottom: l.bottom, col: 0, count: 0, number: None }, l.left, l.right));
            }
            // a page number: the top or bottom line, a number alone
            let mut cands = Vec::new();
            if !lines.is_empty() {
                // the lines of the top row and of the bottom row ("Singh et al.   Page 4")
                let top = lines.iter().map(|l| l.0.top).fold(f64::MAX, f64::min);
                let bottom = lines.iter().map(|l| l.0.bottom).fold(f64::MIN, f64::max);
                for (i, l) in lines.iter().enumerate() {
                    if (l.0.top - top).abs() <= 3.0 || (l.0.bottom - bottom).abs() <= 3.0 {
                        if let Some(n) = page_number(&l.0.text) {
                            cands.push((n, i));
                        }
                    }
                }
            }
            // columns
            let lefts: Vec<f64> = lines.iter().map(|l| l.1).collect();
            let rights: Vec<f64> = lines.iter().map(|l| l.2).collect();
            let min_l = lefts.iter().copied().fold(f64::MAX, f64::min);
            let max_r = rights.iter().copied().fold(f64::MIN, f64::max);
            let mid = (min_l + max_r) / 2.0;
            let in_left = lines.iter().filter(|l| l.2 < mid).count();
            let in_right = lines.iter().filter(|l| l.1 > mid).count();
            let two = in_left >= 5 && in_right >= 5 && in_left * 5 >= lines.len() && in_right * 5 >= lines.len();
            if two {
                for l in lines.iter_mut() {
                    l.0.col = if l.2 < mid { 1 } else if l.1 > mid { 2 } else { 0 };
                }
            }
            pages.insert(
                pno,
                PageWork { lines: lines.into_iter().map(|l| l.0).collect(), margin: margin.iter().map(|m| (m.0, m.1, m.2)).collect(), cands },
            );
        }

        // printed page numbers: one offset from the PDF's pages that most pages agree on
        let mut support: HashMap<i64, usize> = HashMap::new();
        for (&pno, w) in &pages {
            let mut seen = Vec::new();
            for &(n, _) in &w.cands {
                let off = n - (pno as i64 + 1);
                if !seen.contains(&off) {
                    seen.push(off);
                    *support.entry(off).or_default() += 1;
                }
            }
        }
        let n_pages = pages.len();
        let best = support.iter().max_by_key(|(o, s)| (**s, -(o.abs()))).map(|(o, s)| (*o, *s));
        let offset = best.filter(|&(_, s)| if n_pages <= 1 { s == 1 } else { s >= 2 && s * 10 >= n_pages * 4 }).map(|b| b.0);
        let mut printed = HashMap::new();
        if let Some(off) = offset {
            for (&pno, w) in pages.iter_mut() {
                let n = pno as i64 + 1 + off;
                if n >= 1 {
                    printed.insert(pno, n.to_string());
                }
                // the page number's line is not text
                let drop: Vec<usize> = w.cands.iter().filter(|c| c.0 == n).map(|c| c.1).collect();
                let mut i = 0;
                w.lines.retain(|_| {
                    let keep = !drop.contains(&i);
                    i += 1;
                    keep
                });
            }
        }

        // a manuscript with line numbers: on half its pages of text or more
        let texty: Vec<&PageWork> = pages.values().filter(|w| w.lines.len() >= 10).collect();
        let numbered = !texty.is_empty() && texty.iter().filter(|w| !w.margin.is_empty()).count() * 2 >= texty.len();

        // counting, numbering and reading order
        let mut out = Vec::new();
        for w in pages.values_mut() {
            let hs = median(w.lines.iter().map(|l| l.h()).collect());
            let first_col_top = w.lines.iter().filter(|l| l.col != 0).map(|l| l.top).fold(f64::MAX, f64::min);
            let rows = |ls: &[Line], col: u8, upto: f64| -> u32 {
                // the visual rows of this column (and of lines across it) whose middle is above `upto`
                let mut mids: Vec<f64> = ls.iter().filter(|l| l.col == 0 || l.col == col || col == 0).map(|l| l.mid()).filter(|m| *m < upto).collect();
                mids.sort_by(f64::total_cmp);
                let mut n = 0;
                let mut last = f64::MIN;
                for m in mids {
                    if m - last > 0.5 * hs {
                        n += 1;
                        last = m;
                    }
                }
                n
            };
            let snapshot = w.lines.clone();
            for l in w.lines.iter_mut() {
                l.count = rows(&snapshot, l.col, l.mid() + 0.5 * hs).max(1);
                if !w.margin.is_empty() {
                    let near = w.margin.iter().min_by(|a, b| (a.1 - l.mid()).abs().total_cmp(&(b.1 - l.mid()).abs())).unwrap();
                    if (near.1 - l.mid()).abs() <= 0.6 * l.h().max(near.2) {
                        l.number = Some(near.0);
                    } else if let Some(above) = w.margin.iter().filter(|m| m.1 < l.mid()).max_by(|a, b| a.1.total_cmp(&b.1)) {
                        // numbered every few lines: count on from the one above
                        let between = rows(&snapshot, l.col, l.mid() + 0.5 * hs) - rows(&snapshot, l.col, above.1 + 0.5 * hs);
                        l.number = Some(above.0 + between);
                    } else if let Some(below) = w.margin.iter().filter(|m| m.1 > l.mid()).min_by(|a, b| a.1.total_cmp(&b.1)) {
                        let between = rows(&snapshot, l.col, below.1 + 0.5 * hs) - rows(&snapshot, l.col, l.mid() + 0.5 * hs);
                        l.number = below.0.checked_sub(between);
                    }
                }
            }
            w.lines.sort_by(|a, b| {
                let g = |l: &Line| match l.col {
                    0 if l.top < first_col_top => 0,
                    0 => 3,
                    c => c,
                };
                (g(a), a.top).partial_cmp(&(g(b), b.top)).unwrap()
            });
            out.extend(w.lines.drain(..));
        }
        let mut hay = Folded::new();
        for (i, l) in out.iter().enumerate() {
            hay.push_str(&l.text, i);
        }
        PdfText { lines: out, printed, numbered, hay }
    }

    fn page_label(&self, page: usize) -> String {
        self.printed.get(&page).cloned().unwrap_or_else(|| (page + 1).to_string())
    }

    fn line_label(&self, l: &Line) -> String {
        match l.number {
            Some(n) if self.numbered => n.to_string(),
            _ => l.count.to_string(),
        }
    }

    /// "p. 21, l. 3–5", "p. 4, right column, l. 12", "p. 21, l. 30 – p. 22, l. 2".
    fn describe(&self, (s, e): (usize, usize)) -> String {
        self.describe_lines(&self.lines[self.hay.from[s]], &self.lines[self.hay.from[e.max(s)]])
    }

    /// `describe` for a passage from line `a` to line `b`.
    fn describe_lines(&self, a: &Line, b: &Line) -> String {
        let col = |l: &Line| match l.col {
            1 if !self.numbered => "left column, ",
            2 if !self.numbered => "right column, ",
            _ => "",
        };
        let la = self.line_label(a);
        let lb = self.line_label(b);
        if a.page == b.page && a.col == b.col {
            let lines = if la == lb { format!("l. {la}") } else { format!("l. {la}–{lb}") };
            format!("p. {}, {}{lines}", self.page_label(a.page), col(a))
        } else if a.page == b.page {
            format!("p. {}, {}l. {la} – {}l. {lb}", self.page_label(a.page), col(a), col(b))
        } else {
            format!("p. {}, {}l. {la} – p. {}, {}l. {lb}", self.page_label(a.page), col(a), self.page_label(b.page), col(b))
        }
    }

    fn how_to_read(&self) -> String {
        let page = if self.printed.is_empty() {
            "p. is the PDF's page (the PDF has no page numbers printed on its pages)"
        } else {
            "p. is the page number printed on the page"
        };
        let line = if self.numbered {
            "l. is the manuscript's line number (in the margin)"
        } else {
            "l. is the line on that page, counted from the top (blank lines not counted; on a page in two columns, from the top of the column)"
        };
        format!("{page}; {line}.")
    }
}

/// One page of a PDF's own text (see `pdf_pages`).
#[derive(Debug, Clone, PartialEq)]
pub struct PdfPage {
    /// the PDF's page, from 1
    pub pdf_page: usize,
    /// the page number printed on the page, when the PDF has them
    pub printed: Option<String>,
    /// its lines in reading order, with the manuscript's line number when it has them in the margin
    pub lines: Vec<(Option<u32>, String)>,
}

/// A PDF's text layer page by page, as Export Comments reads it (`lines`: PDFKit's or PDFium's):
/// each page's lines in reading order (by column), without the line of its printed page number or
/// the margin's line numbers, which are given apart. For an assistant to check the PDF itself
/// (lunta-mcp's read_paper with source "pdf"). Pages without text are left out.
pub fn pdf_pages(lines: &[TextLine]) -> Vec<PdfPage> {
    let t = PdfText::new(lines);
    let mut out: Vec<PdfPage> = Vec::new();
    for l in &t.lines {
        if out.last().map(|p| p.pdf_page != l.page + 1).unwrap_or(true) {
            out.push(PdfPage { pdf_page: l.page + 1, printed: t.printed.get(&l.page).cloned(), lines: Vec::new() });
        }
        out.last_mut().unwrap().lines.push((if t.numbered { l.number } else { None }, l.text.clone()));
    }
    out
}

// ---------------------------------------------------------------- the reading view

struct Caption {
    start: usize,
    end: usize,
    /// "Figure 2", "Table 1", "Extended Data Figure 3"; "" when the caption has no label
    label: String,
    text: Vec<u16>,
}

/// The reading view's text with its headings and captions (UTF-16 offsets, as highlights'
/// `position`s are).
struct Reading {
    hay: Folded<usize>,
    heads: Vec<(usize, String)>,
    captions: Vec<Caption>,
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn u16len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// "Figure 2", "Supplementary Figure S3", "Extended Data Fig. 4" → a label; "Table 1".
fn caption_label(t: &str) -> String {
    let Some(c) = re!(r"(?i)^\s*((?:supplementa(?:l|ry)|extended\s+data|supporting)\s+)?(fig(?:ure)?s?\.?|table)\s*(S?\d+[A-Za-z]?)\b")
        .captures(t)
    else {
        return String::new();
    };
    let kind = if c[2].to_lowercase().starts_with("tab") { "Table" } else { "Figure" };
    let pre = c.get(1).map(|m| one_line(m.as_str())).unwrap_or_default();
    let pre = if pre.is_empty() {
        String::new()
    } else {
        let mut p: Vec<char> = pre.to_lowercase().chars().collect();
        p[0] = p[0].to_ascii_uppercase();
        let p: String = p.into_iter().collect();
        format!("{} ", p.replace("data", "Data"))
    };
    let num = &c[3];
    // the number's own letter is a panel ("Figure 2c"): keep the number, the panel comes later
    let num = num.trim_end_matches(|ch: char| ch.is_ascii_alphabetic() && !num.starts_with(ch));
    format!("{pre}{kind} {}", num.to_uppercase())
}

/// The panels named in a legend: (where, "C" / "G/H" / "D–F") for each "(C)", "(G and H)",
/// "(D–F)", "(a, b)", Nature's "c," and Wiley's "d)".
fn panels(text: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for c in re!(r"\(\s*([A-Za-z](?:\s*(?:,|and|&|[-–—])\s*[A-Za-z])*)\s*\)").captures_iter(text) {
        let inner = &c[1];
        let letters: Vec<char> = if inner.contains(" and ") || inner.contains('&') {
            inner.split(|ch: char| ch == ',' || ch == '&').flat_map(|p| p.split(" and ")).filter_map(|p| p.trim().chars().next()).collect()
        } else {
            inner.chars().filter(|ch| ch.is_ascii_alphabetic()).collect()
        };
        // "(i)" alone is more likely a numbered item than a panel
        if letters.len() == 1 && matches!(letters[0], 'i' | 'v' | 'x') && !text.contains("(h)") {
            continue;
        }
        let s = if letters.len() == 2 && re!(r"[-–—]").is_match(inner) {
            format!("{}–{}", letters[0], letters[1])
        } else {
            letters.iter().map(|c| c.to_string()).collect::<Vec<_>>().join("/")
        };
        out.push((c.get(0).unwrap().start(), s));
    }
    // Nature: "a, Schematic …; b–d, UMAPs …"; Wiley: "a) Viability …"
    for re in [re!(r"(?:^|[.;:|]\s+)([a-z])(?:\s*([,–-]|and)\s*([a-z]))?,\s+[A-Z(]"), re!(r"(?:^|[.;:]\s+)([a-zA-Z])(?:\s*([,–-])\s*([a-zA-Z]))?\)\s+\S")] {
        for c in re.captures_iter(text) {
            let s = match (c.get(2), c.get(3)) {
                (Some(sep), Some(b)) if sep.as_str() != "," && sep.as_str() != "and" => format!("{}–{}", &c[1], b.as_str()),
                (Some(_), Some(b)) => format!("{}/{}", &c[1], b.as_str()),
                _ => c[1].to_string(),
            };
            out.push((c.get(1).unwrap().start(), s));
        }
    }
    out.sort_by_key(|p| p.0);
    out
}

/// The panel a passage in a legend is about: the last one named at or before its start ("C"),
/// and when the passage runs on into the next panels, up to the last of them ("C–D").
/// `text` the legend up to the passage's end, `start` where the passage starts in it.
fn panel(text: &str, start: usize) -> Option<String> {
    let all = panels(text);
    let first = all.iter().rev().find(|p| p.0 <= start).map(|p| p.1.clone());
    let last = all.iter().rev().find(|p| p.0 > start).map(|p| p.1.clone());
    match (first, last) {
        (Some(f), Some(l)) => {
            let a = f.split(['/', '–']).next().unwrap_or(&f).to_string();
            let b = l.rsplit(['/', '–']).next().unwrap_or(&l).to_string();
            Some(format!("{a}–{b}"))
        }
        (f, l) => f.or(l),
    }
}

impl Reading {
    fn new(xhtml: &str) -> Reading {
        let text = crate::highlight::dom_text(xhtml);
        let mut hay = Folded::new();
        let mut at = 0usize;
        for c in text.chars() {
            hay.push_char(c, at);
            at += c.len_utf16();
        }
        let offset = |byte: usize| u16len(&crate::highlight::dom_text(&xhtml[..byte]));
        let heads = re!(r"(?is)<h([1-3])\b[^>]*>(.*?)</h[1-3]>")
            .captures_iter(xhtml)
            .filter_map(|c| {
                // a run-in heading's dash or colon ("Cell culture—", "Statistics.") left out
                let t = one_line(&crate::highlight::dom_text(&format!("<body>{}</body>", &c[2])));
                let t = t.trim_end_matches(['—', '–', '-', ':', '.', ' ']).to_string();
                (!t.is_empty() && t.chars().count() <= 160).then(|| (offset(c.get(0).unwrap().start()), t))
            })
            .collect();
        let captions = re!(r#"(?is)<(figcaption)\b[^>]*>(.*?)</figcaption>|<(p)\s+class="caption"[^>]*>(.*?)</p>"#)
            .captures_iter(xhtml)
            .map(|c| {
                let inner = c.get(2).or(c.get(4)).unwrap();
                let text = crate::highlight::dom_text(&format!("<body>{}</body>", inner.as_str()));
                let start = offset(inner.start());
                Caption { start, end: start + u16len(&text), label: caption_label(&text), text: text.encode_utf16().collect() }
            })
            .collect();
        Reading { hay, heads, captions }
    }

    /// The passage's UTF-16 range in the reading view.
    fn find(&self, a: &Annotation, after: usize) -> Option<(usize, usize)> {
        let after_i = self.hay.from.partition_point(|&o| o < after);
        let (s, e) = find_quote(&self.hay.chars, &a.quote, &a.prefix, &a.suffix, after_i)?;
        Some((self.hay.from[s], self.hay.from[e] + 1))
    }

    fn section(&self, at: usize, title: &[char]) -> String {
        self.heads.iter().rev().find(|h| h.0 <= at && fold(&h.1) != title).map(|h| h.1.clone()).unwrap_or_default()
    }

    /// "Figure 2C (legend)" for a passage in a legend.
    fn figure(&self, start: usize, end: usize) -> Option<String> {
        let c = self.captions.iter().find(|c| c.start <= start && start < c.end.max(c.start + 1))?;
        let upto = (end.max(start) - c.start).min(c.text.len());
        let before = String::from_utf16_lossy(&c.text[..upto]);
        let at = String::from_utf16_lossy(&c.text[..(start - c.start).min(upto)]).len();
        let label = if c.label.is_empty() { "Figure".to_string() } else { c.label.clone() };
        let what = if label.starts_with("Table") { "caption" } else { "legend" };
        // the panel: after the label ("Figure 2. …" doesn't make "2" a panel)
        let p = panel(&before, at).filter(|_| label.starts_with("Figure") || label.contains("Figure"));
        Some(match p {
            Some(p) if p.contains('/') || p.contains('–') => format!("{label}{} ({what})", p.split('/').collect::<Vec<_>>().join("/")),
            Some(p) => format!("{label}{p} ({what})"),
            None => format!("{label} ({what})"),
        })
    }
}

// ---------------------------------------------------------------- the document

/// What a document is made of; written as Markdown and as PDF.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Block {
    Title(String),
    /// authors, journal: small, under the title
    Byline(String),
    /// "How to read the locations: …"
    Small(String),
    Heading(String),
    /// the bold line saying where a passage is
    Location(String),
    Quote(String),
    Para(String),
    /// a highlight without a note: its location and the passage, in one paragraph
    Compact(String, String),
}

struct Entry {
    color: String,
    location: String,
    quote: String,
    note: String,
    /// a figure mark (no passage)
    mark: bool,
    /// an explanation: the model that wrote it
    by: Option<String>,
}

fn long_date(iso: &str) -> String {
    const M: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let p: Vec<&str> = iso.split('-').collect();
    match (p.first(), p.get(1).and_then(|m| m.parse::<usize>().ok()), p.get(2).and_then(|d| d.parse::<u32>().ok())) {
        (Some(y), Some(m), Some(d)) if (1..=12).contains(&m) => format!("{d} {} {y}", M[m - 1]),
        _ => iso.to_string(),
    }
}

/// Where in the figure a mark is: "upper left", "centre", "lower right".
fn region_words(r: &FigureRegion) -> String {
    let cx = r.x + r.w / 2.0;
    let cy = r.y + r.h / 2.0;
    if r.w >= 0.8 && r.h >= 0.8 {
        return "most of the figure".into();
    }
    let v = if cy < 0.34 { "upper" } else if cy > 0.66 { "lower" } else { "" };
    let h = if cx < 0.34 { "left" } else if cx > 0.66 { "right" } else { "" };
    match (v, h) {
        ("", "") => "centre".into(),
        ("", h) => format!("{h} side"),
        (v, "") => format!("{v} middle"),
        (v, h) => format!("{v} {h}"),
    }
}

fn colour_name(c: &str) -> String {
    let c = c.trim();
    if c.is_empty() {
        return "Yellow".into();
    }
    let mut ch: Vec<char> = c.chars().collect();
    ch[0] = ch[0].to_ascii_uppercase();
    ch.into_iter().collect()
}

/// The "colour" explanations are grouped under.
const EXPLANATIONS: &str = "explanations";

fn colour_rank(c: &str) -> usize {
    ["yellow", "green", "blue", "pink", EXPLANATIONS].iter().position(|x| x.eq_ignore_ascii_case(c.trim())).unwrap_or(9)
}

/// The document's blocks, and (comments, not located).
pub(crate) fn blocks(
    meta: &PaperMeta,
    annotations: &[Annotation],
    xhtml: Option<&str>,
    lines: &[TextLine],
    opts: &CommentsOptions,
    date: &str,
) -> (Vec<Block>, u32, u32) {
    let reading = xhtml.map(Reading::new);
    let pdf = (!lines.is_empty()).then(|| PdfText::new(lines)).filter(|p| !p.lines.is_empty());
    let title_f = fold(&meta.title);

    let mut out = Vec::new();
    if opts.leave_out_title {
        out.push(Block::Title("Review comments".into()));
    } else {
        out.push(Block::Title(format!("Comments on {}", one_line(if meta.title.trim().is_empty() { "the paper" } else { &meta.title }))));
        let authors = match meta.authors.len() {
            0 => String::new(),
            1..=6 => meta.authors.join(", "),
            _ => format!("{}, … {}", meta.authors[..3].join(", "), meta.authors[meta.authors.len() - 1]),
        };
        let mut src: Vec<String> = Vec::new();
        if !meta.journal.trim().is_empty() {
            src.push(one_line(&meta.journal));
        }
        if !meta.year().is_empty() {
            src.push(meta.year());
        }
        if !meta.doi.trim().is_empty() {
            src.push(format!("doi:{}", meta.doi.trim()));
        }
        for b in [authors, src.join(" · ")] {
            if !b.is_empty() {
                out.push(Block::Byline(b));
            }
        }
    }
    out.push(Block::Byline(long_date(date)));
    out.push(Block::Small(match &pdf {
        Some(p) => format!("How to read the locations: {}", p.how_to_read()),
        None => "How to read the locations: the paper has no PDF here, so passages are placed by section only.".into(),
    }));

    // notes on the whole paper
    let (paper_notes, rest): (Vec<&Annotation>, Vec<&Annotation>) =
        annotations.iter().partition(|a| !crate::figmark::is_mark(a) && a.quote.trim().is_empty());
    let mut paper_notes: Vec<&&Annotation> = paper_notes.iter().filter(|a| !a.note.trim().is_empty()).collect();
    paper_notes.sort_by_key(|a| a.created);
    if !paper_notes.is_empty() {
        out.push(Block::Heading("Summary".into()));
        for n in paper_notes {
            for para in n.note.trim().split("\n\n") {
                out.push(Block::Para(para.trim().to_string()));
            }
        }
    }

    // reading order: where each is in the reading view (marks: where their figure is)
    let mut placed: Vec<(usize, usize, Option<(usize, usize)>, &Annotation)> = Vec::new(); // (order, tie, reading range, a)
    let mut after = 0;
    let mut sorted: Vec<&Annotation> = rest.clone();
    sorted.sort_by_key(|a| {
        let p: usize = if let Some(r) = crate::figmark::region_of(a) {
            r.start as usize
        } else if a.location.starts_with("epub") {
            a.position.trim().parse().unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
        (p, a.created)
    });
    for (i, a) in sorted.iter().enumerate() {
        let range = match (&reading, crate::figmark::region_of(a)) {
            (Some(_), Some(r)) => Some((r.start as usize, r.start as usize)),
            (Some(rd), None) => rd.find(a, after),
            _ => None,
        };
        if let Some(r) = range {
            after = r.0;
        }
        placed.push((range.map(|r| r.0).unwrap_or(usize::MAX), i, range, a));
    }
    placed.sort_by_key(|p| (p.0, p.1));

    // where each is in the PDF, in that order
    let mut entries: Vec<Entry> = Vec::new();
    let mut not_located = 0u32;
    let mut pdf_after = 0usize;
    let mut pdf_pos: Vec<usize> = Vec::new();
    for (_, _, range, a) in &placed {
        let mark = crate::figmark::region_of(a);
        let section = match (&reading, range) {
            (Some(rd), Some(r)) => rd.section(r.0, &title_f),
            _ => String::new(),
        };
        if let Some(r) = mark {
            let label = if r.figure.trim().is_empty() { "Figure".to_string() } else { one_line(&r.figure) };
            let mut loc = format!("{label}, marked region ({})", region_words(&r));
            // the page of its legend
            let cap = a.suffix.trim().trim_end_matches('…').trim();
            if let Some(p) = &pdf {
                if fold(cap).len() >= 12 {
                    if let Some((s, _)) = find_quote(&p.hay.chars, cap, "", "", 0) {
                        loc += &format!(" · legend on p. {}", p.page_label(p.lines[p.hay.from[s]].page));
                    }
                }
            }
            pdf_pos.push(usize::MAX);
            entries.push(Entry { color: a.color.clone(), location: loc, quote: String::new(), note: a.note.trim().to_string(), mark: true, by: None });
            continue;
        }
        let figure = match (&reading, range) {
            (Some(rd), Some(r)) => rd.figure(r.0, r.1),
            _ => None,
        };
        let found = pdf.as_ref().and_then(|p| find_quote(&p.hay.chars, &a.quote, &a.prefix, &a.suffix, pdf_after).map(|r| (p, r)));
        let at = match found {
            Some((p, r)) => {
                pdf_after = r.0;
                pdf_pos.push(r.0);
                Some(p.describe(r))
            }
            None => {
                pdf_pos.push(usize::MAX);
                if pdf.is_some() {
                    not_located += 1;
                }
                None
            }
        };
        let location = match (figure, at, section.is_empty()) {
            (Some(f), Some(at), _) => format!("{f} · {at}"),
            (Some(f), None, _) if pdf.is_some() => format!("{f} · location in the PDF not found"),
            (Some(f), None, _) => f,
            (None, Some(at), false) => format!("{at} · {section}"),
            (None, Some(at), true) => at,
            (None, None, false) if pdf.is_some() => format!("{section} · location in the PDF not found"),
            (None, None, false) => section,
            (None, None, true) if pdf.is_some() => "Location in the PDF not found".into(),
            (None, None, true) => String::new(),
        };
        let by = (a.kind == AnnotationKind::Explanation).then(|| one_line(&a.color));
        // (grouped by colour, explanations come under their own heading)
        let color = if by.is_some() { EXPLANATIONS.to_string() } else { a.color.clone() };
        entries.push(Entry { color, location, quote: one_line(&a.quote), note: a.note.trim().to_string(), mark: false, by });
    }
    // no reading view: the PDF's order
    if reading.is_none() {
        let mut idx: Vec<usize> = (0..entries.len()).collect();
        idx.sort_by_key(|&i| (pdf_pos[i], i));
        let mut e2: Vec<Option<Entry>> = entries.into_iter().map(Some).collect();
        entries = idx.into_iter().map(|i| e2[i].take().unwrap()).collect();
    }
    let entries: Vec<Entry> = entries.into_iter().filter(|e| opts.include_bare || !e.note.is_empty()).collect();
    let count = entries.len() as u32;

    let emit = |out: &mut Vec<Block>, e: &Entry| {
        if e.mark {
            out.push(Block::Location(e.location.clone()));
            for para in e.note.split("\n\n").filter(|p| !p.trim().is_empty()) {
                out.push(Block::Para(para.trim().to_string()));
            }
        } else if e.note.is_empty() {
            out.push(Block::Compact(e.location.clone(), e.quote.clone()));
        } else {
            if !e.location.is_empty() {
                out.push(Block::Location(e.location.clone()));
            }
            out.push(Block::Quote(e.quote.clone()));
            if let Some(by) = &e.by {
                let who = if by.is_empty() { "a language model".to_string() } else { format!("{by}, a language model") };
                out.push(Block::Para(format!("Explanation written by {who}:")));
            }
            for para in e.note.split("\n\n").filter(|p| !p.trim().is_empty()) {
                out.push(Block::Para(para.trim().to_string()));
            }
        }
    };
    if opts.group_by_colour {
        let mut colours: Vec<String> = Vec::new();
        for e in &entries {
            let c = e.color.trim().to_lowercase();
            if !colours.contains(&c) {
                colours.push(c);
            }
        }
        colours.sort_by_key(|c| colour_rank(c));
        for c in colours {
            out.push(Block::Heading(colour_name(&c)));
            for e in entries.iter().filter(|e| e.color.trim().to_lowercase() == c) {
                emit(&mut out, e);
            }
        }
    } else if !entries.is_empty() {
        out.push(Block::Heading("Comments".into()));
        for e in &entries {
            emit(&mut out, e);
        }
    }
    if count == 0 && !out.iter().any(|b| matches!(b, Block::Heading(_))) {
        out.push(Block::Para("No highlights or notes yet.".into()));
    }
    (out, count, not_located)
}

/// Escapes what Markdown would read as formatting.
fn md(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '[' | ']' | '<' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub(crate) fn markdown(blocks: &[Block]) -> String {
    let mut s = String::new();
    for b in blocks {
        match b {
            Block::Title(t) => s += &format!("# {}\n\n", md(t)),
            Block::Byline(t) => s += &format!("{}  \n", md(t)),
            Block::Small(t) => s += &format!("\n*{}*\n\n", md(t)),
            Block::Heading(t) => s += &format!("## {}\n\n", md(t)),
            Block::Location(t) => s += &format!("**{}**\n\n", md(t)),
            Block::Quote(t) => s += &format!("> {}\n\n", md(t)),
            // a note is the person's own text: kept as written (their Markdown too)
            Block::Para(t) => s += &format!("{}\n\n", t.trim()),
            Block::Compact(l, q) if l.is_empty() => s += &format!("“{}”\n\n", md(q)),
            Block::Compact(l, q) => s += &format!("**{}:** “{}”\n\n", md(l), md(q)),
        }
    }
    s.trim_end().to_string() + "\n"
}

fn file_name(meta: &PaperMeta, opts: &CommentsOptions) -> String {
    if opts.leave_out_title || meta.title.trim().is_empty() {
        return "Review comments".into();
    }
    let t = one_line(&meta.title);
    let mut short: String = t.chars().take(70).collect();
    if t.chars().count() > 70 {
        if let Some(i) = short.rfind(' ') {
            short.truncate(i);
        }
    }
    let clean: String = short.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { ' ' } else { c }).collect();
    format!("Comments on {}", one_line(&clean).trim_end_matches(['.', ',', ';', ' ']))
}

/// The comments document for these highlights: `lines` the PDF's lines (none: no PDF),
/// `xhtml` the reading view (combined), `date` "YYYY-MM-DD".
pub fn comments_document(
    meta: &PaperMeta,
    annotations: &[Annotation],
    xhtml: Option<&str>,
    lines: &[TextLine],
    opts: &CommentsOptions,
    date: &str,
) -> CommentsExport {
    let (bs, comments, not_located) = blocks(meta, annotations, xhtml, lines, opts, date);
    let title = match bs.first() {
        Some(Block::Title(t)) => t.clone(),
        _ => "Comments".into(),
    };
    CommentsExport {
        markdown: markdown(&bs),
        pdf: pdf::render(&bs, &title, opts.letter),
        file_name: file_name(meta, opts),
        comments,
        not_located,
    }
}

#[uniffi::export]
impl Library {
    /// **Export Comments…**: the paper's highlights and notes as a document (Markdown and PDF)
    /// with where each is (see the module's comment). `pdf_lines`: the PDF's lines as the app
    /// reads them (PDFKit); empty to have them read here (PDFium, where the core has it) or for a
    /// paper without a PDF. Offline.
    pub fn export_comments(&self, paper: String, options: CommentsOptions, pdf_lines: Vec<TextLine>) -> Result<CommentsExport> {
        let p = self.paper(paper.clone()).ok_or(CoreError::NotFound(paper.clone()))?;
        // (explanations, a model's rather than the reader's, only when asked for: marked as such)
        let annotations: Vec<Annotation> = self
            .annotations(paper.clone())
            .into_iter()
            .filter(|a| options.include_explanations || a.kind != AnnotationKind::Explanation)
            .collect();
        let xhtml = if self.file_path(paper.clone(), FileKind::Epub).is_some() {
            self.open_epub(paper.clone()).ok().and_then(|b| std::fs::read_to_string(&b.combined).ok())
        } else {
            None
        };
        #[allow(unused_mut)]
        let mut lines = pdf_lines;
        #[cfg(feature = "pdf")]
        if lines.is_empty() {
            if let Some(f) = self.file_path(paper.clone(), FileKind::Pdf) {
                lines = cached_pdf_lines(&paper, Path::new(&f));
            }
        }
        Ok(comments_document(&p.meta, &annotations, xhtml.as_deref(), &lines, &options, &crate::webmeta::today()))
    }
}

/// The PDF's lines read with PDFium, kept for the paper last asked about (the sheet asks again
/// with each option changed).
#[cfg(feature = "pdf")]
fn cached_pdf_lines(paper: &str, file: &Path) -> Vec<TextLine> {
    static LAST: std::sync::Mutex<Option<(String, u64, Vec<TextLine>)>> = std::sync::Mutex::new(None);
    let len = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    if let Some((p, l, lines)) = LAST.lock().unwrap().as_ref() {
        if p == paper && *l == len {
            return lines.clone();
        }
    }
    let lines = std::fs::read(file).ok().and_then(|d| crate::convert::pdf::text_lines(&d).ok()).map(|l| l.0).unwrap_or_default();
    *LAST.lock().unwrap() = Some((paper.to_string(), len, lines.clone()));
    lines
}
