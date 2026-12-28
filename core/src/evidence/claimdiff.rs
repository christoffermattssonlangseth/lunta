//! **What a revision changed in a manuscript's cited claims** (lunta-mcp's `diff_cited_claims`):
//! a coauthor's revision against the version before it, sentence by citing sentence, so only the
//! claims that changed need checking again.
//!
//! Both versions are read as `manuscript::parse` reads a manuscript (LaTeX, Markdown/Pandoc,
//! plain text; a Word file's paragraphs given as plain text), their citing sentences paired (the
//! same claim, else the most alike, at least half their words in common), and each citation
//! resolved to the library paper it means, so `\cite{smith2019}` and `[@smith2019]`, or a key
//! changed for the same paper, are one citation. Reported:
//! - changed claims, with the words that changed and flags for what usually matters: causal
//!   wording added or hedging taken out ("associated with" → "caused"), numbers changed, a
//!   negation added or removed, citations added to or taken off the sentence;
//! - added and removed citing sentences;
//! - citation changes: a work that left one sentence and is now cited on another (moved), or that
//!   is no longer cited, or newly cited.
//!
//! In memory only: nothing is stored or sent, and the papers are found in the library only.

use crate::evidence::manuscript::{self, CitingClaim, Format, Manuscript, Resolver};
use crate::Library;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// A cited work: the library paper, else the citation as written.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CitedWork {
    pub cited_as: String,
    pub paper_id: Option<String>,
}

impl CitedWork {
    fn identity(&self) -> String {
        match &self.paper_id {
            Some(id) => format!("paper:{id}"),
            None => format!("cited:{}", self.cited_as.to_lowercase()),
        }
    }
}

/// A citing sentence of one version.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct DiffClaim {
    pub line: u32,
    pub sentence: String,
    pub cites: Vec<CitedWork>,
}

