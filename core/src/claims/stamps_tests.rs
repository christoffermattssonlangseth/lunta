//! Approvals that survive revisions: the placed sentence the panels key on, and the evidence
//! stamps and their recheck. Synthetic text only.

use super::super::{citing_parts, judge, ClaimEvidence, ClaimPaper, ClaimPassage, CiteSpan};
use super::*;
use crate::model::{FileKind, PaperMeta};
use crate::store::OpKind;
use std::sync::Arc;

fn u16(text: &str, part: &str, nth: usize) -> (u32, u32) {
    let b = text.match_indices(part).nth(nth).unwrap().0;
    let s = text[..b].encode_utf16().count() as u32;
    (s, s + part.encode_utf16().count() as u32)
}

/// The placed sentence of the `nth` citation `part`, the other citations `others` (all their occurrences).
fn placed_of(text: &str, part: &str, nth: usize, others: &[&str]) -> String {
    let (s, e) = u16(text, part, nth);
    let mut o = vec![];
    for p in others {
        for (b, _) in text.match_indices(p) {
            let a = text[..b].encode_utf16().count() as u32;
            let span = CiteSpan { start: a, end: a + p.encode_utf16().count() as u32 };
            if span.start != s {
                o.push(span);
            }
        }
    }
    citing_parts(text, s, e, &o, "").1
}

#[test]
fn the_citations_place_is_kept_and_nothing_else_changes() {
    let t = "Microglia are immune cells. Iron-laden microglia rim chronic lesions [1]. Next one.";
    assert_eq!(placed_of(t, "[1]", 0, &[]), "Iron-laden microglia rim chronic lesions <HERE>.");
    // case and symbols as written
    let t = "In CD8+ T cells, IFN-γ rose at 10 µM (p < 0.05) [2].";
    assert_eq!(placed_of(t, "[2]", 0, &[]), "In CD8+ T cells, IFN-γ rose at 10 µM (p < 0.05) <HERE>.");
    // a narrative citation before the sentence's first word, a number after the full stop
    let t = "Old text here. Smith et al. (2020) showed that lesions expand.";
    assert_eq!(placed_of(t, "Smith et al. (2020)", 0, &[]), "<HERE> showed that lesions expand.");
    let t = "Iron accumulates in microglia.12 Remyelination fails in old lesions.";
    assert_eq!(placed_of(t, "12", 0, &[]), "Iron accumulates in microglia. <HERE>");
}

#[test]
fn what_must_not_keep_an_approval() {
    let swap_a = "X increased [A], while Y decreased [B].";
    let swap_b = "X increased [B], while Y decreased [A].";
    // [A] was where [B] is now: the claim without citations is the same, the placed one isn't
    assert_eq!(citing_parts(swap_a, 12, 15, &[CiteSpan { start: 34, end: 37 }], "").0.claim, citing_parts(swap_b, 34, 37, &[CiteSpan { start: 12, end: 15 }], "").0.claim);
    assert_ne!(placed_of(swap_a, "[A]", 0, &["[B]"]), placed_of(swap_b, "[A]", 0, &["[B]"]));
    assert_ne!(placed_of(swap_a, "[B]", 0, &["[A]"]), placed_of(swap_b, "[B]", 0, &["[A]"]));
    // signs, inequalities, units, genotypes, case: each a different sentence
    let pairs = [
        ("The effect was significant (p < 0.05) [1].", "The effect was significant (p > 0.05) [1]."),
        ("Expression rose in CD8+ cells [1].", "Expression rose in CD8− cells [1]."),
        ("Cells were treated with 10 µM drug [1].", "Cells were treated with 10 mM drug [1]."),
        ("Cells were treated with 10 µM drug [1].", "Cells were treated with 10 µm drug [1]."),
        ("Lesions were larger in Trem2−/− mice [1].", "Lesions were larger in Trem2+/− mice [1]."),
        ("Lesions were larger in Trem2−/− mice [1].", "Lesions were larger in Trem2−/+ mice [1]."),
        ("Myelin increased after treatment [1].", "Myelin decreased after treatment [1]."),
        ("Remyelination was not impaired [1].", "Remyelination was impaired [1]."),
        ("Microglia precede neuronal loss [1].", "Neuronal loss precedes microglia [1]."),
        ("The MS cohort differed [1].", "The ms cohort differed [1]."),
    ];
    for (a, b) in pairs {
        assert_ne!(placed_of(a, "[1]", 0, &[]), placed_of(b, "[1]", 0, &[]), "{a} / {b}");
    }
    // restructured: one sentence split in two, or the citation moved to the other half
    let one = "Microglia take up iron and drive lesion expansion [1].";
    let split = "Microglia take up iron. They drive lesion expansion [1].";
    assert_ne!(placed_of(one, "[1]", 0, &[]), placed_of(split, "[1]", 0, &[]));
    let moved = "Microglia take up iron [1] and drive lesion expansion.";
    assert_ne!(placed_of(one, "[1]", 0, &[]), placed_of(moved, "[1]", 0, &[]));
}

