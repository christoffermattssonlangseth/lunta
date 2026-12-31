//! **Trace a claim, one citation hop** (lunta-mcp's `cited_references`): the references a passage
//! of a paper cites, each resolved to its reference-list entry and, when the library has it, to
//! the library's paper. The agent follows the sources hop by hop (the Trace prompt); this is the
//! one step it can't do well itself.
//!
//! - The passage is located once and uniquely, as a highlight would be (`highlight::locate`,
//!   with `before` for repeats), in the text a highlight is anchored in: the reading view's DOM
//!   text ([`highlight::dom_walk`], which also collects the in-page links and the reference
//!   entries they point to, by the reader's rule), else fulltext.txt.
//! - Citations count when they belong to a sentence the passage overlaps, by `claims`' sentence
//!   rules: a numeric citation after the full stop is the sentence's, and the passage is widened
//!   to its whole sentences within its block, so a trailing marker the selection left out is
//!   still found. `in_selection` says whether the marker itself was selected.
//! - A marker is resolved by its link to the reference list (`resolved_by` "link"; grouped
//!   numbers and ranges such as "3–5", whose link names only the first, by number), else by its
//!   number in the reference list or by first author and year ("number", "author and year": the
//!   only way for a paper without a reading view, or one whose reading view has no links).
//! - An entry is matched to the library by DOI, else by title with first author and year
//!   (`matched_by`). Several fitting papers, or one with a different DOI, are `candidates`,
//!   never a silent choice.
//!
//! Local only, no network and no model. Papers kept away from AI aren't in an agent's library
//! (`Library::open_for_agent`), so they are never resolved to or listed.

use super::citing::{bracket_numbers, entry_number, glued_numbers};
use super::manuscript::{find_cites, numbers, CiteRef};
use super::{from_plain, re};
use crate::claims::{citation_sentence, mask_citations, passage_link};
use crate::highlight::{self, DomText};
use crate::model::*;
use crate::placeholders::PlaceholderCite;
use crate::refcite::{citation_at, fold, title_in, Citation};
use crate::{metadata, Library};
use serde::Serialize;

/// What `cited_references` finds for a passage.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CitedReferences {
    pub paper_id: String,
    /// The passage widened to its whole sentences (in its block), citations included, as written.
    pub sentence: String,
    /// The passage as the paper has it (where it was located).
    pub selection: String,
    /// "reading_view" (the reading view's text, with its links) or "full_text".
    pub text: &'static str,
    /// The citations of the sentence(s), in reading order.
    pub markers: Vec<TraceMarker>,
    /// Citations that couldn't be taken to a reference-list entry.
    pub unresolved: Vec<UnresolvedCite>,
    /// The cited papers that are in the library, once each.
    pub library: Vec<LibraryPaper>,
    /// Cited entries not in the library (and with no candidate there), once each.
    pub missing: Vec<MissingSource>,
    /// The paper's reading view is in iCloud or Google Drive, not on this device: traced in its
    /// full text, but a highlight can't be saved in it until it is downloaded (open it in Lunta).
    pub needs_download: bool,
    /// Entries in the paper's reference list.
    pub reference_list: usize,
    /// lunta://open?… : the paper at the sentence.
    pub open_in_app: String,
}

/// One citation as written ("[3–5]", a superscript "12", "Smith et al., 2019").
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TraceMarker {
    pub text: String,
    /// [start, end) in characters of `CitedReferences::sentence`.
    pub start: usize,
    pub end: usize,
    /// Whether the marker is inside the selection (else it is the sentence's, e.g. after its full stop).
    pub in_selection: bool,
    /// "link", "link and number", "number" or "author and year".
    pub resolved_by: &'static str,
    pub references: Vec<TraceRef>,
}

/// A reference-list entry a marker cites.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TraceRef {
    pub number: Option<u32>,
    pub entry: String,
    pub doi: Option<String>,
    /// The library's paper, when exactly one fits.
    pub library_id: Option<String>,
    /// "DOI", "title, first author and year", or why it is only `candidates`.
    pub matched_by: Option<String>,
    /// Library papers it may be, when not exactly one.
    pub candidates: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UnresolvedCite {
    pub marker: String,
    pub why: String,
    /// Library papers it may be (by author and year).
    pub candidates: Vec<String>,
}

