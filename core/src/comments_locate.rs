//! **Where a quotation is in a typeset PDF**, by page and line as Export Comments counts them
//! (`PdfText`): the page printed on it (else the PDF's), and the manuscript's own line number in
//! the margin (else the line counted from the top of the page or column). For an agent checking
//! a response letter's "page 12, line 4" against the final PDF (lunta-mcp's verify_quotes with
//! locate "pdf"), and later the apps.
//!
//! A quotation is *exact* when its letters and digits are in the PDF in order (spacing, line
//! breaks, hyphens at a line's end, punctuation, case, accents and ligatures aside), once;
//! *ambiguous* when they are there more than once (every place a candidate); *near* when the PDF
//! nearly says it (`evidence::quotes`: at least 75% of its words line up); else *missing*.
//! Contiguous quotations; one with "…" is matched by its pieces and then reads as near or exact
//! from `evidence::quotes`.

use super::*;
use crate::evidence::quotes::{self, QuoteStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfQuoteStatus {
    Exact,
    Near,
    Ambiguous,
    Missing,
}

impl PdfQuoteStatus {
    pub fn key(self) -> &'static str {
        match self {
            PdfQuoteStatus::Exact => "exact",
            PdfQuoteStatus::Near => "near",
            PdfQuoteStatus::Ambiguous => "ambiguous",
            PdfQuoteStatus::Missing => "missing",
        }
    }
}

/// Whose line numbers a place has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// The manuscript's own, in its margin.
    Printed,
    /// Counted from the top of the page (of the column, on a page in two columns).
    Counted,
}

impl LineKind {
    pub fn key(self) -> &'static str {
        match self {
            LineKind::Printed => "printed",
            LineKind::Counted => "counted",
        }
    }
}

/// One place in the PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfSpot {
    /// "p. 12, l. 4–6", "p. 4, right column, l. 12", "p. 12, l. 30 – p. 13, l. 2".
    pub label: String,
    /// The PDF's own pages, from 1.
    pub pdf_page: usize,
    pub pdf_page_end: usize,
    /// The pages printed on them when the PDF has them, else the PDF's (as text: "iv" stays "iv").
    pub page: String,
    pub page_end: String,
    pub page_printed: bool,
    /// The lines, by `line_kind`.
    pub line: u32,
    pub line_end: u32,
    pub line_kind: LineKind,
    /// The lines counted from the top of the page (or column), whatever the PDF has.
    pub counted_line: u32,
    pub counted_line_end: u32,
    /// 0 across the page, 1 the left column, 2 the right.
    pub column: u8,
    /// The PDF's lines there, as one text.
    pub text: String,
}

/// A quotation looked for in a PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfQuote {
    pub status: PdfQuoteStatus,
    /// Exact or near: the one place. Ambiguous: the candidates (up to `MAX_CANDIDATES`).
    pub spots: Vec<PdfSpot>,
    /// How many times it is there (ambiguous: also past the candidates shown).
    pub occurrences: usize,
    /// Near: the PDF's own words, how much lines up (0–1) and what differs.
    pub actual: String,
    pub similarity: f64,
    pub differences: String,
}

pub const MAX_CANDIDATES: usize = 10;

/// A PDF's text made ready to look quotations up in, once for many quotations.
pub struct PdfLocator {
    t: PdfText,
    /// The lines joined (a word broken at a line's end made whole), for near matches.
    joined: String,
    /// Where each line starts in `joined`, in characters.
    starts: Vec<usize>,
}

impl PdfLocator {
    pub fn new(lines: &[TextLine]) -> PdfLocator {
        let t = PdfText::new(lines);
        let mut joined = String::new();
        let mut starts = Vec::with_capacity(t.lines.len());
        let mut n = 0usize;
        for l in &t.lines {
            let text = l.text.trim();
            let broken = joined.ends_with('-') && text.chars().next().is_some_and(|c| c.is_lowercase());
            if broken {
                joined.pop();
                n -= 1;
            } else if !joined.is_empty() {
                joined.push(' ');
                n += 1;
            }
            starts.push(n);
            joined.push_str(text);
            n += text.chars().count();
        }
        PdfLocator { t, joined, starts }
    }

    /// The PDF has no text (a scanned PDF).
    pub fn is_empty(&self) -> bool {
        self.t.lines.is_empty()
    }

    /// The PDF has page numbers printed on its pages.
    pub fn pages_printed(&self) -> bool {
        !self.t.printed.is_empty()
    }

    /// The PDF has line numbers in its margin.
    pub fn lines_printed(&self) -> bool {
        self.t.numbered
    }

    /// How to read the places: what "p." and "l." count.
    pub fn how_to_read(&self) -> String {
        self.t.how_to_read()
    }

