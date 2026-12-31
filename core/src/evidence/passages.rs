//! **Passages across papers** (lunta-mcp `find_passages`, the Challenge prompt): the passages of a
//! bounded set of papers (a collection, a tag or ids; at most `MAX_PAPERS`, and `TEXT_BUDGET`
//! characters of text) that best match a few queries, ranked once across all of them.
//!
//! - **The pool.** Every paper's text in sections (`PaperText`): its paragraphs, long ones cut in
//!   runs of sentences, a short sentence ("Neither group improved.") kept with the paragraph before
//!   it; table rows and back matter (references, funding, …) left out unless a section is asked
//!   for by name. A paper without text gives its abstract, marked `source: abstract`. The user's
//!   notes and highlights are not in it, and papers kept away from AI aren't either (the agent's
//!   library, `Library::open_for_agent`, doesn't have them).
//! - **The words.** Its own tokeniser (`search_terms`), not `claims::terms`, whose thresholds the
//!   citation checks depend on: "not", "no", "without", "before", "after", "however" are words
//!   here; short upper-case and Greek tokens stay ("MS", "AD", "KO", "Aβ"), so do marker and
//!   genotype suffixes ("CD8−", "CD4+", "Trem2−/−", with the plain "cd8"/"trem2" beside them).
//! - **Ranking.** BM25 over the whole pool at once (one set of document frequencies), per query;
//!   a query's `phrases` count as extra terms, `require_any` and `require_cues` filter. The best
//!   `POOL` of each query are its pool; the hits are taken from the pools in turn, by rank, at
//!   most `per_paper` per paper. With `cue_slots`, a quarter of the places are kept for passages
//!   whose matching sentence carries a cue, from papers not yet in the list.
//! - **Cues.** Fixed word lists, found per sentence with their exact spans: negation, temporal,
//!   contrast, nonsignificance language. A cue only marks words; it says nothing about which way
//!   a finding goes ("independent of age" is no cue, and "not" may be beside the point).
//! - **What comes back.** Each passage word for word, with its section and its place in it:
//!   `start`/`end` count characters in `read_section`'s text of that section without its
//!   subsections (`PaperText::section_text(i, false)`). Per query: how many passages matched
//!   before selection, its pool and how many were returned. Coverage: papers searched, from
//!   abstracts only, without text, without the sections asked for, left out for the budget.
//!
//! Everything is on this device: no network, no model, nothing written.

use super::{bare_title, re, PaperText};
use crate::claims;
use crate::model::*;
use crate::Library;
use std::collections::{HashMap, HashSet};

/// Papers one search may cover; a larger scope is refused with its count.
pub const MAX_PAPERS: usize = 300;
/// Characters of text pooled from all papers together (books and theses are long).
pub const TEXT_BUDGET: usize = 12_000_000;
/// …and from one paper; the rest of a longer one is left out (`cut_short`).
pub const PAPER_BUDGET: usize = 1_500_000;
/// Passages per query ranked deep enough to select from.
pub const POOL: usize = 60;
/// Queries in one search.
pub const MAX_QUERIES: usize = 12;
/// Whether places are kept for passages with cues unless asked otherwise. Off until the
/// benchmark (`passages_bench`) shows cue diversity is worth it (the stop rule in its docs).
pub const CUE_SLOTS_DEFAULT: bool = false;

/// A paragraph longer than this is cut in runs of sentences.
const PARAGRAPH: usize = 700;
/// A short sentence joins the passage before it while the two stay under this.
const JOINED: usize = 900;
/// Shorter lines are kept only when they end as a sentence.
const SHORT: usize = 40;
const PHRASE_WEIGHT: f64 = 1.5;

// ---------------------------------------------------------------- queries and results

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CueKind {
    /// not, no, without, failed to, lack of, …
    Negation,
    /// before, after, prior to, preceded, followed by, …
    Temporal,
    /// however, whereas, in contrast, despite, …
    Contrast,
    /// "no significant", "not significantly", "n.s.", "p > 0.05", "did not differ", …: words
    /// about significance, not a judgement that a result is null.
    NonsignificanceLanguage,
}

impl CueKind {
    pub const ALL: [CueKind; 4] = [CueKind::Negation, CueKind::Temporal, CueKind::Contrast, CueKind::NonsignificanceLanguage];
    pub fn key(self) -> &'static str {
        match self {
            CueKind::Negation => "negation",
            CueKind::Temporal => "temporal",
            CueKind::Contrast => "contrast",
            CueKind::NonsignificanceLanguage => "nonsignificance_language",
        }
    }
    pub fn parse(s: &str) -> Option<CueKind> {
        let k = s.trim().to_lowercase().replace([' ', '-'], "_");
        CueKind::ALL.into_iter().find(|c| c.key() == k || (k == "nonsignificance" && *c == CueKind::NonsignificanceLanguage))
    }
}