#[test]
fn what_keeps_an_approval() {
    // spacing, and an unrelated citation added (or taken out) elsewhere in the sentence
    let a = "Iron-laden microglia rim chronic lesions [1], unlike early ones.";
    let b = "Iron-laden  microglia rim chronic lesions [1], unlike early ones [7].";
    assert_eq!(placed_of(a, "[1]", 0, &[]), placed_of(b, "[1]", 0, &["[7]"]));
    // the sentence before changed: not part of the key (a known limit, as agreed)
    let c = "A new sentence before. Iron-laden microglia rim chronic lesions [1], unlike early ones.";
    assert_eq!(placed_of(a, "[1]", 0, &[]), placed_of(c, "[1]", 0, &[]));
    // renumbered citations: the place is the same
    let d = "Iron-laden microglia rim chronic lesions [12], unlike early ones.";
    assert_eq!(placed_of(a, "[1]", 0, &[]), placed_of(d, "[12]", 0, &[]));
}

#[test]
fn evidence_is_the_sentences_the_quotes_are_in() {
    let passage = "We studied 50 patients. Chronic lesions had a rim of iron-laden microglia in 42 of them. The rims persisted for years. Astrocytes were reactive.";
    assert_eq!(quote_sentences("a rim of iron-laden microglia", passage), vec!["Chronic lesions had a rim of iron-laden microglia in 42 of them."]);
    // pieces joined by "…", and a piece across two sentences
    assert_eq!(quote_sentences("a rim of iron-laden microglia … Astrocytes were reactive", passage).len(), 2);
    assert_eq!(quote_sentences("in 42 of them. The rims persisted", passage).len(), 2);
    let ps = vec![ClaimPassage { text: passage.into(), section: "Results".into(), score: 0.5, bm25: 1.0, start: 0, link: String::new() }];
    let paper = ClaimPaper { paper_id: "p".into(), title: String::new(), label: String::new(), source: ClaimTextSource::FullText, passages: ps, prompt: None };
    // with the model's quote: that sentence only
    let r = judge(&paper, Some("VERDICT: SUPPORTED\nEVIDENCE: [1] \"a rim of iron-laden microglia\""));
    assert_eq!(r.evidence, vec![ClaimEvidence { quote: "a rim of iron-laden microglia".into(), section: "Results".into(), link: r.evidence[0].link.clone() }]);
    assert_eq!(evidence_hashes(&r), vec![sentence_hash("Chronic lesions had a rim of iron-laden microglia in 42 of them.")]);
    // without a model: every sentence of the passages shown
    let r = judge(&paper, None);
    assert_eq!(evidence_hashes(&r).len(), 4);
    // case, quotes, dashes and spacing aside
    assert_eq!(sentence_hash("Rims  persisted — for years."), sentence_hash("rims persisted - for years."));
    assert_ne!(sentence_hash("Rims persisted for years."), sentence_hash("Rims persisted for months."));
}

const TEXT: &str = "Iron rims in lesions
Abstract
Chronic active lesions are surrounded by a rim of iron-laden microglia that sustain inflammation.
Results
We found that chronic active lesions had a rim of iron-laden microglia in 42 of 50 patients, whereas inactive lesions had none. The rims persisted for years.
";

fn library() -> (tempfile::TempDir, Arc<Library>) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::open(d.path().join("lib").to_string_lossy().into(), d.path().join("cache").to_string_lossy().into(), "test".into()).unwrap();
    (d, l)
}

fn ask(l: &Library, body: Value) -> Value {
    let (st, v) = l.claims_answer(&body.to_string(), None);
    assert_eq!(st, 200, "{v}");
    v
}

