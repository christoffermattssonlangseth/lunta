//! **Approvals that survive revisions** (Check Citations in Word and Google Docs).
//!
//! The panels remember a researcher's "Looks right" in their own storage, under a keyed digest of
//! the citation's papers and its sentence (common.js). Two things come from here so that such an
//! approval is kept when the manuscript is revised, and reopened when it should be:
//!
//! - `placed`: the citing sentence with this citation's place in it (`<HERE>`), the other
//!   citations taken out, case and symbols as written. The panels key their decisions on it, so a
//!   swap ("X rose [A], Y fell [B]" → "X rose [B], Y fell [A]") or any changed character
//!   (`p < 0.05` → `p > 0.05`, `CD8+` → `CD8−`, `µM` → `mM`) is a new sentence to decide on, while
//!   an unrelated citation added elsewhere in the sentence, or the order of the papers in this
//!   one, changes nothing.
//! - `stamp` per cited paper: what the approval rested on. The paper's identity (DOI, and when it
//!   was switched to its published version), its notices (retractions, corrections), which text
//!   was searched (full text or abstract), a fingerprint of that text, and short hashes of the
//!   evidence sentences shown: the paper's sentences the model's quotes are in, else the
//!   sentences of the passages shown. The fingerprint is only the quick test that nothing changed;
//!   when it differs the panel asks (`revalidate`) whether the approved sentences are still in the
//!   text, so a reading view made again with the same words reopens nothing, while an approved
//!   sentence that changed does.
//!
//! The hashes are of published text (the papers'), not of the manuscript; the manuscript's
//! sentences never leave the panel except to be checked, as before, and nothing here is synced.

use super::{normalized, quote_in, sentence_bounds, strip_citations, ClaimResult, ClaimTextSource};
use crate::Library;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Evidence sentences kept per paper.
pub const MAX_EVIDENCE: usize = 12;

/// FNV-1a, 64 bits: the same in every version and on every platform. For telling published text
/// apart, not for secrets.
fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A text's fingerprint: its words as compared for quotes (`normalized`: case, quotes, dashes and
/// spacing aside, so line breaks and paragraph cuts don't count), 16 hex digits.
pub fn text_fingerprint(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    format!("{:016x}", fnv(&normalized(text)))
}

/// A sentence's short hash (12 hex digits) for the approvals.
pub fn sentence_hash(sentence: &str) -> String {
    format!("{:012x}", fnv(&normalized(sentence)) >> 16)
}

/// The sentences of a text as the approvals compare them: each line's sentences.
pub fn text_sentences(text: &str) -> Vec<String> {
    let mut out = vec![];
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let chars: Vec<char> = line.chars().collect();
        for (a, b) in sentence_bounds(&chars) {
            out.push(chars[a..b].iter().collect());
        }
    }
    out
}

fn sentences_of(passage: &str) -> Vec<String> {
    let chars: Vec<char> = passage.chars().collect();
    sentence_bounds(&chars).into_iter().map(|(a, b)| chars[a..b].iter().collect()).collect()
}

/// The sentences of `passage` a quote is in: for each of its pieces ("…" joins pieces), the
/// fewest neighbouring sentences that hold it, in the passage's order.
pub fn quote_sentences(quote: &str, passage: &str) -> Vec<String> {
    let sents = sentences_of(passage);
    let norm: Vec<String> = sents.iter().map(|s| normalized(s)).collect();
    let q = quote.trim().trim_matches(|c: char| c == '"' || c == '“' || c == '”' || c == '\'' || c == ' ');
    let mut picked: Vec<usize> = vec![];
    for piece in q.replace('…', "...").split("...") {
        let piece = normalized(piece).trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '.' | '[' | ']' | '(' | ')')).to_string();
        if piece.is_empty() {
            continue;
        }
        let mut best: Option<(usize, usize)> = None;
        'start: for i in 0..norm.len() {
            let mut joined = String::new();
            for j in i..norm.len() {
                if j > i {
                    joined.push(' ');
                }
                joined.push_str(&norm[j]);
                if joined.contains(piece.as_str()) {
                    if best.map_or(true, |(bi, bj)| j - i < bj - bi) {
                        best = Some((i, j));
                    }
                    continue 'start;
                }
            }
        }
        if let Some((i, j)) = best {
            picked.extend(i..=j);
        }
    }
    picked.sort_unstable();
    picked.dedup();
    picked.into_iter().map(|i| sents[i].clone()).collect()
}

/// The hashes of the evidence a result showed: the sentences the model's quotes are in, else the
/// sentences of the passages shown (best first); at most `MAX_EVIDENCE`, each once.
pub fn evidence_hashes(r: &ClaimResult) -> Vec<String> {
    let mut sents: Vec<String> = vec![];
    for e in &r.evidence {
        if let Some(i) = quote_in(&e.quote, &r.passages) {
            sents.extend(quote_sentences(&e.quote, &r.passages[i].text));
        }
    }
    if sents.is_empty() {
        for p in &r.passages {
            sents.extend(sentences_of(&p.text));
        }
    }
    let mut seen = HashSet::new();
    sents.iter().map(|s| sentence_hash(s)).filter(|h| seen.insert(h.clone())).take(MAX_EVIDENCE).collect()
}