/// One query of a search.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassageQuery {
    /// The caller's name for it ("q1", "reversed"), returned with each match.
    pub id: String,
    /// Words to rank by (BM25).
    pub text: String,
    /// Exact expressions that count as words too ("did not precede", "Trem2−/−").
    pub phrases: Vec<String>,
    /// Only passages with at least one of these, word for word (case aside, except short
    /// upper-case ones such as "MS"; dashes alike).
    pub require_any: Vec<String>,
    /// Only passages with a cue of one of these kinds in a sentence holding the query's words.
    pub require_cues: Vec<CueKind>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassageOptions {
    /// Only these sections (ids or headings, as `read_section` takes them; with their
    /// subsections). Empty: every section but back matter.
    pub sections: Vec<String>,
    pub exclude_ids: Vec<String>,
    pub per_paper: usize,
    pub limit: usize,
    /// Keep a quarter of the places for passages with cues (see `CUE_SLOTS_DEFAULT`).
    pub cue_slots: bool,
    pub max_papers: usize,
    pub text_budget: usize,
}

impl Default for PassageOptions {
    fn default() -> Self {
        PassageOptions { sections: vec![], exclude_ids: vec![], per_paper: 2, limit: 20, cue_slots: CUE_SLOTS_DEFAULT, max_papers: MAX_PAPERS, text_budget: TEXT_BUDGET }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassageSource {
    ReadingView,
    FullText,
    /// The paper's abstract (no text of it on this device).
    Abstract,
}

impl PassageSource {
    pub fn key(self) -> &'static str {
        match self {
            PassageSource::ReadingView => "reading_view",
            PassageSource::FullText => "full_text",
            PassageSource::Abstract => "abstract",
        }
    }
}

/// A cue word in a passage. Offsets as the passage's (section-relative characters).
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub kind: CueKind,
    /// The words as written.
    pub text: String,
    pub start: usize,
    pub end: usize,
    /// The sentence it is in.
    pub sentence_start: usize,
    pub sentence_end: usize,
    /// That sentence also has words of a query the passage matched.
    pub with_query_words: bool,
}

