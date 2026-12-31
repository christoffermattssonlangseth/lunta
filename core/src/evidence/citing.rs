//! **Citing sentences**: the sentences in the library's other papers that cite a paper.
//!
//! For each other paper with a reading view (or full text) on this device: its reference list
//! (the reading view's, `refcheck::epub_references`, else the lines of its References section),
//! the entry that is the paper (its DOI in the entry, else its title with the year), then the
//! citations of that entry in the paper's text, outside the reference list and other back matter:
//! - by number ("[12]", "[3, 10–14]", "(12)", or superscript numbers glued to the word before,
//!   "cells12,13"), when the paper cites by number and the entry's number is known;
//! - by first author and year ("Smith et al., 2019", "(Lee and Smith 2019; …)", "Smith (2019)").
//!
//! A first pass skips papers whose text has neither the paper's DOI nor its first author's family
//! name, so a large library is read quickly.

use super::{re, PaperText};
use crate::claims::{self, passage_link};
use crate::model::*;
use crate::refcite::{citation_at, fold, title_in, Citation};
use crate::{metadata, Library};

/// One sentence that cites the paper.
#[derive(Clone, Debug, PartialEq)]
pub struct CitingSentenceHit {
    pub sentence: String,
    /// The heading of its section ("" when none).
    pub section: String,
    pub section_id: String,
    /// The citation as written ("[12]", "Smith et al., 2019").
    pub marker: String,
    /// lunta://open?id=…&find=… : the citing paper at the sentence.
    pub link: String,
}

/// A paper that cites the paper, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct CitingPaper {
    pub paper_id: String,
    pub title: String,
    pub label: String,
    /// Its reference-list entry for the cited paper.
    pub reference: String,
    pub reference_number: Option<u32>,
    /// "DOI" or "title and year".
    pub matched_by: &'static str,
    pub sentences: Vec<CitingSentenceHit>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CitingReport {
    pub papers: Vec<CitingPaper>,
    /// Papers looked at (other than the cited one).
    pub searched: usize,
    /// …of which without any text here (no reading view, no full text).
    pub without_text: usize,
    /// …of which with text but no reference list found.
    pub without_reference_list: usize,
}

/// The paper's entry in a reference list: (index, how it matched).
pub fn entry_for(paper: &PaperMeta, entries: &[String]) -> Option<(usize, &'static str)> {
    let doi = metadata::normalize_doi(&paper.doi);
    if !doi.is_empty() {
        if let Some(i) = entries.iter().position(|e| metadata::doi_in(e).is_some_and(|d| d.to_lowercase() == doi) || e.to_lowercase().contains(&doi)) {
            return Some((i, "DOI"));
        }
    }
    let y = paper.year();
    if paper.title.split_whitespace().count() < 2 {
        return None;
    }
    entries.iter().position(|e| (y.is_empty() || e.contains(&y)) && title_in(e, &paper.title)).map(|i| (i, "title and year"))
}

/// The number an entry has: its own label ("12.", "[12]", "12 Smith"), else its place in the list.
pub(super) fn entry_number(entry: &str, index: usize) -> u32 {
    re!(r"^\s*(?:\[(\d{1,4})\]|\((\d{1,4})\)|(\d{1,4})[.)]?\s)")
        .captures(entry)
        .and_then(|c| c.get(1).or(c.get(2)).or(c.get(3)).and_then(|m| m.as_str().parse().ok()))
        .unwrap_or(index as u32 + 1)
}

/// Numbered citations in a line: (char start, char end) of "[…]" / "(…)" holding only numbers.
pub(super) fn bracket_numbers(line: &str) -> Vec<(usize, usize)> {
    re!(r"[\[(]\s*\d{1,3}[a-z]?(?:\s*[,–—\-;]\s*\d{1,3}[a-z]?)*\s*[\])]")
        .find_iter(line)
        .map(|m| (line[..m.start()].chars().count(), line[..m.end()].chars().count()))
        .collect()
}

/// Superscript-like numbers glued to a word or punctuation ("cells12,13", "disease.3"): candidates
/// for `citation_at`, which tells them from "H2O" and "IL-6".
pub(super) fn glued_numbers(line: &str) -> Vec<(usize, usize)> {
    re!(r"[\p{L}.,;:)\]’”]((?:\d{1,3})(?:[,–—\-]\d{1,3})*)")
        .captures_iter(line)
        .map(|c| {
            let m = c.get(1).unwrap();
            (line[..m.start()].chars().count(), line[..m.end()].chars().count())
        })
        .collect()
}

fn utf16_at(chars: &[char], c: usize) -> usize {
    chars[..c.min(chars.len())].iter().map(|x| x.len_utf16()).sum()
}