/// A cited paper in the library, and whether its text can be read and highlighted here.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LibraryPaper {
    pub id: String,
    pub title: String,
    pub label: String,
    /// "reading_view", "full_text", "abstract_only" or "none".
    pub text: &'static str,
    /// Its reading view is in iCloud or Google Drive: a highlight waits until it's downloaded.
    pub needs_download: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MissingSource {
    pub number: Option<u32>,
    pub entry: String,
    pub doi: Option<String>,
}

/// A reference-list entry of the traced paper.
#[derive(Clone, Debug)]
struct Entry {
    number: u32,
    text: String,
}

/// A citation found in a block: [start, end) in characters of the block.
#[derive(Clone, Debug)]
struct Found {
    start: usize,
    end: usize,
    what: Cited,
}

#[derive(Clone, Debug)]
enum Cited {
    /// Links into the reference list: (entry index, the link's text), and the text between links.
    Links(Vec<(usize, String)>, Vec<String>),
    Numbers(Vec<u32>),
    AuthorYear(PlaceholderCite),
}

/// Quotes made of pieces joined by an ellipsis aren't one place in the paper.
fn joined_by_ellipsis(q: &str) -> bool {
    q.contains('…') || q.contains("...") || q.contains(". . .")
}

/// An entry's text without the link labels some pages put in each ("OpenUrl", "CrossRef",
/// "PubMed", "Google Scholar", "↵"), whitespace as single spaces.
fn clean_entry(s: &str) -> String {
    let t = re!(r"(?:↵|↩|\bOpenUrl\b|\bCrossRef\b|\bCrossref\b|\bPubMed\b|\bGoogle Scholar\b|\bWeb of Science\b|\bAbstract/FREE Full Text\b|\bFREE Full Text\b|\bPMC free article\b)").replace_all(s, " ");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A PDF's reference list as text, its entries wrapped over lines or run together in one
/// paragraph: cut again where "1. ", "2. ", "3. " … start, when at least three do in order.
fn numbered_entries(lines: &[String]) -> Vec<String> {
    let all = lines.join(" ");
    let mut cuts = vec![];
    let mut want = 1u32;
    for m in re!(r"(?:^|\s)\[?(\d{1,4})[.\]]\s+\p{Lu}").captures_iter(&all) {
        let n: u32 = m[1].parse().unwrap_or(0);
        if n == want {
            cuts.push(m.get(1).unwrap().start() - if all[..m.get(1).unwrap().start()].ends_with('[') { 1 } else { 0 });
            want += 1;
        }
    }
    if cuts.len() < 3 || cuts.len() <= lines.len() / 2 {
        return lines.to_vec();
    }
    cuts.push(all.len());
    let mut out: Vec<String> = cuts.windows(2).map(|w| all[w[0]..w[1]].trim().to_string()).collect();
    // what comes before entry 1 (a heading run in) is left out
    out.retain(|e| !e.is_empty());
    out
}

/// Block edges for a plain text (a paragraph per line).
fn line_blocks(text: &str) -> Vec<usize> {
    let mut v = vec![0];
    for (i, _) in text.match_indices('\n') {
        v.push(i);
        v.push(i + 1);
    }
    v.push(text.len());
    v
}

/// The blocks [start, end) (bytes) the range [s, e) runs through.
fn segments(text: &str, blocks: &[usize], s: usize, e: usize) -> Vec<(usize, usize)> {
    let mut edges: Vec<usize> = std::iter::once(0).chain(blocks.iter().copied()).chain(std::iter::once(text.len())).filter(|&x| x <= text.len()).collect();
    edges.sort_unstable();
    edges.dedup();
    edges.windows(2).map(|w| (w[0], w[1])).filter(|&(a, b)| a < e.max(s + 1) && b > s && !text[a..b].trim().is_empty()).collect()
}

fn char_at(seg: &str, byte: usize) -> usize {
    seg[..byte.min(seg.len())].chars().count()
}

fn utf16(chars: &[char], c: usize) -> usize {
    chars[..c.min(chars.len())].iter().map(|x| x.len_utf16()).sum()
}

/// Finds the library's papers a reference-list entry names.
struct Identifier<'a> {
    lib: &'a Library,
    skip: String,
    papers: Vec<(Paper, String, String)>, // (paper, first author's family name folded, year)
}