/// How a passage matched one query.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryMatch {
    pub id: String,
    /// Its place among the query's matching passages, from 1.
    pub rank: usize,
    pub score: f64,
    /// The passage's words that matched, as written.
    pub words: Vec<String>,
    /// The query's phrases in the passage.
    pub phrases: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PassageHit {
    pub paper_id: String,
    pub title: String,
    pub label: String,
    /// "s4" ("" for an abstract).
    pub section_id: String,
    pub section: String,
    pub source: PassageSource,
    /// Characters into the section's text (`read_section`, without subsections; for an
    /// abstract, into the abstract).
    pub start: usize,
    pub end: usize,
    /// Word for word.
    pub text: String,
    pub link: String,
    pub matched: Vec<QueryMatch>,
    pub cues: Vec<Cue>,
    /// "rank", or "cue_slot" (a place kept for passages with cues).
    pub selected_by: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueryCount {
    pub id: String,
    /// Passages that matched, before any selection.
    pub matched: usize,
    /// …of which ranked deep enough to be chosen from (at most `POOL`).
    pub pool: usize,
    /// Hits returned that match it.
    pub returned: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassageCoverage {
    /// Papers asked for (after exclude_ids).
    pub in_scope: usize,
    /// Papers whose text (or abstract) was searched.
    pub searched: usize,
    /// …of which from an abstract only.
    pub abstract_only: usize,
    /// Papers with neither text nor abstract here: not searched.
    pub no_text: usize,
    /// Papers with text but none of the sections asked for.
    pub section_missing: usize,
    /// Papers left out by exclude_ids.
    pub excluded: usize,
    /// Ids that are no paper of the library (or one kept away from AI).
    pub not_in_library: Vec<String>,
    /// Papers not searched because the text budget was used up.
    pub over_budget: Vec<String>,
    /// Papers searched only up to `PAPER_BUDGET` characters.
    pub cut_short: Vec<String>,
    /// Passages pooled, and their characters.
    pub passages: usize,
    pub chars: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassageReport {
    pub hits: Vec<PassageHit>,
    pub per_query: Vec<QueryCount>,
    pub coverage: PassageCoverage,
    /// Something was left out: more passages matched than were returned (`limit`, or
    /// `per_paper` when the limit wasn't reached), or papers were over the budget
    /// (`text_budget`) or cut short (`paper_budget`); `truncated_because` says which.
    pub truncated: bool,
    pub truncated_because: Vec<&'static str>,
}

// ---------------------------------------------------------------- the tokeniser

/// Function words left out. Unlike `claims::STOP`: negations, "before", "after", "between",
/// "during", "however" and the like stay words here.
const STOP: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "in", "on", "at", "to", "for", "from", "by", "with", "as", "is", "are", "was", "were", "be", "been",
    "being", "this", "that", "these", "those", "it", "its", "which", "who", "whom", "whose", "what", "where", "than", "then", "there",
    "their", "they", "them", "we", "our", "us", "he", "she", "his", "her", "has", "have", "had", "do", "does", "did", "can", "could", "may",
    "might", "will", "would", "shall", "should", "must", "also", "into", "onto", "such", "each", "other", "some", "any", "all", "very",
    "via", "per", "thus", "here", "et", "al", "eg", "ie", "so", "if", "how", "we", "i", "you", "your", "my", "me", "one",
];
/// Short lower-case words kept all the same.
const KEEP_SHORT: &[&str] = &["no"];

fn dash(c: char) -> bool {
    matches!(c, '-' | '\u{2010}' | '\u{2011}' | '\u{2212}' | '\u{2013}')
}
fn joiner(c: char) -> bool {
    dash(c) || c == '+' || c == '/'
}
fn greek(c: char) -> bool {
    ('\u{0370}'..='\u{03FF}').contains(&c) || ('\u{1F00}'..='\u{1FFF}').contains(&c)
}
fn norm_dash(c: char) -> char {
    if dash(c) { '-' } else { c }
}

/// A token as written: where it is (characters), its text with dashes as "-", and how many of
/// its last characters are a marker or genotype suffix ("+", "−", "−/−").
#[derive(Clone, Debug, PartialEq)]
struct RawToken {
    start: usize,
    end: usize,
    text: String,
    suffix: usize,
}

/// Can a token carry a marker suffix: it has a digit or two capitals ("CD8", "Trem2", "GFAP").
fn marker_base(cs: &[char]) -> bool {
    cs.iter().any(|c| c.is_numeric()) || cs.iter().filter(|c| c.is_uppercase()).count() >= 2
}

fn marker_run(r: &str) -> bool {
    matches!(r, "+" | "-" | "++" | "+/-" | "-/-" | "+/+" | "-/+")
}

fn raw_tokens(chars: &[char]) -> Vec<RawToken> {
    let n = chars.len();
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        if !chars[i].is_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i;
        let mut suffix = 0;
        loop {
            while j < n && chars[j].is_alphanumeric() {
                j += 1;
            }
            // a decimal point or a thousands comma between digits: "0.05", "1,000"
            if j + 1 < n && matches!(chars[j], '.' | ',') && j > start && chars[j - 1].is_ascii_digit() && chars[j + 1].is_ascii_digit() {
                j += 1;
                continue;
            }
            let mut k = j;
            while k < n && joiner(chars[k]) {
                k += 1;
            }
            if k == j {
                break;
            }
            let run: String = chars[j..k].iter().map(|&c| norm_dash(c)).collect();
            let next_alnum = k < n && chars[k].is_alphanumeric();
            if run == "-" && next_alnum {
                j = k; // "IL-6", "Aβ1-42", "pro-inflammatory"
                continue;
            }
            if marker_run(&run) && marker_base(&chars[start..j]) {
                suffix = k - j;
                j = k;
            }
            break;
        }
        out.push(RawToken { start, end: j, text: chars[start..j].iter().map(|&c| norm_dash(c)).collect(), suffix });
        i = j;
    }
    out
}

/// One word's search term, or None for a function word or a stray letter.
fn term_of(s: &str) -> Option<String> {
    let len = s.chars().count();
    if len < 2 {
        return None;
    }
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    let digit = s.chars().any(|c| c.is_numeric());
    let low = s.to_lowercase();
    if !digit && letters <= 2 && len <= 3 {
        let upper = s.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase());
        if KEEP_SHORT.contains(&low.as_str()) && !upper {
            return Some(low);
        }
        // "MS", "AD", "KO", "WT", "NO", "Aβ": as written, so "ms" (milliseconds) stays apart
        if s.chars().any(greek) || (upper && !STOP.contains(&low.as_str())) {
            return Some(s.to_string());
        }
        return None;
    }
    if STOP.contains(&low.as_str()) {
        return None;
    }
    if digit || low.contains(['-', '+', '/']) {
        return Some(low);
    }
    Some(claims::stem(&low))
}

/// A token's terms: the whole ("cd8-", "il-6"), then without its suffix ("cd8") and its
/// hyphenated parts ("IL", "inflammatory").
fn token_terms(t: &RawToken) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut add = |x: Option<String>| {
        if let Some(x) = x {
            if !out.contains(&x) {
                out.push(x);
            }
        }
    };
    add(term_of(&t.text));
    let base: String = t.text.chars().take(t.text.chars().count() - t.suffix).collect();
    if t.suffix > 0 {
        add(term_of(&base));
    }
    if base.contains('-') {
        for part in base.split('-') {
            add(term_of(part));
        }
    }
    out
}

/// The search terms of a text, in order (a token's several terms one after another).
pub fn search_terms(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    raw_tokens(&chars).iter().flat_map(token_terms).collect()
}

// ---------------------------------------------------------------- cues

struct RawCue {
    kind: CueKind,
    /// Characters into the passage.
    start: usize,
    end: usize,
}

