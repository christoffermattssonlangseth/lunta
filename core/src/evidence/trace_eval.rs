//! **Measuring `cited_references`** on public open-access papers (PubMed Central's open-access
//! subset): ignored tests, run by hand.
//!
//!   python3 eval/trace/fetch.py                       # the papers, into eval/data/corpus
//!   cd core && cargo test --lib trace_eval -- --ignored --nocapture
//!
//! `LUNTA_TRACE_CORPUS` (default `../eval/data/corpus`): one folder per paper, `article.xml` (JATS)
//! and optionally `article.pdf` and `article.txt` (the PDF's text, `pdftotext`), the layout of the
//! conversion evaluation (eval/README.md), so its corpus can be reused. `LUNTA_TRACE_CASES`
//! (default `../eval/trace/cases.json`): hand-traced claims. Results are printed and written to
//! `<corpus>/../trace-results.json`.
//!
//! Four things are measured separately, so parser quality isn't confounded with library
//! completeness, each by text representation (*stratum*): `reading_view` (the reading view made
//! from the JATS, with its citation links), `pdf_reading_view` (made from the PDF, when PDFium is
//! there: no links), `pdf_text` (only the PDF's text as fulltext.txt):
//!
//! 1. **Marker resolution.** The JATS says which references each citation names (`<xref
//!    ref-type="bibr" rid="…">`, every rid). For each citing sentence, the selection is the
//!    sentence up to its first citation (so the trailing marker is left out, as readers select);
//!    gold is the references of every citation `claims::citation_sentence` gives that sentence.
//!    Recall and precision of the returned references against it (matched by DOI, else title).
//! 2. **Library identification.** The library holds a paper for each reference (from the JATS
//!    reference's details; every second one without its DOI, to test the title match): the share
//!    of returned references taken to the right paper, to a wrong one, or left as candidates.
//! 3. **Primary-source retrieval** (hand-traced cases): each hop's next paper among the cited
//!    papers found, and the primary experiment's passage among the top 5 `claims` passages for
//!    the claim.
//! 4. **Highlighting**: the selection, and the primary passage, anchored as `add_highlight` would.
//!
//! Locating the selection is counted too (a PDF's text loses words to hyphenation and layout).

use super::trace::CitedReferences;
use crate::claims::{citation_sentence, mask_citations};
use crate::convert::xml::{self, Node};
use crate::model::*;
use crate::Library;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
struct GoldRef {
    doi: String,
    title: String,
    surname: String,
    given: String,
    year: String,
}

fn text_of(n: Node) -> String {
    n.all_text().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn refs_of(root: Node) -> HashMap<String, GoldRef> {
    let mut out = HashMap::new();
    for r in root.descendants("ref") {
        let Some(id) = r.attr("id") else { continue };
        let c = r.first_descendant("element-citation").or_else(|| r.first_descendant("mixed-citation")).or_else(|| r.first_descendant("citation"));
        let Some(c) = c else { continue };
        let doi = c.descendants("pub-id").into_iter().find(|p| p.attr("pub-id-type") == Some("doi")).map(text_of).unwrap_or_default();
        let title = c.first_descendant("article-title").or_else(|| c.first_descendant("source")).map(text_of).unwrap_or_default();
        let name = c.first_descendant("name");
        let surname = name.and_then(|n| n.first_descendant("surname")).map(text_of).unwrap_or_default();
        let given = name.and_then(|n| n.first_descendant("given-names")).map(text_of).unwrap_or_default();
        let year = c.first_descendant("year").map(text_of).unwrap_or_default().chars().take(4).collect();
        out.insert(id.to_string(), GoldRef { doi, title, surname, given, year });
    }
    out
}

fn meta_of(root: Node) -> PaperMeta {
    let am = root.first_descendant("article-meta");
    let title = am.and_then(|a| a.first_descendant("article-title")).map(text_of).unwrap_or_default();
    let doi = am.map(|a| a.descendants("article-id")).unwrap_or_default().into_iter().find(|p| p.attr("pub-id-type") == Some("doi")).map(text_of).unwrap_or_default();
    let authors = am
        .map(|a| a.descendants("contrib"))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| {
            let n = c.first_descendant("name")?;
            Some(format!("{} {}", n.first_descendant("given-names").map(text_of).unwrap_or_default(), n.first_descendant("surname").map(text_of).unwrap_or_default()).trim().to_string())
        })
        .collect();
    let date = am.and_then(|a| a.first_descendant("pub-date")).and_then(|d| d.first_descendant("year")).map(text_of).unwrap_or_default();
    PaperMeta { title, doi, authors, date, ..Default::default() }
}