impl Library {
    /// The sentences in the library's papers (`within`: only these) that cite the paper `id`.
    pub fn citing_sentences(&self, id: &str, within: Option<Vec<String>>, max_sentences: usize) -> Result<CitingReport> {
        let cited = self.paper(id.to_string()).ok_or_else(|| CoreError::NotFound(format!("no paper with id {id}")))?;
        let doi = metadata::normalize_doi(&cited.meta.doi);
        let family = cited.meta.authors.first().map(|a| crate::export::split_name(a).0).unwrap_or_default();
        let ids: Vec<String> = match within {
            Some(v) => v,
            None => self.full_papers(PaperFilter::default(), SortKey::Added).into_iter().map(|p| p.id).collect(),
        };
        let mut rep = CitingReport::default();
        let mut total = 0usize;
        for pid in ids.iter().filter(|p| *p != id) {
            let Some(p) = self.paper(pid.clone()) else { continue };
            rep.searched += 1;
            // the quick pass: its full text names the paper's DOI or first author
            if let Some(ft) = self.file_path(pid.clone(), FileKind::Fulltext).and_then(|f| std::fs::read_to_string(f).ok()) {
                let low = ft.to_lowercase();
                let named = (!doi.is_empty() && low.contains(&doi)) || (!family.is_empty() && (ft.contains(&family) || fold(&ft).contains(&fold(&family))));
                if !named {
                    continue;
                }
            }
            let Some(text) = self.paper_text(pid) else {
                rep.without_text += 1;
                continue;
            };
            let mut entries = if self.file_status(pid.clone(), FileKind::Epub) == FileStatus::Local { self.paper_reference_list(pid.clone()) } else { vec![] };
            if entries.is_empty() {
                entries = text.sections.iter().filter(|s| s.is_reference_list()).flat_map(|s| s.lines.clone()).collect();
            }
            if entries.is_empty() {
                rep.without_reference_list += 1;
                continue;
            }
            let Some((i, how)) = entry_for(&cited.meta, &entries) else { continue };
            let number = entry_number(&entries[i], i);
            let sentences = cites_in(&text, &p.id, number, &cited.meta, &entries[i]);
            total += sentences.len();
            rep.papers.push(CitingPaper {
                paper_id: p.id.clone(),
                title: p.meta.title.clone(),
                label: crate::outline::author_year(&p.meta),
                reference: entries[i].clone(),
                reference_number: Some(number),
                matched_by: how,
                sentences,
            });
            if total >= max_sentences {
                break;
            }
        }
        // papers with sentences first
        rep.papers.sort_by_key(|p| std::cmp::Reverse(p.sentences.len()));
        Ok(rep)
    }
}

/// The sentences of `text` that cite the entry (number `number`, or the cited paper's first author and year).
fn cites_in(text: &PaperText, paper_id: &str, number: u32, cited: &PaperMeta, entry: &str) -> Vec<CitingSentenceHit> {
    let family = cited.authors.first().map(|a| crate::export::split_name(a).0).unwrap_or_default();
    let fam = fold(&family);
    // "2019a" when the entry has it: only that one matches
    let year = cited.year();
    let suffixed = re!(r"\b((?:1[89]|20)\d{2}[a-z])\b").captures_iter(entry).map(|c| c[1].to_string()).find(|y| y.starts_with(&year));
    let body: Vec<&super::Section> = text.sections.iter().filter(|s| !s.is_back_matter()).collect();
    // does the paper cite by number? (three bracketed numbers, or many superscript-like ones)
    let all: Vec<&String> = body.iter().flat_map(|s| s.lines.iter()).collect();
    let brackets: usize = all.iter().map(|l| bracket_numbers(l).len()).sum();
    let glued: usize = all.iter().map(|l| glued_numbers(l).iter().filter(|(a, _)| matches!(citation_at(l, utf16_at(&l.chars().collect::<Vec<_>>(), *a)), Some(Citation::Numbers(_)))).count()).sum();
    let numeric = brackets >= 3 || glued >= 10;
    let mut out: Vec<CitingSentenceHit> = vec![];
    for s in body {
        for (k, line) in s.lines.iter().enumerate() {
            let chars: Vec<char> = line.chars().collect();
            let mut spans: Vec<(usize, usize)> = vec![];
            if numeric {
                let mut cands = bracket_numbers(line);
                if glued >= 10 {
                    cands.extend(glued_numbers(line));
                }
                for (a, b) in cands {
                    // the first number inside the brackets (or the run itself)
                    let at = (a..b).find(|&i| chars[i].is_ascii_digit()).unwrap_or(a);
                    if let Some(Citation::Numbers(ns)) = citation_at(line, utf16_at(&chars, at)) {
                        if ns.contains(&number) {
                            spans.push((a, b));
                        }
                    }
                }
            }
            if !fam.is_empty() && !year.is_empty() {
                let folded: Vec<char> = fold(line).chars().collect();
                let fc: Vec<char> = fam.chars().collect();
                if folded.len() == chars.len() {
                    let mut i = 0;
                    while i + fc.len() <= folded.len() {
                        if folded[i..i + fc.len()] == fc[..] && (i == 0 || !folded[i - 1].is_alphabetic()) && chars[i].is_uppercase() {
                            if let Some(Citation::AuthorYear { author, year: y }) = citation_at(line, utf16_at(&chars, i)) {
                                let same_year = match &suffixed {
                                    Some(sy) => &y == sy,
                                    None => y.starts_with(&year),
                                };
                                if fold(&author) == fam && same_year {
                                    // the citation runs on to its year
                                    let end = (i..chars.len()).find(|&j| chars[j..].iter().collect::<String>().starts_with(&y)).map(|j| j + y.chars().count()).unwrap_or(i + fc.len());
                                    spans.push((i, end));
                                }
                            }
                            i += fc.len();
                            continue;
                        }
                        i += 1;
                    }
                }
            }
            let before = if k > 0 { s.lines[k - 1].as_str() } else { "" };
            for (a, b) in spans {
                let cs = claims::citing_sentence(line, utf16_at(&chars, a) as u32, utf16_at(&chars, b) as u32, &[], before);
                if cs.sentence.is_empty() || out.iter().any(|h| h.sentence == cs.sentence) {
                    continue;
                }
                out.push(CitingSentenceHit {
                    link: passage_link(paper_id, &cs.sentence),
                    sentence: cs.sentence,
                    section: s.title.clone(),
                    section_id: s.id.clone(),
                    marker: chars[a..b].iter().collect(),
                });
            }
        }
    }
    out
}