/// The cue lists, nonsignificance language first (its "no" and "not" are not negations too).
fn cue_patterns() -> [(CueKind, &'static regex::Regex); 4] {
    [
        (
            CueKind::NonsignificanceLanguage,
            re!(r"(?i)\b(?:no (?:statistically )?significant|not (?:statistically )?significant(?:ly)?|non[-‐]?significant(?:ly)?|did not (?:significantly )?(?:differ|reach (?:statistical )?significance)|failed to reach (?:statistical )?significance|no (?:significant )?differences?|no (?:significant )?(?:associations?|correlations?|effects?)|not (?:significantly )?(?:associated|correlated|different))\b|\bn\.s\.|\b[pP]\s*(?:>|≥|>=)\s*0?\.\d+"),
        ),
        (
            CueKind::Negation,
            re!(r"(?i)\b(?:failed to|fail to|fails to|failure to|lack of|absence of|unable to|cannot|neither|without|lacked|lacking|lacks|absent|never|none|nor|not|no|\w+n[’']t)\b"),
        ),
        (
            CueKind::Temporal,
            re!(r"(?i)\b(?:prior to|followed by|subsequent to|earlier than|later than|preced(?:e|es|ed|ing)|subsequent(?:ly)?|before|after)\b"),
        ),
        (
            CueKind::Contrast,
            re!(r"(?i)\b(?:in contrast|by contrast|contrary to|on the other hand|rather than|in spite of|however|whereas|conversely|despite|although|unlike|nevertheless|nonetheless|instead|but)\b"),
        ),
    ]
}

/// The cues in a passage, by sentence: each cue with the sentence (index) it is in. A negation
/// inside nonsignificance language ("no" of "no significant") is left to the latter.
fn cues_in(chars: &[char], sentences: &[(usize, usize)]) -> Vec<(RawCue, usize)> {
    let mut out: Vec<(RawCue, usize)> = vec![];
    for (si, &(a, b)) in sentences.iter().enumerate() {
        let s: String = chars[a..b].iter().collect();
        let mut found: Vec<RawCue> = vec![];
        for (kind, r) in cue_patterns() {
            for m in r.find_iter(&s) {
                let cs = s[..m.start()].chars().count();
                let ce = cs + m.as_str().chars().count();
                if found.iter().any(|f| f.start <= cs && ce <= f.end) {
                    continue;
                }
                found.push(RawCue { kind, start: a + cs, end: a + ce });
            }
        }
        found.sort_by_key(|c| c.start);
        out.extend(found.into_iter().map(|c| (c, si)));
    }
    out
}

// ---------------------------------------------------------------- the pool

struct PaperInfo {
    id: String,
    title: String,
    label: String,
}

struct Pooled {
    paper: usize,
    section_id: String,
    section: String,
    source: PassageSource,
    start: usize,
    text: String,
    /// (term id, count), by term id.
    terms: Vec<(u32, u32)>,
    len: u32,
}

/// A passage's sentences, the terms in each and its cues (worked out when needed).
struct Analysis {
    sentences: Vec<(usize, usize)>,
    sentence_terms: Vec<HashSet<u32>>,
    cues: Vec<(RawCue, usize)>,
}

struct Pool {
    papers: Vec<PaperInfo>,
    passages: Vec<Pooled>,
    vocab: HashMap<String, u32>,
}

impl Pool {
    fn intern(&mut self, t: String) -> u32 {
        let n = self.vocab.len() as u32;
        *self.vocab.entry(t).or_insert(n)
    }

    fn push(&mut self, paper: usize, section_id: &str, section: &str, source: PassageSource, start: usize, text: String) {
        let mut counts: HashMap<u32, u32> = HashMap::new();
        let mut len = 0u32;
        for t in search_terms(&text) {
            let id = self.intern(t);
            *counts.entry(id).or_default() += 1;
            len += 1;
        }
        let mut terms: Vec<(u32, u32)> = counts.into_iter().collect();
        terms.sort_unstable();
        self.passages.push(Pooled { paper, section_id: section_id.to_string(), section: section.to_string(), source, start, text, terms, len });
    }

    fn tf(&self, i: usize, t: u32) -> u32 {
        let ts = &self.passages[i].terms;
        ts.binary_search_by_key(&t, |x| x.0).map(|k| ts[k].1).unwrap_or(0)
    }

    fn analyse(&self, i: usize) -> Analysis {
        let chars: Vec<char> = self.passages[i].text.chars().collect();
        let sentences = claims::sentence_bounds(&chars);
        let mut sentence_terms: Vec<HashSet<u32>> = vec![HashSet::new(); sentences.len()];
        for tok in raw_tokens(&chars) {
            let Some(si) = sentences.iter().position(|&(a, b)| tok.start >= a && tok.start < b) else { continue };
            for t in token_terms(&tok) {
                if let Some(&id) = self.vocab.get(&t) {
                    sentence_terms[si].insert(id);
                }
            }
        }
        let cues = cues_in(&chars, &sentences);
        Analysis { sentences, sentence_terms, cues }
    }
}

/// The passages of one section's text (`text`: `section_text(i, false)` as characters), from its
/// lines (`line_spans`): (start, end) in characters.
fn segment(text: &[char], lines: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = vec![];
    // the line the last passage ended on
    let mut last_line: Option<usize> = None;
    for (k, &(a, b)) in lines.iter().enumerate() {
        let line = &text[a..b];
        let n = line.len();
        let s: String = line.iter().collect();
        if s.contains(" | ") || n == 0 {
            continue; // a table row
        }
        if n < SHORT {
            let ends = s.trim_end_matches(['"', '\'', '”', '’', ')', ']']).ends_with(['.', '!', '?']);
            if !ends || s.split_whitespace().count() < 2 {
                continue;
            }
            let join = matches!(last_line, Some(l) if l + 1 == k) && out.last().is_some_and(|p| b - p.0 <= JOINED);
            if join {
                if let Some(prev) = out.last_mut() {
                    prev.1 = b;
                }
            } else {
                out.push((a, b));
            }
            last_line = Some(k);
            continue;
        }
        if n <= PARAGRAPH {
            out.push((a, b));
            last_line = Some(k);
            continue;
        }
        // a long paragraph: runs of sentences of about 300–600 characters
        let mut run: Option<(usize, usize)> = None;
        for (x, y) in claims::sentence_bounds(line) {
            run = match run {
                Some((ra, rb)) if y - ra <= 600 || rb - ra < 300 => Some((ra, y)),
                Some((ra, rb)) => {
                    out.push((a + ra, a + rb));
                    Some((x, y))
                }
                None => Some((x, y)),
            };
        }
        if let Some((ra, rb)) = run {
            out.push((a + ra, a + rb));
        }
        last_line = Some(k);
    }
    out
}

/// Which sections of a paper to search: those `keys` name (with their subsections), else all
/// but back matter and the reference list. None: keys were given and none is in the paper.
fn chosen_sections(t: &PaperText, keys: &[String]) -> Option<Vec<usize>> {
    if keys.is_empty() {
        return Some((0..t.sections.len()).filter(|&i| !t.sections[i].is_back_matter() && !t.sections[i].is_reference_list()).collect());
    }
    let titles: Vec<String> = t.sections.iter().map(|s| bare_title(&s.title)).collect();
    let mut out: Vec<usize> = vec![];
    for k in keys {
        let want = bare_title(k);
        let hits: Vec<usize> = (0..t.sections.len())
            .filter(|&i| t.sections[i].id.eq_ignore_ascii_case(k.trim()) || (!want.is_empty() && (titles[i] == want || titles[i].starts_with(&want) || titles[i].contains(&want))))
            .collect();
        for i in hits {
            for j in t.span(i, true) {
                if !out.contains(&j) {
                    out.push(j);
                }
            }
        }
    }
    out.sort_unstable();
    (!out.is_empty()).then_some(out)
}

/// Where each line of a section starts in its `section_text(i, false)`, and ends.
fn line_spans(s: &super::Section) -> Vec<(usize, usize)> {
    let mut n = if s.title.is_empty() { 0 } else { s.title.chars().count() + 1 };
    s.lines
        .iter()
        .map(|l| {
            let a = n;
            n += l.chars().count() + 1;
            (a, a + l.chars().count())
        })
        .collect()
}

/// A paper's passages in the sections asked for: (section id, heading, start, text), the start
/// in characters of `section_text(i, false)`. None: sections were asked for and the paper has
/// none of them.
fn text_passages(t: &PaperText, keys: &[String]) -> Option<Vec<(String, String, usize, String)>> {
    let mut out = vec![];
    for i in chosen_sections(t, keys)? {
        let s = &t.sections[i];
        let text: Vec<char> = t.section_text(i, false).chars().collect();
        let lines: Vec<(usize, usize)> = line_spans(s).into_iter().filter(|&(a, b)| a <= b && b <= text.len()).collect();
        for (a, b) in segment(&text, &lines) {
            out.push((s.id.clone(), s.title.clone(), a, text[a..b].iter().collect()));
        }
    }
    Some(out)
}

// ---------------------------------------------------------------- matching expressions

/// Text for literal matching: dashes as "-", runs of whitespace as one space.
fn literal(s: &str) -> Vec<char> {
    let mut out = vec![];
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(norm_dash(c));
    }
    out
}

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Is an expression matched with its case: short ones with a capital ("MS", "WT", "Aβ").
fn case_sensitive(e: &[char]) -> bool {
    e.iter().filter(|c| c.is_alphabetic()).count() <= 4 && e.iter().any(|c| c.is_uppercase())
}

