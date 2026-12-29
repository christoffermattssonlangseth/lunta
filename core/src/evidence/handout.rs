//! **Check a handout against the highlights it draws on** (lunta-mcp's `audit_handout`): a
//! journal-club handout, or a student's synthesis, written in Markdown from the researcher's
//! highlights. Every quotation is bound to the highlight it is and the paper it is in, so a real
//! quotation credited to the wrong paper doesn't pass (as it would when quotes are only checked to
//! be some highlight, `outline::check`).
//!
//! Read in the handout: quotations in “curly” or "straight" quotes and blockquotes (`> …`), and
//! the citation each one has: the first after it in its paragraph, else the last before it —
//! Lunta links (`[Smith 2019](lunta://open?id=…&highlight=…)`, as Outline from Highlights writes
//! them), Pandoc keys (`[@smith2019]`) and author–year citations, found in the library only.
//! Reported:
//! - altered quotes: nearly a highlight, with the highlight's own words to quote instead;
//! - wrong sources: a highlight's words credited to another paper (or another highlight);
//! - unmarked notes: the researcher's note quoted as if it were the paper's words, or written
//!   into the text without being marked as a note ("Note:");
//! - missing sources: a quotation without a citation, or with one that isn't a library paper;
//! - not in highlights: a quotation that is none of the highlights it was checked against.
//!
//! Local only, in memory.

use crate::evidence::manuscript::{CiteRef, Format, Manuscript, Resolver};
use crate::evidence::quotes::{find_quote, QuoteStatus};
use crate::model::*;
use crate::Library;
use serde::Serialize;
use std::collections::HashMap;