/// A citing sentence of the JATS body: the selection (its words before its first citation) and
/// the ids of every reference its citations name.
#[derive(Clone, Debug)]
struct GoldSentence {
    selection: String,
    rids: Vec<String>,
}

/// A paragraph's text with its bibliography citations' places (characters) and ids.
fn paragraph(p: Node, text: &mut String, cites: &mut Vec<(usize, usize, Vec<String>)>) {
    for ch in p.children() {
        if ch.is_text() {
            text.push_str(ch.text());
        } else if ch.name() == "xref" && ch.attr("ref-type") == Some("bibr") {
            let a = text.chars().count();
            text.push_str(&ch.all_text());
            let b = text.chars().count();
            let rids: Vec<String> = ch.attr("rid").unwrap_or("").split_whitespace().map(String::from).collect();
            // "[1]–[4]": a range between two citations, every reference in it (by the list's order)
            cites.push((a, b, rids));
        } else if matches!(ch.name(), "fig" | "table-wrap" | "disp-formula" | "list" | "p" | "boxed-text") {
            // a block inside the paragraph: its own text isn't the paragraph's sentences
            text.push(' ');
        } else {
            paragraph(ch, text, cites);
        }
    }
}

fn gold_sentences(root: Node, order: &[String]) -> Vec<GoldSentence> {
    let Some(body) = root.first_descendant("body") else { return vec![] };
    let mut out = vec![];
    for p in body.descendants("p") {
        if p.has_ancestor(|a| matches!(a.name(), "fig" | "table-wrap" | "caption" | "boxed-text" | "fn")) {
            continue;
        }
        let mut text = String::new();
        let mut cites = vec![];
        paragraph(p, &mut text, &mut cites);
        if cites.is_empty() {
            continue;
        }
        // ranges written between two citations ("[3]–[5]") name the ones between too
        let chars: Vec<char> = text.chars().collect();
        for k in 1..cites.len() {
            let between: String = chars[cites[k - 1].1.min(chars.len())..cites[k].0.min(chars.len())].iter().collect();
            if between.trim().len() <= 3 && between.contains(['–', '—', '-']) {
                let (a, b) = (cites[k - 1].2.last().and_then(|r| order.iter().position(|o| o == r)), cites[k].2.first().and_then(|r| order.iter().position(|o| o == r)));
                if let (Some(a), Some(b)) = (a, b) {
                    if b > a + 1 && b - a <= 60 {
                        let mid: Vec<String> = order[a + 1..b].to_vec();
                        cites[k].2.extend(mid);
                    }
                }
            }
        }
        let spans: Vec<(usize, usize)> = cites.iter().map(|c| (c.0, c.1)).collect();
        let m = mask_citations(&chars, &spans);
        let mut by_sentence: HashMap<usize, Vec<String>> = HashMap::new();
        for c in &cites {
            if let Some(cs) = citation_sentence(&chars, &m, c.0, c.1) {
                by_sentence.entry(cs.k).or_default().extend(c.2.iter().cloned());
            }
        }
        for (k, rids) in by_sentence {
            let (a, b) = m.bounds[k];
            // the words before the sentence's first citation
            let first = spans.iter().filter(|s| s.0 >= a && s.0 < b).map(|s| s.0).min().unwrap_or(b);
            let sel: String = chars[a..first.max(a)].iter().collect();
            let sel = sel.trim().trim_end_matches(['(', '[', ' ', ',', ';', '\u{a0}']).trim().to_string();
            let words = sel.split_whitespace().count();
            if !(6..=60).contains(&words) {
                continue;
            }
            let mut rids = rids;
            rids.sort();
            rids.dedup();
            out.push(GoldSentence { selection: sel, rids });
        }
    }
    out
}