impl<'a> Identifier<'a> {
    fn new(lib: &'a Library, skip: &str) -> Self {
        let papers = lib
            .full_papers(PaperFilter::default(), SortKey::Added)
            .into_iter()
            .filter(|p| p.id != skip && p.meta.title.split_whitespace().count() >= 2)
            .map(|p| {
                let fam = p.meta.authors.first().map(|a| fold(&crate::export::split_name(a).0)).unwrap_or_default();
                let y = p.meta.year();
                (p, fam, y)
            })
            .collect();
        Identifier { lib, skip: skip.to_string(), papers }
    }

    fn identify(&self, number: Option<u32>, entry: &str) -> TraceRef {
        let doi = metadata::doi_in(entry).map(|d| metadata::normalize_doi(&d)).filter(|d| !d.is_empty());
        let mut r = TraceRef { number, entry: entry.to_string(), doi: doi.clone(), library_id: None, matched_by: None, candidates: vec![] };
        if let Some(d) = &doi {
            if let Some(p) = self.lib.find_by_doi(d.clone()).filter(|p| p.id != self.skip) {
                r.library_id = Some(p.id);
                r.matched_by = Some("DOI".into());
                return r;
            }
        }
        let low = fold(entry);
        let fits: Vec<&Paper> = self
            .papers
            .iter()
            .filter(|(p, fam, y)| (fam.is_empty() || low.contains(fam.as_str())) && (y.is_empty() || entry.contains(y.as_str())) && title_in(entry, &p.meta.title))
            .map(|(p, _, _)| p)
            .collect();
        // an entry with a DOI the fitting paper doesn't have: a different work (a preprint and its article?)
        let other_doi = |p: &Paper| {
            let pd = metadata::normalize_doi(&p.meta.doi);
            doi.as_ref().is_some_and(|d| !pd.is_empty() && &pd != d)
        };
        match fits.as_slice() {
            [] => {}
            [p] if !other_doi(p) => {
                r.library_id = Some(p.id.clone());
                r.matched_by = Some("title, first author and year".into());
            }
            [p] => {
                r.candidates = vec![p.id.clone()];
                r.matched_by = Some("title, first author and year, but the paper in the library has another DOI".into());
            }
            many => {
                r.candidates = many.iter().take(5).map(|p| p.id.clone()).collect();
                r.matched_by = Some(format!("{} papers in the library fit its title, first author and year: see candidates", many.len()));
            }
        }
        r
    }
}

/// Does the paper cite by number (three bracketed numbers, or many superscript-like ones), as
/// `citing::cites_in` decides; (bracketed, superscripts).
fn cites_by_number(lines: &[&str]) -> (bool, bool) {
    let brackets: usize = lines.iter().map(|l| bracket_numbers(l).len()).sum();
    let mut glued = 0;
    for l in lines {
        let g = glued_numbers(l);
        if g.is_empty() {
            continue;
        }
        let chars: Vec<char> = l.chars().collect();
        glued += g.iter().filter(|(a, _)| matches!(citation_at(l, utf16(&chars, *a)), Some(Citation::Numbers(_)))).count();
        if glued >= 10 {
            break;
        }
    }
    (brackets >= 3 || glued >= 10, glued >= 10)
}

/// Citations typed as text in a block (no links): numbers in brackets or superscript-like, and
/// first author and year.
fn typed_citations(seg: &str, numeric: (bool, bool)) -> Vec<Found> {
    let mut out: Vec<Found> = vec![];
    let push = |out: &mut Vec<Found>, f: Found| {
        if f.start < f.end && !out.iter().any(|o| f.start < o.end && o.start < f.end) {
            out.push(f);
        }
    };
    // [3], [1–4, 7] and author–year, as a manuscript's are read
    for s in find_cites(seg, false, &[]) {
        let ns: Vec<u32> = s.refs.iter().filter_map(|r| if let CiteRef::Number(n) = r { Some(*n) } else { None }).collect();
        if !ns.is_empty() {
            push(&mut out, Found { start: s.start, end: s.end, what: Cited::Numbers(ns) });
        } else if !out.iter().any(|o| s.start < o.end && o.start < s.end) {
            // a group "(Smith 2019; Lee 2020)": a work each, at the same place (one marker)
            for r in &s.refs {
                if let CiteRef::AuthorYear(c) = r {
                    out.push(Found { start: s.start, end: s.end, what: Cited::AuthorYear(c.clone()) });
                }
            }
        }
    }
    if numeric.0 {
        let chars: Vec<char> = seg.chars().collect();
        let mut cands = bracket_numbers(seg);
        if numeric.1 {
            cands.extend(glued_numbers(seg));
        }
        for (a, b) in cands {
            let at = (a..b).find(|&i| chars[i].is_ascii_digit()).unwrap_or(a);
            if let Some(Citation::Numbers(_)) = citation_at(seg, utf16(&chars, at)) {
                let written: String = chars[a..b].iter().collect();
                let ns = numbers(&written);
                if !ns.is_empty() {
                    push(&mut out, Found { start: a, end: b, what: Cited::Numbers(ns) });
                }
            }
        }
    }
    out.sort_by_key(|f| f.start);
    out
}