/// A quotation in the handout and the citation it has.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct HandoutQuote {
    pub line: u32,
    pub quote: String,
    /// The citation as written ("" when it has none).
    pub cited_as: String,
    pub paper_id: Option<String>,
    pub highlight_id: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct VerifiedQuote {
    pub at: HandoutQuote,
    pub highlight_id: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct AlteredQuote {
    pub at: HandoutQuote,
    pub highlight_id: String,
    pub paper_id: String,
    /// The highlight's words, to quote instead.
    pub highlight_text: String,
    pub similarity: f64,
    pub differences: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct WrongSource {
    pub at: HandoutQuote,
    /// The highlight the words are, and its paper.
    pub highlight_id: String,
    pub paper_id: String,
    pub paper_title: String,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct UnmarkedNote {
    pub line: u32,
    pub text: String,
    pub highlight_id: String,
    pub paper_id: String,
    /// "quoted": in quotation marks, as if the paper's words; "unmarked": in the text, not marked
    /// as a note.
    pub how: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MissingSource {
    pub at: HandoutQuote,
    pub why: String,
    /// The highlight the words are, if they are one (its paper is the source to give).
    pub highlight_id: Option<String>,
    pub paper_id: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct NotHighlighted {
    pub at: HandoutQuote,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct HandoutAudit {
    pub quotes_checked: usize,
    pub highlights_compared: usize,
    pub verified: Vec<VerifiedQuote>,
    pub altered_quotes: Vec<AlteredQuote>,
    pub wrong_sources: Vec<WrongSource>,
    pub unmarked_notes: Vec<UnmarkedNote>,
    pub missing_sources: Vec<MissingSource>,
    pub not_in_highlights: Vec<NotHighlighted>,
    /// Allowed highlight ids that aren't highlights here.
    pub unknown_highlight_ids: Vec<String>,
}

/// A citation in a block: where it starts (characters), and what it names.
struct Source {
    at: usize,
    written: String,
    cite: Option<CiteRef>,
    highlight: Option<String>,
}

/// A block of the handout: a paragraph or a blockquote, its lines joined.
struct Block {
    line: u32,
    text: String,
    quoted: bool,
}

fn blocks(md: &str) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    let mut cur: Option<Block> = None;
    let mut fenced = false;
    for (i, raw) in md.lines().enumerate() {
        let l = raw.trim();
        if l.starts_with("```") || l.starts_with("~~~") {
            fenced = !fenced;
            out.extend(cur.take());
            continue;
        }
        if fenced || l.is_empty() || l.starts_with('#') {
            out.extend(cur.take());
            continue;
        }
        let (quoted, body) = match l.strip_prefix('>') {
            Some(b) => (true, b.trim()),
            None => (false, l),
        };
        // a list item starts a block of its own
        let item = !quoted && super::re!(r"^(?:[-*+]|\d+[.)])\s").is_match(body);
        match cur.as_mut() {
            Some(b) if b.quoted == quoted && !item => {
                b.text.push(' ');
                b.text.push_str(body);
            }
            _ => {
                out.extend(cur.take());
                cur = Some(Block { line: i as u32 + 1, text: body.to_string(), quoted });
            }
        }
    }
    out.extend(cur);
    out
}

fn char_at(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// UTF-16 offset to characters.
fn char_of_utf16(text: &str, u: u32) -> usize {
    let mut n = 0u32;
    for (i, c) in text.chars().enumerate() {
        if n >= u {
            return i;
        }
        n += c.len_utf16() as u32;
    }
    text.chars().count()
}

fn sources(text: &str) -> Vec<Source> {
    let mut out: Vec<Source> = vec![];
    let link = super::re!(r"\[([^\]\n]*)\]\(lunta://open\?id=([A-Za-z0-9\-]+)(?:&(?:amp;)?highlight=([A-Za-z0-9\-]+))?[^)\s]*\)");
    let mut taken: Vec<(usize, usize)> = vec![];
    for c in link.captures_iter(text) {
        let m = c.get(0).unwrap();
        taken.push((m.start(), m.end()));
        out.push(Source { at: char_at(text, m.start()), written: c[1].to_string(), cite: Some(CiteRef::Id(c[2].to_string())), highlight: c.get(3).map(|h| h.as_str().to_string()) });
    }
    let key = super::re!(r"(?:^|[\[\s;(])@([A-Za-z0-9_][A-Za-z0-9_:.\-+/]*[A-Za-z0-9_]|[A-Za-z0-9_])");
    for c in key.captures_iter(text) {
        let m = c.get(1).unwrap();
        if taken.iter().any(|(a, b)| m.start() >= *a && m.start() < *b) {
            continue;
        }
        out.push(Source { at: char_at(text, m.start()), written: format!("@{}", &c[1]), cite: Some(CiteRef::Key(c[1].to_string())), highlight: None });
    }
    for p in crate::placeholders::find_placeholders(text.to_string()) {
        let at = char_of_utf16(text, p.start);
        if taken.iter().any(|(a, b)| at >= char_at(text, *a) && at < char_at(text, *b)) || p.text.contains('@') {
            continue;
        }
        for c in p.cites {
            out.push(Source { at, written: c.text.clone(), cite: Some(CiteRef::AuthorYear(c)), highlight: None });
        }
    }
    out.sort_by_key(|s| s.at);
    out
}

/// The quotations of a block: [start, end) in characters and the words.
fn quotations(b: &Block) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    let words = |s: &str| s.split_whitespace().count();
    for re in [super::re!(r"“([^”]+)”"), super::re!(r#""([^"]+)""#)] {
        for c in re.captures_iter(&b.text) {
            let m = c.get(1).unwrap();
            if words(m.as_str()) >= 3 {
                out.push((char_at(&b.text, m.start()), char_at(&b.text, m.end()), m.as_str().trim().to_string()));
            }
        }
    }
    if b.quoted && out.is_empty() {
        // the blockquote itself, without its citations and any "— Smith 2019" after it
        let t = super::re!(r"\[[^\]\n]*\]\(lunta://[^)\s]*\)|\[[^\]\n]*@[^\]\n]*\]|\s[—–-]{1,2}\s.*$").replace_all(&b.text, "");
        let t = super::re!(r"\([^()]*\d{4}[a-z]?\)\s*$").replace(t.trim(), "");
        let t = t.trim().trim_matches(|c: char| c == '"' || c == '“' || c == '”').trim().to_string();
        if words(&t) >= 3 {
            out.push((0, b.text.chars().count(), t));
        }
    }
    out.sort_by_key(|q| q.0);
    out
}

fn is_found(s: QuoteStatus) -> bool {
    s != QuoteStatus::NotFound
}

impl Library {
    /// Checks a handout's quotations against highlights (see the module's notes): `allowed`, the
    /// highlight ids the handout may draw on (empty: every highlight in the library).
    pub fn audit_handout(&self, markdown: &str, allowed: &[String]) -> HandoutAudit {
        let all = self.find_annotations(Default::default());
        let mut out = HandoutAudit::default();
        let pool: Vec<Annotation> = if allowed.is_empty() {
            all.clone()
        } else {
            out.unknown_highlight_ids = allowed.iter().filter(|id| !all.iter().any(|a| &a.id == *id)).cloned().collect();
            all.iter().filter(|a| allowed.contains(&a.id)).cloned().collect()
        };
        out.highlights_compared = pool.len();
        let titles: HashMap<String, String> = pool.iter().filter_map(|a| self.paper(a.paper_id.clone()).map(|p| (a.paper_id.clone(), p.meta.title))).collect();
        let title = |id: &str| titles.get(id).cloned().unwrap_or_default();
        let empty = Manuscript { format: Format::Markdown, claims: vec![], references: vec![], sources: Default::default() };
        let mut resolver = Resolver::new(self, &empty, "");
        let marked_note = super::re!(r"(?i)\bnote\b\s*\*?:|\*note\*");
        for b in blocks(markdown) {
            let srcs = sources(&b.text);
            let qs = quotations(&b);
            // the researcher's notes in the text outside the quotations, not marked as notes
            let mut outside: String = b.text.chars().collect();
            for (s, e, _) in qs.iter().rev() {
                let chars: Vec<char> = outside.chars().collect();
                outside = chars[..*s].iter().chain(std::iter::once(&' ')).chain(chars[(*e).min(chars.len())..].iter()).collect();
            }
            if !marked_note.is_match(&b.text) {
                for a in pool.iter().filter(|a| a.note.split_whitespace().count() >= 6) {
                    let m = find_quote(&a.note, &outside);
                    if m.status == QuoteStatus::Exact || (m.status == QuoteStatus::Near && m.similarity >= 0.9) {
                        out.unmarked_notes.push(UnmarkedNote { line: b.line, text: m.actual, highlight_id: a.id.clone(), paper_id: a.paper_id.clone(), how: "unmarked".into() });
                    }
                }
            }
            for (start, end, quote) in qs {
                out.quotes_checked += 1;
                let src = srcs.iter().find(|s| s.at >= end).or_else(|| srcs.iter().rev().find(|s| s.at < start));
                let (cited_as, paper_id, highlight_id) = match src {
                    Some(s) => {
                        let pid = s.cite.as_ref().and_then(|c| resolver.resolve(c).paper_id);
                        (s.written.clone(), pid, s.highlight.clone())
                    }
                    None => (String::new(), None, None),
                };
                let at = HandoutQuote { line: b.line, quote: quote.clone(), cited_as: cited_as.clone(), paper_id: paper_id.clone(), highlight_id: highlight_id.clone() };
                let matches: Vec<(&Annotation, crate::evidence::quotes::QuoteMatch)> =
                    pool.iter().filter(|a| !a.quote.trim().is_empty()).map(|a| (a, find_quote(&quote, &a.quote))).filter(|(_, m)| is_found(m.status)).collect();
                // the researcher's note, quoted as if the paper's (words no highlight has)
                if matches.is_empty() {
                    if let Some((a, m)) = pool.iter().filter(|a| !a.note.trim().is_empty()).map(|a| (a, find_quote(&quote, &a.note))).find(|(_, m)| m.status == QuoteStatus::Exact || (m.status == QuoteStatus::Near && m.similarity >= 0.8)) {
                        out.unmarked_notes.push(UnmarkedNote { line: b.line, text: m.actual, highlight_id: a.id.clone(), paper_id: a.paper_id.clone(), how: "quoted".into() });
                        continue;
                    }
                }
                let exact: Vec<&(&Annotation, _)> = matches.iter().filter(|(_, m)| m.status == QuoteStatus::Exact).collect();
                let best_near = matches.iter().filter(|(_, m)| m.status == QuoteStatus::Near).max_by(|x, y| x.1.similarity.partial_cmp(&y.1.similarity).unwrap_or(std::cmp::Ordering::Equal));
                let altered = |a: &Annotation, m: &crate::evidence::quotes::QuoteMatch, at: &HandoutQuote| AlteredQuote {
                    at: at.clone(),
                    highlight_id: a.id.clone(),
                    paper_id: a.paper_id.clone(),
                    highlight_text: m.actual.clone(),
                    similarity: m.similarity,
                    differences: m.differences.clone(),
                };
                if src.is_none() || paper_id.is_none() {
                    let hit = exact.first().map(|(a, _)| *a).or(best_near.map(|(a, _)| *a));
                    let why = if src.is_none() {
                        "a quotation without a citation".to_string()
                    } else if highlight_id.is_some() || matches!(src.and_then(|s| s.cite.as_ref()), Some(CiteRef::Id(_))) {
                        format!("its citation ({cited_as}) is a Lunta link to a paper that isn't in this library")
                    } else {
                        format!("its citation ({cited_as}) isn't a paper in the library")
                    };
                    out.missing_sources.push(MissingSource { at: at.clone(), why, highlight_id: hit.map(|a| a.id.clone()), paper_id: hit.map(|a| a.paper_id.clone()) });
                    if let Some((a, m)) = best_near.filter(|_| exact.is_empty()) {
                        out.altered_quotes.push(altered(a, m, &at));
                    }
                    continue;
                }
                let pid = paper_id.clone().unwrap_or_default();
                // a link to one highlight
                if let Some(hid) = &highlight_id {
                    match pool.iter().find(|a| &a.id == hid) {
                        Some(h) => {
                            let m = find_quote(&quote, &h.quote);
                            match m.status {
                                QuoteStatus::Exact => out.verified.push(VerifiedQuote { at: at.clone(), highlight_id: hid.clone() }),
                                QuoteStatus::Near => out.altered_quotes.push(altered(h, &m, &at)),
                                QuoteStatus::NotFound => match exact.first() {
                                    Some((o, _)) => out.wrong_sources.push(WrongSource {
                                        at: at.clone(),
                                        highlight_id: o.id.clone(),
                                        paper_id: o.paper_id.clone(),
                                        paper_title: title(&o.paper_id),
                                        why: if o.paper_id == pid { "the link points to another highlight of the same paper".into() } else { "the words are a highlight in another paper than the one cited".into() },
                                    }),
                                    None => out.not_in_highlights.push(NotHighlighted { at: at.clone(), why: "the linked highlight doesn't have these words, and no other highlight does".into() }),
                                },
                            }
                        }
                        None => out.not_in_highlights.push(NotHighlighted {
                            at: at.clone(),
                            why: if all.iter().any(|a| &a.id == hid) { "the linked highlight isn't one of the allowed highlights".into() } else { "the linked highlight isn't in the library".into() },
                        }),
                    }
                    continue;
                }
                if let Some((a, _)) = exact.iter().find(|(a, _)| a.paper_id == pid) {
                    out.verified.push(VerifiedQuote { at: at.clone(), highlight_id: a.id.clone() });
                } else if let Some((o, _)) = exact.first() {
                    out.wrong_sources.push(WrongSource {
                        at: at.clone(),
                        highlight_id: o.id.clone(),
                        paper_id: o.paper_id.clone(),
                        paper_title: title(&o.paper_id),
                        why: format!("the words are a highlight in “{}”, not in the paper cited", title(&o.paper_id)),
                    });
                } else if let Some((a, m)) = best_near {
                    out.altered_quotes.push(altered(a, m, &at));
                    if a.paper_id != pid {
                        out.wrong_sources.push(WrongSource {
                            at: at.clone(),
                            highlight_id: a.id.clone(),
                            paper_id: a.paper_id.clone(),
                            paper_title: title(&a.paper_id),
                            why: format!("the words are nearly a highlight in “{}”, not in the paper cited", title(&a.paper_id)),
                        });
                    }
                } else {
                    out.not_in_highlights.push(NotHighlighted {
                        at: at.clone(),
                        why: if allowed.is_empty() { "no highlight has these words".into() } else { "none of the allowed highlights has these words".into() },
                    });
                }
            }
        }
        out
    }
}