/// How often `needle` is in `hay` as whole words (both `literal`).
fn count_expr(hay: &[char], needle: &[char]) -> usize {
    if needle.is_empty() || needle.len() > hay.len() {
        return 0;
    }
    let case = case_sensitive(needle);
    let same = |a: char, b: char| if case { a == b } else { low(a) == low(b) };
    let mut n = 0;
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        let end = i + needle.len();
        let edge_ok = (i == 0 || !hay[i - 1].is_alphanumeric() || !needle[0].is_alphanumeric()) && (end == hay.len() || !hay[end].is_alphanumeric() || !needle[needle.len() - 1].is_alphanumeric());
        if edge_ok && hay[i..end].iter().zip(needle).all(|(&a, &b)| same(a, b)) {
            n += 1;
            i = end;
            continue;
        }
        i += 1;
    }
    n
}

// ---------------------------------------------------------------- the search

struct Ranked {
    /// (score, passage), best first.
    list: Vec<(f64, usize)>,
    rank: HashMap<usize, usize>,
    terms: HashSet<u32>,
}

impl Library {
    /// The passages of the papers `scope` (ids, in order; at most `opts.max_papers` after
    /// `exclude_ids`) that best match `queries`. See the module's docs.
    pub fn find_passages(&self, scope: &[String], queries: &[PassageQuery], opts: &PassageOptions) -> Result<PassageReport> {
        if queries.is_empty() {
            return Err(CoreError::Invalid("queries is required: at least one {id, text}".into()));
        }
        if queries.len() > MAX_QUERIES {
            return Err(CoreError::Invalid(format!("at most {MAX_QUERIES} queries in one search ({} given)", queries.len())));
        }
        let mut seen = HashSet::new();
        for q in queries {
            if !seen.insert(q.id.as_str()) {
                return Err(CoreError::Invalid(format!("two queries have the id \"{}\": give each its own", q.id)));
            }
            if search_terms(&q.text).is_empty() && q.phrases.iter().all(|p| literal(p).is_empty()) {
                return Err(CoreError::Invalid(format!("query \"{}\" has no words to search for (common words are left out): give content words, or phrases", q.id)));
            }
        }
        let mut cov = PassageCoverage::default();
        let excluded: HashSet<&str> = opts.exclude_ids.iter().map(|s| s.as_str()).collect();
        let mut ids: Vec<&String> = vec![];
        let mut dedup = HashSet::new();
        for id in scope.iter().filter(|i| !i.trim().is_empty()) {
            if !dedup.insert(id.as_str()) {
                continue;
            }
            if excluded.contains(id.as_str()) {
                cov.excluded += 1;
                continue;
            }
            ids.push(id);
        }
        if ids.len() > opts.max_papers {
            return Err(CoreError::Invalid(format!(
                "the scope has {} papers; find_passages searches at most {} at once: narrow it to a collection, a tag or a list of ids",
                ids.len(),
                opts.max_papers
            )));
        }
        cov.in_scope = ids.len();

        let mut pool = Pool { papers: vec![], passages: vec![], vocab: HashMap::new() };
        for id in ids {
            let Some(p) = self.paper(id.clone()).filter(|p| !p.keep_from_ai) else {
                cov.not_in_library.push(id.clone());
                continue;
            };
            // the passages this paper gives: (section id, section, source, start, text)
            let mut found: Vec<(String, String, PassageSource, usize, String)> = vec![];
            match self.paper_text(id) {
                Some(t) => {
                    let Some(list) = text_passages(&t, &opts.sections) else {
                        cov.section_missing += 1;
                        continue;
                    };
                    let source = match t.source {
                        super::TextSource::ReadingView => PassageSource::ReadingView,
                        super::TextSource::FullText => PassageSource::FullText,
                    };
                    found.extend(list.into_iter().map(|(sid, title, start, text)| (sid, title, source, start, text)));
                }
                None => {
                    let abs = p.meta.abstract_text.trim().to_string();
                    let wants_abstract = opts.sections.is_empty() || opts.sections.iter().any(|k| bare_title(k).starts_with("abstract") || bare_title(k) == "summary");
                    if abs.is_empty() {
                        cov.no_text += 1;
                        continue;
                    }
                    if !wants_abstract {
                        cov.section_missing += 1;
                        continue;
                    }
                    let text: Vec<char> = p.meta.abstract_text.chars().collect();
                    let mut lines = vec![];
                    let mut a = 0;
                    for (k, &c) in text.iter().enumerate() {
                        if c == '\n' {
                            lines.push((a, k));
                            a = k + 1;
                        }
                    }
                    lines.push((a, text.len()));
                    // lines trimmed of their spaces, so short ones read as they are
                    let lines: Vec<(usize, usize)> = lines
                        .into_iter()
                        .map(|(mut a, mut b)| {
                            while a < b && text[a].is_whitespace() {
                                a += 1;
                            }
                            while b > a && text[b - 1].is_whitespace() {
                                b -= 1;
                            }
                            (a, b)
                        })
                        .collect();
                    for (a, b) in segment(&text, &lines) {
                        found.push((String::new(), "Abstract".into(), PassageSource::Abstract, a, text[a..b].iter().collect()));
                    }
                    cov.abstract_only += 1;
                }
            }
            let mut chars: usize = found.iter().map(|f| f.4.chars().count()).sum();
            if chars > PAPER_BUDGET {
                let mut kept = 0;
                found.retain(|f| {
                    kept += f.4.chars().count();
                    kept <= PAPER_BUDGET
                });
                chars = found.iter().map(|f| f.4.chars().count()).sum();
                cov.cut_short.push(id.clone());
            }
            if cov.chars + chars > opts.text_budget {
                cov.over_budget.push(id.clone());
                if found.first().is_some_and(|f| f.2 == PassageSource::Abstract) {
                    cov.abstract_only -= 1;
                }
                continue;
            }
            cov.chars += chars;
            cov.searched += 1;
            let k = pool.papers.len();
            pool.papers.push(PaperInfo { id: p.id.clone(), title: p.meta.title.clone(), label: crate::outline::author_year(&p.meta) });
            for (sid, sec, source, start, text) in found {
                pool.push(k, &sid, &sec, source, start, text);
            }
        }
        cov.passages = pool.passages.len();

        // ---- rank every query over the whole pool
        let n = pool.passages.len() as f64;
        let avg = if pool.passages.is_empty() { 1.0 } else { (pool.passages.iter().map(|p| p.len as f64).sum::<f64>() / n).max(1.0) };
        let (k1, b) = (1.2, 0.75);
        let idf = |df: f64| ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
        let literal_texts: Vec<Vec<char>> = if queries.iter().any(|q| !q.phrases.is_empty() || !q.require_any.is_empty()) {
            pool.passages.iter().map(|p| literal(&p.text)).collect()
        } else {
            vec![]
        };
        let mut analyses: HashMap<usize, Analysis> = HashMap::new();
        let mut ranked: Vec<Ranked> = vec![];
        for q in queries {
            let mut qt: Vec<u32> = vec![];
            for t in search_terms(&q.text) {
                if let Some(&id) = pool.vocab.get(&t) {
                    if !qt.contains(&id) {
                        qt.push(id);
                    }
                }
            }
            let dfs: Vec<f64> = qt.iter().map(|&t| (0..pool.passages.len()).filter(|&i| pool.tf(i, t) > 0).count() as f64).collect();
            let phrases: Vec<Vec<char>> = q.phrases.iter().map(|p| literal(p)).filter(|p| !p.is_empty()).collect();
            let phrase_tf: Vec<Vec<usize>> = phrases.iter().map(|ph| literal_texts.iter().map(|h| count_expr(h, ph)).collect()).collect();
            let phrase_df: Vec<f64> = phrase_tf.iter().map(|v| v.iter().filter(|&&c| c > 0).count() as f64).collect();
            let need: Vec<Vec<char>> = q.require_any.iter().map(|e| literal(e)).filter(|e| !e.is_empty()).collect();
            let mut list: Vec<(f64, usize)> = vec![];
            for i in 0..pool.passages.len() {
                let len = pool.passages[i].len as f64;
                let sat = |tf: f64| tf * (k1 + 1.0) / (tf + k1 * (1.0 - b + b * len / avg));
                let mut s = 0.0;
                for (j, &t) in qt.iter().enumerate() {
                    let tf = pool.tf(i, t) as f64;
                    if tf > 0.0 {
                        s += idf(dfs[j]) * sat(tf);
                    }
                }
                for (j, tfs) in phrase_tf.iter().enumerate() {
                    if tfs[i] > 0 {
                        s += PHRASE_WEIGHT * idf(phrase_df[j]) * sat(tfs[i] as f64);
                    }
                }
                if s <= 0.0 {
                    continue;
                }
                if !need.is_empty() && !need.iter().any(|e| count_expr(&literal_texts[i], e) > 0) {
                    continue;
                }
                if !q.require_cues.is_empty() {
                    let an = analyses.entry(i).or_insert_with(|| pool.analyse(i));
                    let ok = an.cues.iter().any(|(c, si)| q.require_cues.contains(&c.kind) && (qt.is_empty() || qt.iter().any(|t| an.sentence_terms[*si].contains(t))));
                    if !ok {
                        continue;
                    }
                }
                list.push((s, i));
            }
            list.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            let rank = list.iter().enumerate().map(|(r, &(_, i))| (i, r + 1)).collect();
            ranked.push(Ranked { list, rank, terms: qt.into_iter().collect() });
        }

        // ---- select: by rank from the pools in turn, a place kept for cues when asked
        let limit = opts.limit.max(1);
        let per_paper = opts.per_paper.max(1);
        let mut chosen: Vec<(usize, &'static str)> = vec![];
        let mut taken: HashSet<usize> = HashSet::new();
        let mut from_paper: HashMap<usize, usize> = HashMap::new();
        let depth = ranked.iter().map(|r| r.list.len().min(POOL)).max().unwrap_or(0);
        let take = |i: usize, by: &'static str, chosen: &mut Vec<(usize, &'static str)>, taken: &mut HashSet<usize>, from_paper: &mut HashMap<usize, usize>| -> bool {
            let paper = pool.passages[i].paper;
            if taken.contains(&i) || from_paper.get(&paper).copied().unwrap_or(0) >= per_paper {
                return false;
            }
            taken.insert(i);
            *from_paper.entry(paper).or_default() += 1;
            chosen.push((i, by));
            true
        };
        let cue_places = if opts.cue_slots && limit >= 4 { limit / 4 } else { 0 };
        let by_rank = |upto: usize, chosen: &mut Vec<(usize, &'static str)>, taken: &mut HashSet<usize>, from_paper: &mut HashMap<usize, usize>| {
            'fill: for d in 0..depth {
                for r in &ranked {
                    if chosen.len() >= upto {
                        break 'fill;
                    }
                    if let Some(&(_, i)) = r.list.get(d) {
                        take(i, "rank", chosen, taken, from_paper);
                    }
                }
            }
        };
        by_rank(limit - cue_places, &mut chosen, &mut taken, &mut from_paper);
        if cue_places > 0 {
            // passages whose sentence with the query's words has a cue: papers not yet in the
            // list first, then any
            for new_papers_only in [true, false] {
                'cues: for d in 0..depth {
                    for r in &ranked {
                        if chosen.len() >= limit {
                            break 'cues;
                        }
                        let Some(&(_, i)) = r.list.get(d) else { continue };
                        if taken.contains(&i) || (new_papers_only && from_paper.contains_key(&pool.passages[i].paper)) {
                            continue;
                        }
                        let an = analyses.entry(i).or_insert_with(|| pool.analyse(i));
                        if an.cues.iter().any(|(_, si)| r.terms.iter().any(|t| an.sentence_terms[*si].contains(t))) {
                            take(i, "cue_slot", &mut chosen, &mut taken, &mut from_paper);
                        }
                    }
                }
            }
            by_rank(limit, &mut chosen, &mut taken, &mut from_paper);
        }

        // ---- the hits
        let mut hits = vec![];
        for &(i, by) in &chosen {
            let p = &pool.passages[i];
            let info = &pool.papers[p.paper];
            let chars: Vec<char> = p.text.chars().collect();
            let toks = raw_tokens(&chars);
            let lit = if literal_texts.is_empty() { vec![] } else { literal_texts[i].clone() };
            let mut matched = vec![];
            let mut all_terms: HashSet<u32> = HashSet::new();
            for (q, r) in queries.iter().zip(&ranked) {
                let Some(&rank) = r.rank.get(&i) else { continue };
                all_terms.extend(r.terms.iter().copied());
                let mut words: Vec<String> = vec![];
                for t in &toks {
                    if token_terms(t).iter().any(|x| pool.vocab.get(x).is_some_and(|id| r.terms.contains(id))) {
                        let w: String = chars[t.start..t.end].iter().collect();
                        if !words.contains(&w) && words.len() < 15 {
                            words.push(w);
                        }
                    }
                }
                let phrases = q.phrases.iter().filter(|ph| !lit.is_empty() && count_expr(&lit, &literal(ph)) > 0).cloned().collect();
                let score = r.list[rank - 1].0;
                matched.push(QueryMatch { id: q.id.clone(), rank, score: (score * 100.0).round() / 100.0, words, phrases });
            }
            let an = analyses.remove(&i).unwrap_or_else(|| pool.analyse(i));
            let cues = an
                .cues
                .iter()
                .map(|(c, si)| {
                    let (sa, sb) = an.sentences[*si];
                    Cue {
                        kind: c.kind,
                        text: chars[c.start..c.end].iter().collect(),
                        start: p.start + c.start,
                        end: p.start + c.end,
                        sentence_start: p.start + sa,
                        sentence_end: p.start + sb,
                        with_query_words: all_terms.iter().any(|t| an.sentence_terms[*si].contains(t)),
                    }
                })
                .collect();
            hits.push(PassageHit {
                paper_id: info.id.clone(),
                title: info.title.clone(),
                label: info.label.clone(),
                section_id: p.section_id.clone(),
                section: p.section.clone(),
                source: p.source,
                start: p.start,
                end: p.start + chars.len(),
                text: p.text.clone(),
                link: claims::passage_link(&info.id, &p.text),
                matched,
                cues,
                selected_by: by,
            });
        }
        let per_query: Vec<QueryCount> = queries
            .iter()
            .zip(&ranked)
            .map(|(q, r)| QueryCount { id: q.id.clone(), matched: r.list.len(), pool: r.list.len().min(POOL), returned: hits.iter().filter(|h| h.matched.iter().any(|m| m.id == q.id)).count() })
            .collect();
        let mut because = vec![];
        let distinct: HashSet<usize> = ranked.iter().flat_map(|r| r.list.iter().map(|x| x.1)).collect();
        if distinct.len() > hits.len() {
            // more matched than came back: the limit, else the cap per paper
            because.push(if hits.len() >= limit { "limit" } else { "per_paper" });
        }
        if !cov.over_budget.is_empty() {
            because.push("text_budget");
        }
        if !cov.cut_short.is_empty() {
            because.push("paper_budget");
        }
        Ok(PassageReport { hits, per_query, coverage: cov, truncated: !because.is_empty(), truncated_because: because })
    }

    /// The papers a search covers: `ids`, then a collection's (by id) and a tag's, in that
    /// order, each once.
    pub fn passage_scope(&self, ids: &[String], collection: Option<String>, tag: Option<String>) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut seen = HashSet::new();
        let mut add = |id: String| {
            if seen.insert(id.clone()) {
                out.push(id);
            }
        };
        for i in ids {
            add(i.clone());
        }
        if let Some(c) = collection {
            for p in self.full_papers(PaperFilter { collection: Some(c), ..Default::default() }, SortKey::Added) {
                add(p.id);
            }
        }
        if let Some(t) = tag {
            for p in self.full_papers(PaperFilter { tag: Some(t), ..Default::default() }, SortKey::Added) {
                add(p.id);
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "passages_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "passages_bench.rs"]
mod bench;