    pub fn locate(&self, quote: &str) -> PdfQuote {
        let mut out = PdfQuote { status: PdfQuoteStatus::Missing, spots: vec![], occurrences: 0, actual: String::new(), similarity: 0.0, differences: String::new() };
        let q = fold(quote);
        if q.is_empty() || self.is_empty() {
            return out;
        }
        let hits = find_all(&self.t.hay.chars, &q);
        if !hits.is_empty() {
            out.occurrences = hits.len();
            out.status = if hits.len() == 1 { PdfQuoteStatus::Exact } else { PdfQuoteStatus::Ambiguous };
            out.spots = hits.iter().take(MAX_CANDIDATES).map(|&h| self.spot(self.t.hay.from[h], self.t.hay.from[h + q.len() - 1])).collect();
            out.similarity = 1.0;
            return out;
        }
        let m = quotes::find_quote(quote, &self.joined);
        if m.status == QuoteStatus::NotFound {
            return out;
        }
        let line_at = |c: usize| self.starts.partition_point(|&s| s <= c).saturating_sub(1);
        out.spots = vec![self.spot(line_at(m.start), line_at(m.end.saturating_sub(1).max(m.start)))];
        out.occurrences = 1;
        out.similarity = m.similarity;
        if m.status == QuoteStatus::Exact {
            out.status = PdfQuoteStatus::Exact;
        } else {
            out.status = PdfQuoteStatus::Near;
            out.actual = m.actual;
            out.differences = m.differences;
        }
        out
    }

    /// The place from line `a` to line `b` (indices of `t.lines`).
    fn spot(&self, a: usize, b: usize) -> PdfSpot {
        let (la, lb) = (&self.t.lines[a], &self.t.lines[b.max(a)]);
        let printed_line = |l: &Line| if self.t.numbered { l.number } else { None };
        let kind = if printed_line(la).is_some() && printed_line(lb).is_some() { LineKind::Printed } else { LineKind::Counted };
        let num = |l: &Line| match kind {
            LineKind::Printed => printed_line(l).unwrap_or(l.count),
            LineKind::Counted => l.count,
        };
        PdfSpot {
            label: self.t.describe_lines(la, lb),
            pdf_page: la.page + 1,
            pdf_page_end: lb.page + 1,
            page: self.t.page_label(la.page),
            page_end: self.t.page_label(lb.page),
            page_printed: self.t.printed.contains_key(&la.page),
            line: num(la),
            line_end: num(lb),
            line_kind: kind,
            counted_line: la.count,
            counted_line_end: lb.count,
            column: la.col,
            text: self.t.lines[a..=b.max(a)].iter().map(|l| l.text.trim()).collect::<Vec<_>>().join(" "),
        }
    }
}

// ---------------------------------------------------------------- a stated place, checked

/// A place as a response letter states it: "page 12, line 4", "p. 12, ll. 4–6", "lines 120-124".
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ClaimedPlace {
    pub pages: Option<(i64, i64)>,
    pub lines: Option<(i64, i64)>,
}

fn range(c: &regex::Captures) -> Option<(i64, i64)> {
    let a: i64 = c.get(1)?.as_str().parse().ok()?;
    let b: i64 = c.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(a);
    Some((a.min(b), a.max(b)))
}

pub fn parse_claimed(s: &str) -> ClaimedPlace {
    let low = s.to_lowercase();
    let to = r"(?:\s*(?:-|–|—|to)\s*(\d+))?";
    static PAGE: OnceLock<Regex> = OnceLock::new();
    static LINE: OnceLock<Regex> = OnceLock::new();
    let page = PAGE.get_or_init(|| Regex::new(&format!(r"(?:\bpages?|\bpp?\.?)\s*(\d+){to}")).unwrap());
    let line = LINE.get_or_init(|| Regex::new(&format!(r"(?:\blines?|\bll?\.?)\s*(\d+){to}")).unwrap());
    ClaimedPlace { pages: page.captures(&low).and_then(|c| range(&c)), lines: line.captures(&low).and_then(|c| range(&c)) }
}

/// How a stated place compares with where the quotation is.
#[derive(Clone, Debug, PartialEq)]
pub struct ClaimCheck {
    /// "matches", "pdf_page" (it is the PDF's page count, not the number printed on the page),
    /// "differs" or "not_given".
    pub page: &'static str,
    /// "matches", "close" (within 2 lines), "counted" (the lines counted on the page, though the
    /// manuscript has numbers in its margin), "differs" or "not_given".
    pub line: &'static str,
    /// "correct", "close", "other_numbering" (right place, counted another way), "wrong",
    /// "no_place_given" (nothing read as a page or line) or "not_found" (the quotation isn't there).
    pub verdict: &'static str,
    /// The candidate it was compared with (for an ambiguous quotation: the best fitting).
    pub spot: Option<usize>,
}