/// Words that changed: `before` became `after` (either may be "").
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct WordEdit {
    pub before: String,
    pub after: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ChangedClaim {
    pub before: DiffClaim,
    pub after: DiffClaim,
    /// Share of words in common, 0–1.
    pub similarity: f64,
    pub edits: Vec<WordEdit>,
    /// What to look at: "causal wording added: caused", "hedge removed: may", "numbers changed:
    /// 42% → 24%", "negation removed: not", "citation added", "citation removed".
    pub flags: Vec<String>,
    pub citations_added: Vec<CitedWork>,
    pub citations_removed: Vec<CitedWork>,
}

/// Where a citation of a work went.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CitationChange {
    pub work: CitedWork,
    /// "moved", "removed" or "added"
    pub change: String,
    /// The sentence it was on (before), and the sentence it is on now (after).
    pub from: Option<DiffClaim>,
    pub to: Option<DiffClaim>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct ClaimDiff {
    pub format: String,
    pub citing_sentences_before: usize,
    pub citing_sentences_after: usize,
    pub unchanged: usize,
    pub changed: Vec<ChangedClaim>,
    pub added: Vec<DiffClaim>,
    pub removed: Vec<DiffClaim>,
    pub citation_changes: Vec<CitationChange>,
}

const CAUSAL: &[&str] = &[
    "cause", "causes", "caused", "causing", "causal", "causally", "leads", "led", "drives", "drove", "driven", "determines",
    "determined", "produces", "produced", "induces", "induced", "prevents", "prevented", "proves", "proved", "proven",
    "demonstrates", "demonstrated", "establishes", "established", "confirms", "confirmed", "always",
];
const HEDGE: &[&str] = &[
    "associated", "association", "correlated", "correlates", "correlation", "linked", "may", "might", "could", "suggests",
    "suggest", "suggested", "possibly", "possible", "likely", "potentially", "appears", "appear", "indicates", "indicate",
    "partly", "partially", "some",
];
const NEGATION: &[&str] = &["not", "no", "never", "without", "neither", "nor", "none", "cannot"];

/// The words of a text as compared: lower case, letters and digits ("42%" keeps "42").
fn norm_words(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '%'))
        .map(|w| w.trim_matches('.').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Dice of the two word bags.
fn similarity(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut counts: HashMap<&str, i32> = HashMap::new();
    for w in a {
        *counts.entry(w).or_default() += 1;
    }
    let mut common = 0;
    for w in b {
        if let Some(n) = counts.get_mut(w.as_str()) {
            if *n > 0 {
                *n -= 1;
                common += 1;
            }
        }
    }
    2.0 * common as f64 / (a.len() + b.len()) as f64
}

/// The runs of words that differ, by the longest common subsequence of the words as written.
fn word_edits(a: &str, b: &str) -> Vec<WordEdit> {
    let (wa, wb): (Vec<&str>, Vec<&str>) = (a.split_whitespace().collect(), b.split_whitespace().collect());
    let key = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let (ka, kb): (Vec<String>, Vec<String>) = (wa.iter().map(|w| key(*w)).collect(), wb.iter().map(|w| key(*w)).collect());
    let (n, m) = (ka.len(), kb.len());
    if n * m > 1_000_000 {
        return vec![WordEdit { before: a.to_string(), after: b.to_string() }];
    }
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if ka[i] == kb[j] { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let mut out = vec![];
    let (mut i, mut j) = (0, 0);
    let (mut del, mut ins): (Vec<&str>, Vec<&str>) = (vec![], vec![]);
    let flush = |del: &mut Vec<&str>, ins: &mut Vec<&str>, out: &mut Vec<WordEdit>| {
        if !del.is_empty() || !ins.is_empty() {
            out.push(WordEdit { before: del.join(" "), after: ins.join(" ") });
            del.clear();
            ins.clear();
        }
    };
    while i < n || j < m {
        if i < n && j < m && ka[i] == kb[j] {
            flush(&mut del, &mut ins, &mut out);
            i += 1;
            j += 1;
        } else if j < m && (i == n || t[i][j + 1] >= t[i + 1][j]) {
            ins.push(wb[j]);
            j += 1;
        } else {
            del.push(wa[i]);
            i += 1;
        }
    }
    flush(&mut del, &mut ins, &mut out);
    // punctuation alone isn't an edit worth showing
    out.retain(|e| key(e.before.as_str()) != key(e.after.as_str()) || e.before.split_whitespace().count() != e.after.split_whitespace().count());
    out
}

fn numbers(s: &str) -> Vec<String> {
    super::re!(r"\d+(?:[.,]\d+)?%?").find_iter(s).map(|m| m.as_str().replace(',', ".")).collect()
}

/// The flags for a changed claim (see `ChangedClaim::flags`).
fn flags(before: &str, after: &str) -> Vec<String> {
    let (wb, wa): (HashSet<String>, HashSet<String>) = (norm_words(before).into_iter().collect(), norm_words(after).into_iter().collect());
    let mut out = vec![];
    let list = |words: &[&str], from: &HashSet<String>, to: &HashSet<String>| -> Vec<String> {
        words.iter().filter(|w| to.contains(**w) && !from.contains(**w)).map(|w| w.to_string()).collect()
    };
    for (what, words, from, to) in [
        ("causal wording added", CAUSAL, &wb, &wa),
        ("hedge removed", HEDGE, &wa, &wb),
        ("causal wording removed", CAUSAL, &wa, &wb),
        ("hedge added", HEDGE, &wb, &wa),
        ("negation added", NEGATION, &wb, &wa),
        ("negation removed", NEGATION, &wa, &wb),
    ] {
        let w = list(words, from, to);
        if !w.is_empty() {
            out.push(format!("{what}: {}", w.join(", ")));
        }
    }
    let (nb, na) = (numbers(before), numbers(after));
    let mut rest = na.clone();
    let gone: Vec<&String> = nb.iter().filter(|n| match rest.iter().position(|x| x == *n) { Some(i) => { rest.remove(i); false } None => true }).collect();
    if !gone.is_empty() || !rest.is_empty() {
        let show = |v: Vec<&String>| if v.is_empty() { "(none)".to_string() } else { v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ") };
        out.push(format!("numbers changed: {} → {}", show(gone), show(rest.iter().collect())));
    }
    out
}

struct Side {
    claims: Vec<DiffClaim>,
    words: Vec<Vec<String>>,
    norm: Vec<String>,
}

fn side(lib: &Library, m: &Manuscript, bib: &str) -> Side {
    let mut r = Resolver::new(lib, m, bib);
    let claims: Vec<DiffClaim> = m
        .claims
        .iter()
        .map(|c: &CitingClaim| {
            let mut seen = HashSet::new();
            let cites = c
                .cites
                .iter()
                .map(|x| {
                    let res = r.resolve(x);
                    CitedWork { cited_as: res.cited_as, paper_id: res.paper_id }
                })
                .filter(|w| seen.insert(w.identity()))
                .collect();
            DiffClaim { line: c.line, sentence: c.sentence.clone(), cites }
        })
        .collect();
    let words: Vec<Vec<String>> = m.claims.iter().map(|c| norm_words(&c.claim)).collect();
    let norm = words.iter().map(|w| w.join(" ")).collect();
    Side { claims, words, norm }
}

/// Reads a version: text, or a Word file's paragraphs (blank lines between them).
pub fn read_version(text: &str, format: Format) -> Manuscript {
    manuscript::parse(text, if format == Format::Docx { Format::Plain } else { format })
}

impl Library {
    /// What changed in the cited claims from `before` to `after` (see the module's notes).
    /// `bib`: the .bib text, for citation keys the library has under its DOI or title.
    pub fn diff_cited_claims(&self, before: &str, after: &str, format: Option<Format>, bib: &str) -> ClaimDiff {
        let format = format.unwrap_or_else(|| Format::guess(&format!("{after}\n{before}")));
        let (b, a) = (side(self, &read_version(before, format), bib), side(self, &read_version(after, format), bib));
        let mut pair_of_b: Vec<Option<usize>> = vec![None; b.claims.len()];
        let mut pair_of_a: Vec<Option<usize>> = vec![None; a.claims.len()];
        // the same claim, word for word (in order, the first free one)
        for (i, nb) in b.norm.iter().enumerate() {
            if let Some(j) = (0..a.claims.len()).find(|&j| pair_of_a[j].is_none() && a.norm[j] == *nb && !nb.is_empty()) {
                pair_of_b[i] = Some(j);
                pair_of_a[j] = Some(i);
            }
        }
        // then the most alike, at least half the words in common
        let mut scored: Vec<(f64, usize, usize)> = vec![];
        for i in (0..b.claims.len()).filter(|&i| pair_of_b[i].is_none()) {
            for j in (0..a.claims.len()).filter(|&j| pair_of_a[j].is_none()) {
                let s = similarity(&b.words[i], &a.words[j]);
                if s >= 0.5 {
                    scored.push((s, i, j));
                }
            }
        }
        scored.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap_or(std::cmp::Ordering::Equal).then(x.1.cmp(&y.1)));
        for (_, i, j) in scored {
            if pair_of_b[i].is_none() && pair_of_a[j].is_none() {
                pair_of_b[i] = Some(j);
                pair_of_a[j] = Some(i);
            }
        }
        let mut out = ClaimDiff { format: format.key().into(), citing_sentences_before: b.claims.len(), citing_sentences_after: a.claims.len(), ..Default::default() };
        // (work identity) -> sentences it left / arrived at
        let mut left: Vec<(CitedWork, DiffClaim)> = vec![];
        let mut arrived: Vec<(CitedWork, DiffClaim)> = vec![];
        for (i, p) in pair_of_b.iter().enumerate() {
            let bc = &b.claims[i];
            let Some(j) = *p else {
                out.removed.push(bc.clone());
                left.extend(bc.cites.iter().map(|w| (w.clone(), bc.clone())));
                continue;
            };
            let ac = &a.claims[j];
            let ids_b: HashSet<String> = bc.cites.iter().map(|w| w.identity()).collect();
            let ids_a: HashSet<String> = ac.cites.iter().map(|w| w.identity()).collect();
            let removed: Vec<CitedWork> = bc.cites.iter().filter(|w| !ids_a.contains(&w.identity())).cloned().collect();
            let added: Vec<CitedWork> = ac.cites.iter().filter(|w| !ids_b.contains(&w.identity())).cloned().collect();
            if b.norm[i] == a.norm[j] && removed.is_empty() && added.is_empty() {
                out.unchanged += 1;
                continue;
            }
            let claim_b = &b.words[i].join(" ");
            let claim_a = &a.words[j].join(" ");
            let mut fl = if claim_b == claim_a { vec![] } else { flags(claim_b, claim_a) };
            if !added.is_empty() {
                fl.push("citation added".into());
            }
            if !removed.is_empty() {
                fl.push("citation removed".into());
            }
            left.extend(removed.iter().map(|w| (w.clone(), bc.clone())));
            arrived.extend(added.iter().map(|w| (w.clone(), ac.clone())));
            out.changed.push(ChangedClaim {
                before: bc.clone(),
                after: ac.clone(),
                similarity: (similarity(&b.words[i], &a.words[j]) * 100.0).round() / 100.0,
                edits: word_edits(&strip_cites(&bc.sentence, &m_claim(&b, i)), &strip_cites(&ac.sentence, &m_claim(&a, j))),
                flags: fl,
                citations_added: added,
                citations_removed: removed,
            });
        }
        for (j, p) in pair_of_a.iter().enumerate() {
            if p.is_none() {
                let ac = &a.claims[j];
                out.added.push(ac.clone());
                arrived.extend(ac.cites.iter().map(|w| (w.clone(), ac.clone())));
            }
        }
        // a work that left one sentence and arrived at another: moved
        let mut used = vec![false; arrived.len()];
        for (w, from) in left {
            match arrived.iter().enumerate().position(|(k, (x, _))| !used[k] && x.identity() == w.identity()) {
                Some(k) => {
                    used[k] = true;
                    out.citation_changes.push(CitationChange { work: w, change: "moved".into(), from: Some(from), to: Some(arrived[k].1.clone()) });
                }
                None => out.citation_changes.push(CitationChange { work: w, change: "removed".into(), from: Some(from), to: None }),
            }
        }
        for (k, (w, to)) in arrived.into_iter().enumerate() {
            if !used[k] {
                out.citation_changes.push(CitationChange { work: w, change: "added".into(), from: None, to: Some(to) });
            }
        }
        out
    }
}

/// A side's claim text (the sentence without its citations), for the word edits.
fn m_claim(s: &Side, i: usize) -> String {
    s.words[i].join(" ")
}

/// The sentence as written, for the edits; its claim (citations out) when the sentence is mostly
/// citations' markup (LaTeX commands, Pandoc brackets) that would show up as edits.
fn strip_cites(sentence: &str, claim: &str) -> String {
    let s = super::re!(r"\\[A-Za-z]*cite[A-Za-z]*\*?(\[[^\]]*\])*\{[^}]*\}|\[[^\]\n]*@[^\]\n]*\]|\[[^\]\n]*\]\(lunta://[^)\s]*\)").replace_all(sentence, "");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() { claim.to_string() } else { s }
}