fn same_ref(r: &super::trace::TraceRef, g: &GoldRef) -> bool {
    let d = crate::metadata::normalize_doi(&g.doi);
    if !d.is_empty() && r.doi.as_deref() == Some(d.as_str()) {
        return true;
    }
    g.title.split_whitespace().count() >= 3 && crate::refcite::title_in(&r.entry, &g.title) && (g.year.is_empty() || r.entry.contains(&g.year))
}

#[derive(Default, Clone, Debug)]
struct Tally {
    sentences: usize,
    located: usize,
    gold: usize,
    found_gold: usize,
    returned: usize,
    returned_right: usize,
    identified: usize,
    identified_right: usize,
    identified_wrong: usize,
    ambiguous: usize,
    highlighted: usize,
    by: HashMap<String, usize>,
}

impl Tally {
    fn json(&self) -> Value {
        let pct = |a: usize, b: usize| if b == 0 { Value::Null } else { json!((1000.0 * a as f64 / b as f64).round() / 10.0) };
        json!({
            "sentences": self.sentences,
            "located_pct": pct(self.located, self.sentences),
            "marker_recall_pct": pct(self.found_gold, self.gold),
            "marker_precision_pct": pct(self.returned_right, self.returned),
            "identified_right_pct": pct(self.identified_right, self.identified),
            "identified_wrong_pct": pct(self.identified_wrong, self.identified),
            "ambiguous_pct": pct(self.ambiguous, self.identified),
            "highlight_pct": pct(self.highlighted, self.located),
            "resolved_by": self.by,
        })
    }
}

fn new_lib(dir: &Path) -> Arc<Library> {
    Library::open(dir.join("lib").display().to_string(), dir.join("cache").display().to_string(), "eval".into()).unwrap()
}

fn offline() -> crate::convert::Options {
    crate::convert::Options { offline: true, ..Default::default() }
}

/// The paper's reading view made from a file (JATS, or a PDF when PDFium is there), offline.
fn reading_view(path: &Path, out: &Path) -> Option<Vec<u8>> {
    let r = crate::convert::convert_file_with(path, out, &offline()).ok()?;
    std::fs::read(&r.file).ok()
}

/// The library for one paper and stratum: the paper, and a paper for each reference.
fn library_for(dir: &Path, meta: &PaperMeta, epub: Option<Vec<u8>>, text: Option<String>, refs: &HashMap<String, GoldRef>) -> (Arc<Library>, String, HashMap<String, String>) {
    let lib = new_lib(dir);
    let p = lib.add_paper(meta.clone(), None, epub, text).unwrap();
    let mut ids = HashMap::new();
    let mut keys: Vec<&String> = refs.keys().collect();
    keys.sort();
    for (i, k) in keys.into_iter().enumerate() {
        let g = &refs[k];
        if g.title.split_whitespace().count() < 2 {
            continue;
        }
        let m = PaperMeta {
            title: g.title.clone(),
            authors: vec![format!("{} {}", g.given, g.surname).trim().to_string()],
            date: g.year.clone(),
            doi: if i % 2 == 0 { g.doi.clone() } else { String::new() },
            ..Default::default()
        };
        if let Ok(q) = lib.add_paper(m, None, None, None) {
            ids.insert(k.clone(), q.id);
        }
    }
    (lib, p.id, ids)
}

fn measure(lib: &Library, paper: &str, gold: &[GoldSentence], refs: &HashMap<String, GoldRef>, ids: &HashMap<String, String>, t: &mut Tally) {
    for g in gold {
        t.sentences += 1;
        let r: CitedReferences = match lib.cited_references(paper, &g.selection, None) {
            Ok(r) => r,
            Err(_) => continue,
        };
        t.located += 1;
        if lib.anchor_highlight(paper.to_string(), g.selection.clone(), None).is_ok() {
            t.highlighted += 1;
        }
        let got: Vec<&super::trace::TraceRef> = r.markers.iter().flat_map(|m| m.references.iter()).collect();
        for m in &r.markers {
            *t.by.entry(m.resolved_by.to_string()).or_default() += 1;
        }
        let golds: Vec<(&String, &GoldRef)> = g.rids.iter().filter_map(|id| refs.get(id).map(|r| (id, r))).collect();
        t.gold += golds.len();
        t.found_gold += golds.iter().filter(|(_, gr)| got.iter().any(|x| same_ref(x, gr))).count();
        t.returned += got.len();
        for x in &got {
            let Some((rid, _)) = golds.iter().find(|(_, gr)| same_ref(x, gr)) else { continue };
            t.returned_right += 1;
            let Some(want) = ids.get(*rid) else { continue };
            t.identified += 1;
            match &x.library_id {
                Some(id) if id == want => t.identified_right += 1,
                Some(_) => t.identified_wrong += 1,
                None if !x.candidates.is_empty() => t.ambiguous += 1,
                None => {}
            }
        }
    }
}

