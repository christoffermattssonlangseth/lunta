//! **Verify quotes**: is a quotation word for word in the paper?
//!
//! - *exact*: the quote's words, in order, are in the text, and so is its punctuation (case,
//!   spacing, curly or straight quotes, kinds of dash and ligatures aside). "…" or "..." may
//!   leave words out: each piece must then be exact, in order, within a few paragraphs.
//! - *near*: the paper says nearly that (at least 75% of the quote's words line up with a run of
//!   the paper's, as a word-level edit distance counts it; quotes of fewer than 4 words are only
//!   ever exact): the paper's own wording is given, to quote instead.
//! - *not found*: neither (it may still be in the PDF when the reading view lost something:
//!   the MCP server then checks the PDF's own text).

use super::PaperText;
use crate::claims::{normalized, stem};
use crate::Library;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum QuoteStatus {
    NotFound,
    Near,
    Exact,
}

impl QuoteStatus {
    pub fn key(self) -> &'static str {
        match self {
            QuoteStatus::Exact => "exact",
            QuoteStatus::Near => "near",
            QuoteStatus::NotFound => "not_found",
        }
    }
}

/// Where a quote is in a text.
#[derive(Clone, Debug, PartialEq)]
pub struct QuoteMatch {
    pub status: QuoteStatus,
    /// The text's own words there (pieces joined with " … "); "" when not found.
    pub actual: String,
    /// [start, end) in the text, in characters.
    pub start: usize,
    pub end: usize,
    /// 1 for exact; the share of the quote's words that line up, for near.
    pub similarity: f64,
    /// How many times an exact quote occurs (1 when it is unique).
    pub occurrences: usize,
    /// For near: what differs ("punctuation", or the words changed).
    pub differences: String,
}

impl QuoteMatch {
    fn none() -> QuoteMatch {
        QuoteMatch { status: QuoteStatus::NotFound, actual: String::new(), start: 0, end: 0, similarity: 0.0, occurrences: 0, differences: String::new() }
    }
}

/// A word of a text: normalized (lower case, ligatures undone), and where it is, in characters.
#[derive(Debug)]
struct Word {
    w: String,
    start: usize,
    end: usize,
}

fn words(text: &str) -> Vec<Word> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut start = 0;
    let mut i = 0;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if cur.is_empty() {
                start = i;
            }
            match c {
                'ﬁ' => cur.push_str("fi"),
                'ﬂ' => cur.push_str("fl"),
                'ﬀ' => cur.push_str("ff"),
                _ => cur.extend(c.to_lowercase()),
            }
        } else if c == '\u{00AD}' {
            // a soft hyphen is no break
        } else if !cur.is_empty() {
            out.push(Word { w: std::mem::take(&mut cur), start, end: i });
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(Word { w: cur, start, end: i });
    }
    out
}

/// For comparing punctuation: `normalized`, with the ends' punctuation and quote marks off.
fn bare(s: &str) -> String {
    normalized(s).trim_matches(|c: char| !c.is_alphanumeric()).to_string()
}

fn slice(chars: &[char], a: usize, b: usize) -> String {
    chars[a.min(chars.len())..b.min(chars.len())].iter().collect()
}

/// Finds a quote in a text (see the module's notes).
pub fn find_quote(quote: &str, text: &str) -> QuoteMatch {
    let q = quote.trim().trim_matches(|c: char| matches!(c, '"' | '“' | '”' | '\'' | '‘' | '’' | '«' | '»') || c.is_whitespace());
    let pieces: Vec<&str> = q.split(['…']).flat_map(|p| p.split("...")).map(str::trim).filter(|p| words(p).len() > 0).collect();
    let tw = words(text);
    let chars: Vec<char> = text.chars().collect();
    if pieces.len() <= 1 {
        return find_piece(pieces.first().copied().unwrap_or(""), &tw, &chars, 0);
    }
    // pieces in order, each after the one before and within a few paragraphs of it
    let mut from = 0;
    let mut found: Vec<QuoteMatch> = vec![];
    for p in &pieces {
        let m = find_piece(p, &tw, &chars, from);
        if m.status == QuoteStatus::NotFound || found.last().is_some_and(|l| m.start > l.end + 3000) {
            return QuoteMatch::none();
        }
        from = tw.iter().position(|w| w.start >= m.end).unwrap_or(tw.len());
        found.push(m);
    }
    let status = found.iter().map(|m| m.status).min().unwrap_or(QuoteStatus::NotFound);
    let n: usize = pieces.iter().map(|p| words(p).len()).sum();
    let sim = found.iter().zip(&pieces).map(|(m, p)| m.similarity * words(p).len() as f64).sum::<f64>() / n.max(1) as f64;
    QuoteMatch {
        status,
        actual: found.iter().map(|m| m.actual.as_str()).collect::<Vec<_>>().join(" … "),
        start: found[0].start,
        end: found.last().unwrap().end,
        similarity: (sim * 100.0).round() / 100.0,
        occurrences: 1,
        differences: found.iter().map(|m| m.differences.as_str()).filter(|d| !d.is_empty()).collect::<Vec<_>>().join("; "),
    }
}