/// The in-page links of a block that point into the reference list, grouped: links separated only
/// by commas, semicolons, dashes, spaces or brackets are one citation ("[1]–[4]", "1,2").
fn linked_citations(d: &DomText, bs: usize, be: usize) -> Vec<Found> {
    let seg = &d.text[bs..be];
    let links: Vec<(usize, usize, usize)> = d
        .links
        .iter()
        .filter(|l| l.start >= bs && l.end <= be && l.end > l.start)
        .filter_map(|l| d.ref_ids.get(&l.target).map(|&i| (l.start - bs, l.end - bs, i)))
        .collect();
    let mut out: Vec<Found> = vec![];
    let mut last_end: Option<usize> = None;
    for (a, b, i) in links {
        let text = seg[a..b].to_string();
        let joined = last_end.is_some_and(|e| e <= a && a - e <= 6 && seg[e..a].chars().all(|c| c.is_whitespace() || ",;–—-[]()".contains(c)));
        let mut grouped = false;
        if joined {
            if let Some(Found { end, what: Cited::Links(v, seps), .. }) = out.last_mut() {
                seps.push(seg[last_end.unwrap()..a].to_string());
                v.push((i, text.clone()));
                *end = char_at(seg, b);
                grouped = true;
            }
        }
        if !grouped {
            out.push(Found { start: char_at(seg, a), end: char_at(seg, b), what: Cited::Links(vec![(i, text)], vec![]) });
        }
        last_end = Some(b);
    }
    out
}

/// Whitespace runs as single spaces; with each character's place in the result.
fn squashed(chars: &[char]) -> (String, Vec<usize>) {
    let mut out = String::new();
    let mut n = 0usize;
    let mut map = Vec::with_capacity(chars.len() + 1);
    let mut space = false;
    for &c in chars {
        if c.is_whitespace() {
            map.push(n);
            if !space && n > 0 {
                out.push(' ');
                n += 1;
            }
            space = true;
        } else {
            map.push(n);
            out.push(c);
            n += 1;
            space = false;
        }
    }
    map.push(n);
    while out.ends_with(' ') {
        out.pop();
    }
    (out, map)
}