/// pdftotext's text as fulltext.txt has it, a paragraph a line: its lines joined up to a blank
/// line, a heading ("References", "2.1 Participants") a line of its own.
fn pdf_paragraphs(t: &str) -> String {
    let mut out: Vec<String> = vec![];
    let mut cur: Vec<&str> = vec![];
    let flush = |cur: &mut Vec<&str>, out: &mut Vec<String>| {
        if !cur.is_empty() {
            out.push(cur.join(" ").split_whitespace().collect::<Vec<_>>().join(" "));
            cur.clear();
        }
    };
    for line in t.lines() {
        let l = line.trim();
        if l.is_empty() || l.contains('\u{c}') {
            flush(&mut cur, &mut out);
        } else if crate::claims::heading(l) && !l.ends_with(['-', ',']) {
            flush(&mut cur, &mut out);
            out.push(l.to_string());
        } else {
            cur.push(l);
        }
    }
    flush(&mut cur, &mut out);
    out.join("\n")
}

fn corpus_dir() -> PathBuf {
    std::env::var("LUNTA_TRACE_CORPUS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../eval/data/corpus"))
}

#[test]
#[ignore] // a measurement on downloaded papers: python3 eval/trace/fetch.py, then cargo test --lib trace_eval -- --ignored --nocapture
fn trace_eval_markers_and_identification() {
    let corpus = corpus_dir();
    let max: usize = std::env::var("LUNTA_TRACE_MAX_PAPERS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&corpus).unwrap_or_else(|e| panic!("{}: {e} (run eval/trace/fetch.py)", corpus.display())).filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("article.xml").exists()).collect();
    dirs.sort();
    dirs.truncate(max);
    let tmp = tempfile::tempdir().unwrap();
    let mut tallies: HashMap<&str, Tally> = HashMap::new();
    let mut papers = 0;
    for (n, d) in dirs.iter().enumerate() {
        let Ok(data) = std::fs::read(d.join("article.xml")) else { continue };
        let Ok(doc) = xml::parse(&data) else { continue };
        let root = doc.root();
        let refs = refs_of(root);
        let order: Vec<String> = root.descendants("ref").iter().filter_map(|r| r.attr("id").map(String::from)).collect();
        let gold = gold_sentences(root, &order);
        if gold.is_empty() || refs.is_empty() {
            continue;
        }
        papers += 1;
        let meta = meta_of(root);
        let w = tmp.path().join(format!("p{n}"));
        let mut strata: Vec<(&str, Option<Vec<u8>>, Option<String>)> = vec![];
        if let Some(epub) = reading_view(&d.join("article.xml"), &w.join("xml")) {
            strata.push(("reading_view", Some(epub), None));
        }
        if d.join("article.pdf").exists() {
            if let Some(epub) = reading_view(&d.join("article.pdf"), &w.join("pdf")) {
                strata.push(("pdf_reading_view", Some(epub), None));
            }
        }
        if let Ok(t) = std::fs::read_to_string(d.join("article.txt")) {
            // pdftotext's lines are the page's: paragraphs as fulltext.txt has them (a line each)
            strata.push(("pdf_text", None, Some(pdf_paragraphs(&t))));
        }
        for (k, (name, epub, text)) in strata.into_iter().enumerate() {
            let (lib, id, ids) = library_for(&w.join(format!("s{k}")), &meta, epub, text, &refs);
            measure(&lib, &id, &gold, &refs, &ids, tallies.entry(name).or_default());
        }
    }
    let out = json!({"papers": papers, "strata": tallies.iter().map(|(k, v)| (k.to_string(), v.json())).collect::<serde_json::Map<_, _>>()});
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    let _ = std::fs::write(corpus.join("../trace-results.json"), serde_json::to_string_pretty(&out).unwrap());
    assert!(papers > 0, "no usable papers in {}", corpus.display());
}

/// A hand-traced claim: the review's sentence, each hop's sentence in the next paper, and the
/// primary experiment's passage. Papers by their folder in the corpus (a PMCID).
#[derive(serde::Deserialize, Debug)]
struct Case {
    id: String,
    paper: String,
    claim: String,
    #[serde(default)]
    before: Option<String>,
    /// The papers after the first, in order, each with the sentence followed in it (the last: the primary paper, no sentence).
    #[serde(default)]
    hops: Vec<Hop>,
    primary_passage: String,
}

#[derive(serde::Deserialize, Debug)]
struct Hop {
    paper: String,
    #[serde(default)]
    sentence: Option<String>,
}

#[test]
#[ignore] // hand-traced cases: eval/trace/cases.json, papers fetched by eval/trace/fetch.py
fn trace_eval_primary_sources() {
    let corpus = corpus_dir();
    let cases_path = std::env::var("LUNTA_TRACE_CASES").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../eval/trace/cases.json"));
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(&cases_path).unwrap()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let mut rows = vec![];
    for stratum in ["reading_view", "pdf_text"] {
        let (mut hops_total, mut hops_found, mut top5, mut highlighted, mut reached) = (0, 0, 0, 0, 0);
        for c in &cases {
            let lib = new_lib(&tmp.path().join(format!("{stratum}-{}", c.id)));
            // every paper of the chain in the library, as this stratum has it
            let mut id_of: HashMap<String, String> = HashMap::new();
            let chain: Vec<&str> = std::iter::once(c.paper.as_str()).chain(c.hops.iter().map(|h| h.paper.as_str())).collect();
            for (k, p) in chain.iter().enumerate() {
                let d = corpus.join(p);
                let Ok(data) = std::fs::read(d.join("article.xml")) else { continue };
                let Ok(doc) = xml::parse(&data) else { continue };
                let meta = meta_of(doc.root());
                let added = if stratum == "reading_view" {
                    reading_view(&d.join("article.xml"), &tmp.path().join(format!("conv-{}-{k}", c.id))).and_then(|e| lib.add_paper(meta, None, Some(e), None).ok())
                } else {
                    std::fs::read_to_string(d.join("article.txt")).ok().and_then(|t| {
                        lib.add_paper(meta, None, None, Some(pdf_paragraphs(&t))).ok()
                    })
                };
                if let Some(a) = added {
                    id_of.insert(p.to_string(), a.id);
                }
            }
            // hop by hop: the next paper among the cited ones found
            let mut ok = true;
            let mut at = (c.paper.clone(), c.claim.clone(), c.before.clone());
            for h in &c.hops {
                hops_total += 1;
                let found = id_of.get(&at.0).and_then(|id| lib.cited_references(id, &at.1, at.2.as_deref()).ok()).is_some_and(|r| id_of.get(&h.paper).is_some_and(|want| r.library.iter().any(|l| &l.id == want)));
                if found {
                    hops_found += 1;
                } else {
                    ok = false;
                }
                match &h.sentence {
                    Some(s) => at = (h.paper.clone(), s.clone(), None),
                    None => break,
                }
            }
            if ok {
                reached += 1;
            }
            let primary = c.hops.last().map(|h| h.paper.clone()).unwrap_or_else(|| c.paper.clone());
            if let Some(pid) = id_of.get(&primary) {
                if let Some(text) = lib.paper_text(pid) {
                    let ps = crate::claims::claim_passages(text.text.clone(), c.claim.clone(), 5);
                    if crate::claims::quote_in(&c.primary_passage, &ps).is_some() {
                        top5 += 1;
                    }
                }
                if lib.anchor_highlight(pid.clone(), c.primary_passage.clone(), None).is_ok() {
                    highlighted += 1;
                }
            }
        }
        rows.push(json!({"stratum": stratum, "cases": cases.len(), "hops": hops_total, "hops_found": hops_found, "primary_reached": reached,
                         "primary_passage_in_top5": top5, "primary_highlighted": highlighted}));
    }
    println!("{}", serde_json::to_string_pretty(&json!(rows)).unwrap());
}