/// One piece of a quote in the text's words from word `from` on.
fn find_piece(piece: &str, tw: &[Word], chars: &[char], from: usize) -> QuoteMatch {
    let qw: Vec<String> = words(piece).into_iter().map(|w| w.w).collect();
    let n = qw.len();
    if n == 0 || tw.len() < n {
        return QuoteMatch::none();
    }
    // the words, in order
    let hits: Vec<usize> = (from..=tw.len() - n).filter(|&i| (0..n).all(|k| tw[i + k].w == qw[k])).collect();
    if let Some(&i) = hits.first() {
        let (a, b) = (tw[i].start, tw[i + n - 1].end);
        // and the punctuation: the first occurrence whose punctuation is the quote's, else the first
        let exact = hits.iter().copied().find(|&i| bare(&slice(chars, tw[i].start, tw[i + n - 1].end)) == bare(piece));
        if let Some(i) = exact {
            let (a, b) = (tw[i].start, tw[i + n - 1].end);
            return QuoteMatch { status: QuoteStatus::Exact, actual: slice(chars, a, b), start: a, end: b, similarity: 1.0, occurrences: hits.len(), differences: String::new() };
        }
        return QuoteMatch {
            status: QuoteStatus::Near,
            actual: slice(chars, a, b),
            start: a,
            end: b,
            similarity: 1.0,
            occurrences: hits.len(),
            differences: "punctuation".into(),
        };
    }
    if n < 4 {
        return QuoteMatch::none();
    }
    near(&qw, tw, chars, from)
}

/// The run of the text's words that the quote's words line up with best: candidate starts voted
/// for by the quote's words (each word's places in the text, less its place in the quote), then
/// a word-level edit distance with free ends in a window around each.
fn near(qw: &[String], tw: &[Word], chars: &[char], from: usize) -> QuoteMatch {
    let n = qw.len();
    let wanted: std::collections::HashSet<&str> = qw.iter().map(|s| s.as_str()).collect();
    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, w) in tw.iter().enumerate().skip(from) {
        if wanted.contains(w.w.as_str()) {
            places.entry(w.w.as_str()).or_default().push(i);
        }
    }
    let mut votes: HashMap<isize, usize> = HashMap::new();
    for (j, w) in qw.iter().enumerate() {
        if let Some(ps) = places.get(w.as_str()) {
            for &p in ps {
                // a start a few words either way counts too (a word dropped or added before)
                *votes.entry((p as isize - j as isize).div_euclid(4)).or_default() += 1;
            }
        }
    }
    // a bucket's votes with its neighbours' (a quote's words dropped or added shift the start)
    let merged: HashMap<isize, usize> = votes.keys().map(|b| (*b, (-1..=1).map(|d| votes.get(&(b + d)).copied().unwrap_or(0)).sum())).collect();
    let mut cands: Vec<(isize, usize)> = merged.into_iter().filter(|(_, v)| *v * 2 >= n).collect();
    cands.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut best: Option<(f64, usize, usize, Vec<String>)> = None;
    for (bucket, _) in cands.into_iter().take(8) {
        let lo = (bucket * 4 - n as isize / 3 - 4).max(from as isize) as usize;
        let hi = ((bucket * 4 + 4) as usize + n + n / 3 + 4).min(tw.len());
        if lo >= hi {
            continue;
        }
        let (dist, a, b, changed) = align(qw, &tw[lo..hi]);
        let sim = 1.0 - dist / n as f64;
        if best.as_ref().is_none_or(|x| sim > x.0) {
            best = Some((sim, lo + a, lo + b, changed));
        }
    }
    match best {
        Some((sim, a, b, changed)) if sim >= 0.75 && b > a => {
            let (s, e) = (tw[a].start, tw[b - 1].end);
            QuoteMatch {
                status: QuoteStatus::Near,
                actual: slice(chars, s, e),
                start: s,
                end: e,
                similarity: (sim * 100.0).round() / 100.0,
                occurrences: 1,
                differences: changed.join("; "),
            }
        }
        _ => QuoteMatch::none(),
    }
}