/// The citing sentence with the citation's place kept: `chars` the paragraph, `(a, b)` the
/// sentence, `(s, e)` the citation, `spans` every citation of the paragraph (this one too). The
/// citation is `<HERE>`, the others are taken out, citations typed as text too; nothing else
/// changes but spacing.
pub(crate) fn placed(chars: &[char], (a, b): (usize, usize), (s, e): (usize, usize), spans: &[(usize, usize)]) -> String {
    let mut out = String::new();
    let mut here = false;
    // a citation before the sentence's first word ("Smith et al. (2020) showed…")
    if s < a {
        out.push_str("<HERE> ");
        here = true;
    }
    for (i, c) in chars.iter().enumerate().take(b).skip(a) {
        if i >= s && i < e {
            if !here {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                out.push_str("<HERE>");
                here = true;
            }
            continue;
        }
        if spans.iter().any(|&(x, y)| i >= x && i < y) {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(*c);
        }
    }
    if !here {
        out.push_str(" <HERE>");
    }
    strip_citations(&out)
}

impl Library {
    /// The stamp of one result (see the module): {source, doi, switchedAt, notices: [{kind,
    /// label, doi, date}], text, evidence: [hash]}.
    pub(crate) fn evidence_stamp(&self, r: &ClaimResult) -> Value {
        let paper = self.paper(r.paper_id.clone());
        let updates = paper.as_ref().and_then(|_| self.paper_updates(r.paper_id.clone())).unwrap_or_default();
        let text = match (&paper, r.source) {
            (Some(p), ClaimTextSource::FullText | ClaimTextSource::Abstract) => self.claim_text(p).1,
            _ => String::new(),
        };
        let mut notices: Vec<Value> = updates
            .notices
            .iter()
            .map(|n| json!({"kind": n.kind, "label": n.label, "doi": n.doi.to_lowercase(), "date": n.date}))
            .collect();
        notices.sort_by_key(|n| format!("{}|{}", n["kind"].as_str().unwrap_or(""), n["doi"].as_str().unwrap_or("")));
        let evidence: Vec<String> = if text.is_empty() { vec![] } else { evidence_hashes(r) };
        json!({
            "source": r.source.key(),
            "doi": paper.as_ref().map(|p| p.meta.doi.trim().to_lowercase()).unwrap_or_default(),
            "switchedAt": updates.switched_at,
            "notices": notices,
            "text": text_fingerprint(&text),
            "evidence": evidence,
        })
    }

    /// The citation API's revalidation (POST /claims with `revalidate`): for papers whose text
    /// changed since an approval, whether the approved sentences are still in it.
    ///   {revalidate: [{id, evidence: [hash]}], papers?: {id: details}}
    ///   → {papers: [{id, source, text, present: [bool]}]}
    pub(crate) fn revalidate_answer(&self, list: &[Value], given: &serde_json::Map<String, Value>) -> Value {
        let mut cache: HashMap<String, (ClaimTextSource, String, HashSet<String>)> = HashMap::new();
        let mut out = vec![];
        for item in list.iter().take(500) {
            let Some(id) = item.get("id").and_then(Value::as_str) else { continue };
            let hashes: Vec<String> = item.get("evidence").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).take(50).collect()).unwrap_or_default();
            let lib = self.library_id_for(id, given);
            let (source, fp, have) = cache.entry(lib.clone()).or_insert_with(|| match self.paper(lib.clone()) {
                Some(p) => {
                    let (source, text) = self.claim_text(&p);
                    let have = text_sentences(&text).iter().map(|s| sentence_hash(s)).collect();
                    (source, text_fingerprint(&text), have)
                }
                None => (ClaimTextSource::Missing, String::new(), HashSet::new()),
            });
            out.push(json!({"id": id, "source": source.key(), "text": fp, "present": hashes.iter().map(|h| have.contains(h)).collect::<Vec<_>>()}));
        }
        json!({"papers": out})
    }

    /// The library's paper for a document's id: the same id, else the paper found by the
    /// document's details for it (DOI or title), else the id as given.
    pub(crate) fn library_id_for(&self, id: &str, given: &serde_json::Map<String, Value>) -> String {
        if self.paper(id.to_string()).is_some() {
            return id.to_string();
        }
        let m = given.get(id);
        let f = |k: &str| m.and_then(|m| m.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
        self.find_cited(f("doi"), f("title")).map(|p| p.id).unwrap_or_else(|| id.to_string())
    }
}

#[cfg(test)]
#[path = "stamps_tests.rs"]
mod tests;