fn overlaps(a: (i64, i64), b: (i64, i64)) -> bool {
    a.0 <= b.1 && b.0 <= a.1
}

fn gap(a: (i64, i64), b: (i64, i64)) -> i64 {
    if overlaps(a, b) { 0 } else { (a.0 - b.1).max(b.0 - a.1) }
}

fn check_spot(s: &PdfSpot, c: &ClaimedPlace) -> (&'static str, &'static str) {
    let page = match c.pages {
        None => "not_given",
        Some(p) => {
            let printed = match (s.page.parse::<i64>(), s.page_end.parse::<i64>()) {
                (Ok(a), Ok(b)) => Some((a, b)),
                _ => None,
            };
            let pdf = (s.pdf_page as i64, s.pdf_page_end as i64);
            if printed.is_some_and(|r| overlaps(p, r)) {
                "matches"
            } else if s.page_printed && overlaps(p, pdf) {
                "pdf_page"
            } else {
                "differs"
            }
        }
    };
    // lines on the stated page: a passage over two pages runs from its line to the page's end,
    // then from the next page's top
    let lines_of = |a: u32, b: u32| -> (i64, i64) {
        if s.pdf_page == s.pdf_page_end {
            (a as i64, b as i64)
        } else {
            match c.pages {
                Some(p) if p.0 > s.page.parse::<i64>().unwrap_or(s.pdf_page as i64) => (1, b as i64),
                _ => (a as i64, i64::MAX),
            }
        }
    };
    let line = match c.lines {
        None => "not_given",
        Some(l) => {
            let r = lines_of(s.line, s.line_end);
            if overlaps(l, r) {
                "matches"
            } else if s.line_kind == LineKind::Printed && overlaps(l, lines_of(s.counted_line, s.counted_line_end)) {
                "counted"
            } else if gap(l, r) <= 2 {
                "close"
            } else {
                "differs"
            }
        }
    };
    (page, line)
}

fn verdict(page: &str, line: &str) -> &'static str {
    match (page, line) {
        ("not_given", "not_given") => "no_place_given",
        ("differs", _) | (_, "differs") => "wrong",
        ("pdf_page", _) | (_, "counted") => "other_numbering",
        (_, "close") => "close",
        _ => "correct",
    }
}