/// Word-level edit distance between the quote and a run of `window` (free start and end in the
/// window; a word of the same stem costs 0.3): (distance, run's first word, past its last, the
/// changes as "quote → paper" / "+paper" / "-quote").
fn align(q: &[String], window: &[Word]) -> (f64, usize, usize, Vec<String>) {
    let (n, m) = (q.len(), window.len());
    let cost = |a: &str, b: &str| if a == b { 0.0 } else if stem(a) == stem(b) { 0.3 } else { 1.0 };
    let mut d = vec![vec![0.0f64; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i as f64;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = d[i - 1][j - 1] + cost(&q[i - 1], &window[j - 1].w);
            d[i][j] = sub.min(d[i - 1][j] + 1.0).min(d[i][j - 1] + 1.0);
        }
    }
    let (mut end, mut best) = (0, f64::MAX);
    for j in 0..=m {
        if d[n][j] < best - 1e-9 {
            best = d[n][j];
            end = j;
        }
    }
    // back to where the run starts, noting the changes
    let (mut i, mut j) = (n, end);
    let mut changed = vec![];
    while i > 0 {
        if j > 0 && (d[i][j] - (d[i - 1][j - 1] + cost(&q[i - 1], &window[j - 1].w))).abs() < 1e-9 {
            if q[i - 1] != window[j - 1].w {
                changed.push(format!("{} → {}", q[i - 1], window[j - 1].w));
            }
            i -= 1;
            j -= 1;
        } else if (d[i][j] - (d[i - 1][j] + 1.0)).abs() < 1e-9 {
            changed.push(format!("-{}", q[i - 1]));
            i -= 1;
        } else {
            changed.push(format!("+{}", window[j - 1].w));
            j -= 1;
        }
    }
    changed.reverse();
    (best, j, end, changed)
}

/// A quote checked against one paper.
#[derive(Clone, Debug, PartialEq)]
pub struct QuoteCheck {
    pub paper_id: String,
    pub found: QuoteMatch,
    /// The heading of the section it is in ("" when none, or not found).
    pub section: String,
    pub section_id: String,
    /// "reading_view" or "full_text" (None when the paper has no text here).
    pub source: Option<&'static str>,
}

impl Library {
    /// A quote checked against a paper's reading view (or full text).
    pub fn verify_quote(&self, paper_id: &str, quote: &str) -> QuoteCheck {
        let Some(t) = self.paper_text(paper_id) else {
            return QuoteCheck { paper_id: paper_id.to_string(), found: QuoteMatch::none(), section: String::new(), section_id: String::new(), source: None };
        };
        let found = find_quote(quote, &t.text);
        let (section, section_id) = located(&t, &found);
        QuoteCheck { paper_id: paper_id.to_string(), found, section, section_id, source: Some(t.source.key()) }
    }

    /// A quote without a paper: checked against the papers the library's search finds for its
    /// words (at most `candidates`), the best match first.
    pub fn verify_quote_anywhere(&self, quote: &str, candidates: u32) -> Vec<QuoteCheck> {
        // the search wants every word: the quote's longest words, then threes and twos of them
        // (a misquoted word, or one only in the PDF, would find nothing)
        let mut ws: Vec<String> = vec![];
        for w in words(quote).into_iter().map(|w| w.w).filter(|w| w.chars().count() > 3) {
            if !ws.contains(&w) {
                ws.push(w);
            }
        }
        ws.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
        ws.truncate(8);
        let mut queries = vec![ws.iter().take(6).cloned().collect::<Vec<_>>().join(" ")];
        queries.extend(ws.chunks(3).map(|c| c.join(" ")));
        queries.extend(ws.chunks(2).map(|c| c.join(" ")));
        let mut ids: Vec<String> = vec![];
        for q in queries.iter().filter(|q| !q.is_empty()) {
            for h in self.search(q.clone(), candidates).unwrap_or_default() {
                if !ids.contains(&h.paper.id) && ids.len() < candidates as usize {
                    ids.push(h.paper.id);
                }
            }
            if ids.len() >= candidates as usize {
                break;
            }
        }
        let mut out: Vec<QuoteCheck> = ids.iter().map(|id| self.verify_quote(id, quote)).collect();
        out.sort_by(|a, b| b.found.status.cmp(&a.found.status).then(b.found.similarity.partial_cmp(&a.found.similarity).unwrap_or(std::cmp::Ordering::Equal)));
        out
    }
}

fn located(t: &PaperText, m: &QuoteMatch) -> (String, String) {
    if m.status == QuoteStatus::NotFound {
        return (String::new(), String::new());
    }
    t.section_at(m.start).map(|s| (s.title.clone(), s.id.clone())).unwrap_or_default()
}