impl Library {
    /// The references the passage `quote` of paper `id` cites (see the module's notes). `before`:
    /// a few words just before the passage, when it occurs more than once. Errors when the
    /// passage isn't found, occurs more than once, or is pieces joined by an ellipsis.
    pub fn cited_references(&self, id: &str, quote: &str, before: Option<&str>) -> Result<CitedReferences> {
        let p = self.paper(id.to_string()).ok_or_else(|| CoreError::NotFound(format!("no paper with id {id}")))?;
        if joined_by_ellipsis(quote) {
            return Err(CoreError::Invalid("quote one contiguous passage (no \"…\" joining pieces): the sentence, or the part of it you are tracing".into()));
        }
        // the text a highlight is anchored in (`anchor_highlight`)
        let (d, kind, needs_download) = if self.file_path(id.to_string(), FileKind::Epub).is_some() {
            let book = self.open_epub(id.to_string())?;
            (highlight::dom_walk(&std::fs::read_to_string(&book.combined)?, true), "reading_view", false)
        } else if let Some(ft) = self.file_path(id.to_string(), FileKind::Fulltext) {
            let text = std::fs::read_to_string(ft)?;
            let blocks = line_blocks(&text);
            (DomText { text, blocks, ..Default::default() }, "full_text", p.has_epub)
        } else if p.has_epub {
            return Err(CoreError::NotFound("the paper's reading view isn't downloaded on this device yet (it's in iCloud or Google Drive), and it has no full text here: open the paper in Lunta, then try again".into()));
        } else {
            return Err(CoreError::NotFound("the paper has no reading view or full text on this device".into()));
        };
        let (qs, qe) = highlight::locate(&d.text, quote, before.filter(|b| !b.trim().is_empty()))?;
        // the reference list
        let entries: Vec<Entry> = if kind == "reading_view" {
            d.refs.iter().map(|r| clean_entry(&d.text[r.start..r.end])).zip(d.refs.iter()).map(|(t, r)| Entry { number: entry_number(&t, r.ordinal), text: t }).collect()
        } else {
            let lines: Vec<String> = from_plain(&d.text).sections.iter().filter(|s| s.is_reference_list()).flat_map(|s| s.lines.clone()).collect();
            numbered_entries(&lines).into_iter().enumerate().map(|(i, t)| Entry { number: entry_number(&t, i), text: clean_entry(&t) }).collect()
        };
        let by_number = |n: u32| entries.iter().position(|e| e.number == n);
        let ident = Identifier::new(self, id);
        let mut numeric: Option<(bool, bool)> = None;
        let mut out = CitedReferences {
            paper_id: id.to_string(),
            sentence: String::new(),
            selection: d.text[qs..qe].to_string(),
            text: kind,
            markers: vec![],
            unresolved: vec![],
            library: vec![],
            missing: vec![],
            needs_download,
            reference_list: entries.len(),
            open_in_app: String::new(),
        };
        for (bs, be) in segments(&d.text, &d.blocks, qs, qe) {
            let seg = &d.text[bs..be];
            let chars: Vec<char> = seg.chars().collect();
            let (qcs, qce) = (char_at(seg, qs.max(bs) - bs), char_at(seg, qe.min(be) - bs));
            let mut found = if kind == "reading_view" { linked_citations(&d, bs, be) } else { vec![] };
            if found.is_empty() {
                let n = *numeric.get_or_insert_with(|| {
                    let segs: Vec<&str> = segments(&d.text, &d.blocks, 0, d.text.len()).into_iter().map(|(a, b)| &d.text[a..b]).collect();
                    cites_by_number(&segs)
                });
                found = typed_citations(seg, n);
            }
            let spans: Vec<(usize, usize)> = found.iter().map(|f| (f.start, f.end)).collect();
            let m = mask_citations(&chars, &spans);
            // the sentences the selection overlaps, and the citations that are theirs
            let mut lo = qcs;
            let mut hi = qce;
            for &(a, b) in &m.bounds {
                if a < qce.max(qcs + 1) && b > qcs {
                    lo = lo.min(a);
                    hi = hi.max(b);
                }
            }
            let mut kept: Vec<(usize, &Found)> = vec![];
            for (i, f) in found.iter().enumerate() {
                let Some(cs) = citation_sentence(&chars, &m, f.start, f.end) else { continue };
                if cs.shown_from < qce.max(qcs + 1) && cs.end > qcs {
                    lo = lo.min(cs.shown_from).min(f.start);
                    hi = hi.max(cs.end).max(f.end);
                    kept.push((i, f));
                }
            }
            hi = hi.min(chars.len());
            let (sentence, map) = squashed(&chars[lo..hi]);
            let shift = if out.sentence.is_empty() { 0 } else { out.sentence.chars().count() + 1 };
            if !sentence.is_empty() {
                if !out.sentence.is_empty() {
                    out.sentence.push(' ');
                }
                out.sentence.push_str(&sentence);
            }
            for (_, f) in kept {
                let written: String = chars[f.start..f.end].iter().collect();
                let in_selection = f.start < qce && f.end > qcs;
                let (start, end) = (shift + map[f.start - lo], shift + map[(f.end - lo).min(map.len() - 1)]);
                let mut marker = TraceMarker { text: written.trim().to_string(), start, end, in_selection, resolved_by: "number", references: vec![] };
                let add = |marker: &mut TraceMarker, e: usize| {
                    if !marker.references.iter().any(|r| r.entry == entries[e].text) {
                        marker.references.push(ident.identify(Some(entries[e].number), &entries[e].text));
                    }
                };
                match &f.what {
                    Cited::Links(links, seps) => {
                        marker.resolved_by = "link";
                        for (k, (e, text)) in links.iter().enumerate() {
                            // a range between two links ("[1]–[4]"): the numbers between, by number
                            if k > 0 && seps.get(k - 1).is_some_and(|s| s.contains(['–', '—', '-'])) {
                                let (a, b) = (entries[links[k - 1].0].number, entries[*e].number);
                                if b > a + 1 && b - a <= 60 {
                                    for n in a + 1..b {
                                        if let Some(x) = by_number(n) {
                                            add(&mut marker, x);
                                            marker.resolved_by = "link and number";
                                        }
                                    }
                                }
                            }
                            add(&mut marker, *e);
                            // one link for a group ("3–5", "3, 5"): the others by number
                            let ns = numbers(text);
                            if ns.len() > 1 && ns[0] == entries[*e].number {
                                for n in &ns[1..] {
                                    match by_number(*n) {
                                        Some(x) => {
                                            add(&mut marker, x);
                                            marker.resolved_by = "link and number";
                                        }
                                        None => out.unresolved.push(UnresolvedCite { marker: marker.text.clone(), why: format!("no entry {n} in the paper's reference list"), candidates: vec![] }),
                                    }
                                }
                            }
                        }
                    }
                    Cited::Numbers(ns) => {
                        for n in ns {
                            match by_number(*n) {
                                Some(x) => add(&mut marker, x),
                                None => out.unresolved.push(UnresolvedCite {
                                    marker: marker.text.clone(),
                                    why: if entries.is_empty() { "a numbered citation, but no reference list was found in the paper's text".into() } else { format!("no entry {n} in the paper's reference list") },
                                    candidates: vec![],
                                }),
                            }
                        }
                    }
                    Cited::AuthorYear(c) => {
                        marker.resolved_by = "author and year";
                        let fam = fold(c.surnames.first().map(|s| s.as_str()).unwrap_or(""));
                        let bare = |t: &str| fold(re!(r"^\s*(?:\[\d{1,4}\]|\(\d{1,4}\)|\d{1,4}[.)]?)\s*").replace(t, "").trim());
                        let at = entries.iter().position(|e| !fam.is_empty() && !c.year.is_empty() && bare(&e.text).starts_with(&fam) && e.text.contains(&c.year));
                        match at {
                            Some(x) => add(&mut marker, x),
                            None => {
                                let s = self.suggest_citation(c.clone(), false);
                                let ids: Vec<String> = s.candidates.iter().filter(|k| !k.paper_id.is_empty() && k.paper_id != id).map(|k| k.paper_id.clone()).take(5).collect();
                                out.unresolved.push(UnresolvedCite {
                                    marker: c.text.clone(),
                                    why: if entries.is_empty() { "no reference list was found in the paper's text".into() } else { "no entry by this first author and year in the paper's reference list".into() },
                                    candidates: ids,
                                });
                            }
                        }
                    }
                }
                // a group of author–year citations is one marker per work at the same place
                if let Some(prev) = out.markers.last_mut().filter(|p| p.start == marker.start && p.end == marker.end && p.resolved_by == marker.resolved_by) {
                    for r in marker.references {
                        if !prev.references.iter().any(|x| x.entry == r.entry) {
                            prev.references.push(r);
                        }
                    }
                } else {
                    out.markers.push(marker);
                }
            }
        }
        if out.sentence.is_empty() {
            out.sentence = out.selection.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        out.open_in_app = passage_link(id, &out.sentence);
        // the cited papers in the library, and the entries that aren't there
        for r in out.markers.iter().flat_map(|m| m.references.iter()) {
            if let Some(lid) = &r.library_id {
                if out.library.iter().any(|l| &l.id == lid) {
                    continue;
                }
                let Some(q) = self.paper(lid.clone()) else { continue };
                let epub_here = self.file_path(lid.clone(), FileKind::Epub).is_some();
                let text = if epub_here {
                    "reading_view"
                } else if self.file_path(lid.clone(), FileKind::Fulltext).is_some() {
                    "full_text"
                } else if !q.meta.abstract_text.trim().is_empty() {
                    "abstract_only"
                } else {
                    "none"
                };
                out.library.push(LibraryPaper { id: q.id.clone(), title: q.meta.title.clone(), label: crate::outline::author_year(&q.meta), text, needs_download: q.has_epub && !epub_here });
            } else if r.candidates.is_empty() && !out.missing.iter().any(|m| m.entry == r.entry) {
                out.missing.push(MissingSource { number: r.number, entry: r.entry.clone(), doi: r.doi.clone() });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