/// A stated place ("page 12, line 4") against where the quotation is.
pub fn check_claim(q: &PdfQuote, claimed: &str) -> ClaimCheck {
    let c = parse_claimed(claimed);
    if q.spots.is_empty() {
        let none = c.pages.is_none() && c.lines.is_none();
        return ClaimCheck { page: "not_given", line: "not_given", verdict: if none { "no_place_given" } else { "not_found" }, spot: None };
    }
    let rank = |v: &str| ["correct", "close", "other_numbering", "wrong", "no_place_given"].iter().position(|x| *x == v).unwrap_or(9);
    q.spots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (page, line) = check_spot(s, &c);
            ClaimCheck { page, line, verdict: verdict(page, line), spot: Some(i) }
        })
        .min_by_key(|c| rank(c.verdict))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tl(page: u32, text: &str, left: f64, top: f64) -> TextLine {
        TextLine { page, text: text.into(), left, top, right: left + 4.8 * text.chars().count() as f64, bottom: top + 10.0 }
    }

    /// A page of 30 lines (`lines` put in at their rows, filler elsewhere), with margin numbers
    /// from `numbers` and the page number `printed` at its foot.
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
        // centred at the foot (one in the right margin would read as a margin line number)
        if let Some(n) = printed {
            out.push(tl(p, n, 200.0, 760.0));
        }
        out
    }

    /// A revised manuscript: printed pages 12–14, line numbers running on through it.
    fn manuscript() -> PdfLocator {
        let mut l = page(0, &[(3, "We now report the sex of every animal in"), (4, "the Methods and in each figure legend.")], Some(1), Some("12"));
        l.extend(page(1, &[(10, "Blinding was maintained throughout the progres-"), (11, "sion scoring by two raters."), (20, "Data are shown as mean and SEM.")], Some(31), Some("13")));
        l.extend(page(2, &[(5, "Data are shown as mean and SEM.")], Some(61), Some("14")));
        PdfLocator::new(&l)
    }

    #[test]
    fn an_exact_quotation_by_printed_page_and_line() {
        let m = manuscript();
        assert!(m.pages_printed() && m.lines_printed());
        let q = m.locate("We now report the sex of every animal in the Methods");
        assert_eq!(q.status, PdfQuoteStatus::Exact);
        let s = &q.spots[0];
        assert_eq!((s.page.as_str(), s.pdf_page, s.line, s.line_end, s.line_kind), ("12", 1, 4, 5, LineKind::Printed));
        assert_eq!((s.counted_line, s.counted_line_end), (4, 5));
        assert_eq!(s.label, "p. 12, l. 4–5");
        assert_eq!(check_claim(&q, "page 12, lines 4-5").verdict, "correct");
        assert_eq!(check_claim(&q, "p. 12, l. 4").verdict, "correct");
        assert_eq!(check_claim(&q, "Page 12, line 7").verdict, "close");
        assert_eq!(check_claim(&q, "page 13, line 4").verdict, "wrong");
        let c = check_claim(&q, "page 1, line 4");
        assert_eq!((c.page, c.verdict), ("pdf_page", "other_numbering"));
        assert_eq!(check_claim(&q, "see the revised Methods").verdict, "no_place_given");
    }

    #[test]
    fn a_word_broken_at_a_line_end_and_counted_lines_on_the_second_page() {
        let m = manuscript();
        let q = m.locate("Blinding was maintained throughout the progression scoring by two raters.");
        assert_eq!(q.status, PdfQuoteStatus::Exact);
        let s = &q.spots[0];
        assert_eq!((s.page.as_str(), s.line, s.line_end, s.counted_line), ("13", 41, 42, 11));
        assert_eq!(check_claim(&q, "page 13, lines 41–42").verdict, "correct");
        // the letter counted lines on the page though the manuscript numbers them
        let c = check_claim(&q, "page 13, line 11");
        assert_eq!((c.line, c.verdict), ("counted", "other_numbering"));
        // a manuscript numbered on through its pages: the line alone is enough
        assert_eq!(check_claim(&q, "line 41").verdict, "correct");
    }

    #[test]
    fn a_repeated_quotation_gives_its_candidates_and_the_claim_picks_one() {
        let m = manuscript();
        let q = m.locate("Data are shown as mean and SEM.");
        assert_eq!((q.status, q.occurrences, q.spots.len()), (PdfQuoteStatus::Ambiguous, 2, 2));
        assert_eq!(q.spots[1].label, "p. 14, l. 66");
        let c = check_claim(&q, "page 14, line 66");
        assert_eq!((c.verdict, c.spot), ("correct", Some(1)));
        assert_eq!(check_claim(&q, "page 13, line 51").spot, Some(0));
    }

    #[test]
    fn near_and_missing() {
        let m = manuscript();
        let q = m.locate("We now report the sex of each animal in the Methods and in each figure legend.");
        assert_eq!(q.status, PdfQuoteStatus::Near);
        assert!(q.actual.contains("every animal"), "{}", q.actual);
        assert!(q.similarity >= 0.75 && q.similarity < 1.0);
        assert_eq!(q.spots[0].page, "12");
        let q = m.locate("We added a new experiment on female mice.");
        assert_eq!(q.status, PdfQuoteStatus::Missing);
        assert!(q.spots.is_empty());
        assert_eq!(check_claim(&q, "page 3, line 2").verdict, "not_found");
    }

    #[test]
    fn without_printed_numbers_pages_and_lines_are_counted() {
        let mut l = page(0, &[(7, "The cohort was recruited between 2015 and 2019.")], None, None);
        l.extend(page(1, &[], None, None));
        let m = PdfLocator::new(&l);
        assert!(!m.pages_printed() && !m.lines_printed());
        let q = m.locate("recruited between 2015 and 2019");
        let s = &q.spots[0];
        assert_eq!((s.page.as_str(), s.line, s.line_kind, s.page_printed), ("1", 8, LineKind::Counted, false));
        assert_eq!(check_claim(&q, "page 1, line 8").verdict, "correct");
        assert!(m.how_to_read().contains("counted from the top"));
        assert_eq!(PdfLocator::new(&[]).locate("anything").status, PdfQuoteStatus::Missing);
    }

    #[test]
    fn stated_places_as_letters_write_them() {
        let p = |s: &str| {
            let c = parse_claimed(s);
            (c.pages, c.lines)
        };
        assert_eq!(p("page 12, line 4"), (Some((12, 12)), Some((4, 4))));
        assert_eq!(p("p. 12, ll. 4–6"), (Some((12, 12)), Some((4, 6))));
        assert_eq!(p("pp. 12-13"), (Some((12, 13)), None));
        assert_eq!(p("Lines 120 to 124 (page 7)"), (Some((7, 7)), Some((120, 124))));
        assert_eq!(p("p12 l4"), (Some((12, 12)), Some((4, 4))));
        assert_eq!(p("in the second paragraph of the Discussion"), (None, None));
    }
}