#[test]
fn stamps_and_the_recheck_through_the_api() {
    let (_d, l) = library();
    let id = l.add_paper(PaperMeta { title: "Iron rims".into(), authors: vec!["Ada Synth".into()], date: "2024".into(), doi: "10.5555/Synthetic.1".into(), ..Default::default() }, None, None, Some(TEXT.into())).unwrap().id;
    let abs = l.add_paper(PaperMeta { title: "Remyelination".into(), authors: vec!["Bo Synth".into()], date: "2020".into(), abstract_text: "Remyelination is common in early lesions. It declines with age.".into(), ..Default::default() }, None, None, None).unwrap().id;
    let text = "Microglia are immune cells. Chronic active lesions have a rim of iron-laden microglia [1]. Next.";
    let (s, e) = u16(text, "[1]", 0);
    let body = json!({"text": text, "start": s, "end": e, "ids": [id, abs, "gone"], "judge": false});
    let v = ask(&l, body.clone());
    assert_eq!(v["placed"], "Chronic active lesions have a rim of iron-laden microglia <HERE>.");
    let st = &v["results"][0]["stamp"];
    assert_eq!((st["source"].as_str(), st["doi"].as_str(), st["switchedAt"].as_i64()), (Some("fullText"), Some("10.5555/synthetic.1"), Some(0)));
    assert_eq!(st["text"].as_str().unwrap().len(), 16);
    let ev: Vec<String> = st["evidence"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_string()).collect();
    assert!(!ev.is_empty() && ev.len() <= MAX_EVIDENCE);
    assert_eq!(v["results"][1]["stamp"]["source"], "abstract");
    assert_eq!(v["results"][2]["stamp"], json!({"source": "missing", "doi": "", "switchedAt": 0, "notices": [], "text": "", "evidence": []}));

    // the reading view made again: other line breaks, same words → the same fingerprint
    let reflowed = TEXT.replace("50 patients, whereas", "50 patients,\nwhereas");
    l.attach_file(id.clone(), FileKind::Fulltext, reflowed.into_bytes()).unwrap();
    let again = ask(&l, body.clone());
    assert_eq!(again["results"][0]["stamp"]["text"], st["text"]);
    // a tag edit or a note changes nothing either
    l.set_tag(id.clone(), "rims".into(), true).unwrap();
    assert_eq!(ask(&l, body.clone())["results"][0]["stamp"], again["results"][0]["stamp"]);

    // a word changed outside the approved sentences, of the same length: the fingerprint differs,
    // the recheck finds the approved sentences still there
    let edited = TEXT.replace("for years", "for month");
    assert_eq!(edited.len(), TEXT.len());
    l.attach_file(id.clone(), FileKind::Fulltext, edited.clone().into_bytes()).unwrap();
    let changed = ask(&l, body.clone());
    assert_ne!(changed["results"][0]["stamp"]["text"], st["text"]);
    let first = sentence_hash("Chronic active lesions are surrounded by a rim of iron-laden microglia that sustain inflammation.");
    let gone = sentence_hash("The rims persisted for years.");
    let r = ask(&l, json!({"revalidate": [{"id": id, "evidence": [first, gone]}, {"id": "gone", "evidence": [first]}]}));
    assert_eq!(r["papers"][0]["present"], json!([true, false]));
    assert_eq!(r["papers"][0]["text"], changed["results"][0]["stamp"]["text"]);
    assert_eq!((r["papers"][1]["source"].as_str(), &r["papers"][1]["present"]), (Some("missing"), &json!([false])));
    // a fix inside an approved sentence (a hyphen the converter now joins) is a change
    l.attach_file(id.clone(), FileKind::Fulltext, edited.replace("iron-laden microglia that", "iron-laden micro- glia that").into_bytes()).unwrap();
    assert_eq!(ask(&l, json!({"revalidate": [{"id": id, "evidence": [first]}]}))["papers"][0]["present"], json!([false]));

    // a paper the document has under another id: found by DOI, as for the check
    let r = ask(&l, json!({"revalidate": [{"id": "doc-1", "evidence": [first]}], "papers": {"doc-1": {"doi": "10.5555/Synthetic.1"}}}));
    assert_eq!((r["papers"][0]["id"].as_str(), r["papers"][0]["source"].as_str()), (Some("doc-1"), Some("fullText")));

    // a correction arrives, and the paper is switched: both in the stamp, notices sorted
    let mut u = crate::checks::PaperUpdates::default();
    u.notices = vec![
        crate::checks::EditorialNotice { kind: "retraction".into(), label: "Retraction".into(), doi: "10.5555/R".into(), date: "2026-01-02".into(), source: "publisher".into() },
        crate::checks::EditorialNotice { kind: "correction".into(), label: "Correction".into(), doi: "10.5555/C".into(), date: "2025-05-01".into(), source: "publisher".into() },
    ];
    u.switched_at = 1_700_000_000_000;
    l.op(OpKind::SetUpdates { paper: id.clone(), updates: u }).unwrap();
    let st = ask(&l, body.clone())["results"][0]["stamp"].clone();
    assert_eq!(st["switchedAt"], 1_700_000_000_000i64);
    assert_eq!(st["notices"].as_array().unwrap().iter().map(|n| n["kind"].as_str().unwrap()).collect::<Vec<_>>(), vec!["correction", "retraction"]);
    assert_eq!(st["notices"][0]["doi"], "10.5555/c");

    // the full text gone: the abstract (none here) → no text
    let (_d2, l2) = library();
    let only = l2.add_paper(PaperMeta { title: "T".into(), ..Default::default() }, None, None, None).unwrap().id;
    let v = ask(&l2, json!({"claim": "Iron rims grow.", "ids": [only]}));
    assert_eq!((v["results"][0]["stamp"]["source"].as_str(), v["results"][0]["stamp"]["text"].as_str()), (Some("none"), Some("")));
    assert_eq!(v["placed"], "");
}
