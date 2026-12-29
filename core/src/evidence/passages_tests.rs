//! find_passages on small papers made up for the tests: the tokeniser, cues, passages and their
//! offsets, ranking across papers, selection, filters and coverage.

use super::*;
use crate::evidence::{from_html, from_plain};
use std::sync::Arc;

fn lib() -> (tempfile::TempDir, Arc<Library>) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::open(d.path().join("lib").display().to_string(), d.path().join("cache").display().to_string(), "test".into()).unwrap();
    (d, l)
}

fn paper(l: &Library, title: &str, text: &str) -> String {
    let meta = PaperMeta { title: title.into(), authors: vec!["Ada Tester".into()], date: "2024".into(), ..Default::default() };
    l.add_paper(meta, None, None, Some(text.into())).unwrap().id
}

fn q(id: &str, text: &str) -> PassageQuery {
    PassageQuery { id: id.into(), text: text.into(), ..Default::default() }
}

fn has(terms: &[String], t: &str) -> bool {
    terms.iter().any(|x| x == t)
}

// ---------------------------------------------------------------- words

#[test]
fn scientific_tokens_are_kept() {
    let t = search_terms("Aβ plaques in MS and AD mice, KO versus WT");
    for w in ["Aβ", "MS", "AD", "KO", "WT", "plaque", "mice"] {
        assert!(has(&t, w), "{w} in {t:?}");
    }
    assert!(!has(&t, "in") && !has(&t, "and"), "{t:?}");
    // a lower-case "ms" is milliseconds, not multiple sclerosis
    let t = search_terms("a delay of 10 ms");
    assert!(!has(&t, "ms") && !has(&t, "MS"), "{t:?}");
    assert!(has(&t, "10"));
}

#[test]
fn marker_and_genotype_suffixes() {
    let neg = search_terms("CD8− T cells");
    let pos = search_terms("CD8+ T cells");
    assert!(has(&neg, "cd8-") && has(&neg, "cd8"), "{neg:?}");
    assert!(has(&pos, "cd8+") && has(&pos, "cd8"), "{pos:?}");
    assert!(!has(&neg, "cd8+") && !has(&pos, "cd8-"));
    let ko = search_terms("Trem2−/− mice and Trem2+/- littermates");
    assert!(has(&ko, "trem2-/-") && has(&ko, "trem2+/-") && has(&ko, "trem2"), "{ko:?}");
    // the ASCII hyphen and the Unicode minus are one
    assert_eq!(search_terms("Trem2-/-"), search_terms("Trem2−/−"));
    let glued = search_terms("CD4+CD25+ regulatory cells");
    assert!(has(&glued, "cd4+") && has(&glued, "cd25+"), "{glued:?}");
    let il = search_terms("IL-6 and pro-inflammatory");
    assert!(has(&il, "il-6") && has(&il, "IL") && has(&il, "pro-inflammatory") && has(&il, "inflammatory"), "{il:?}");
    // a slash between words splits them
    let mm = search_terms("microglia/macrophages");
    assert!(has(&mm, "microglia") && has(&mm, "macrophage"), "{mm:?}");
    // a hyphen at a line's end is no marker
    assert!(has(&search_terms("pre- and post-synaptic"), "pre"));
}

#[test]
fn negations_and_order_words_are_words_here() {
    let t = search_terms("No change, not before however without after");
    for w in ["no", "not", "before", "however", "without", "after"] {
        assert!(has(&t, w), "{w} in {t:?}");
    }
    // the citation checks' words are as they were
    assert!(crate::claims::terms("not before MS").is_empty());
}

// ---------------------------------------------------------------- cues

fn cue_kinds(s: &str) -> Vec<(CueKind, String)> {
    let chars: Vec<char> = s.chars().collect();
    let sentences = claims::sentence_bounds(&chars);
    cues_in(&chars, &sentences).into_iter().map(|(c, _)| (c.kind, chars[c.start..c.end].iter().collect())).collect()
}

#[test]
fn cues_with_their_words() {
    assert_eq!(
        cue_kinds("Microglial activation did not precede neuronal loss."),
        vec![(CueKind::Negation, "not".to_string()), (CueKind::Temporal, "precede".to_string())]
    );
    // "no" of "no significant" is nonsignificance language, not a negation as well
    assert_eq!(
        cue_kinds("There was no significant difference between groups (p > 0.05)."),
        vec![(CueKind::NonsignificanceLanguage, "no significant".to_string()), (CueKind::NonsignificanceLanguage, "p > 0.05".to_string())]
    );
    assert_eq!(cue_kinds("However, the cells didn’t divide."), vec![(CueKind::Contrast, "However".to_string()), (CueKind::Negation, "didn’t".to_string())]);
    // "independent of" strengthens an association: no cue (evidence/tests.rs's rim lesion paper)
    assert!(cue_kinds("Patients with four or more rim lesions had a 42% higher risk of disability progression, independent of age and lesion volume.").is_empty());
    assert_eq!(CueKind::parse("nonsignificance_language"), Some(CueKind::NonsignificanceLanguage));
    assert_eq!(CueKind::parse("Negation"), Some(CueKind::Negation));
    assert_eq!(CueKind::parse("null_result"), None);
}

// ---------------------------------------------------------------- passages

const VIEW: &str = r#"<html><body>
<section><h1>Introduction</h1><p>Chronic active lesions in multiple sclerosis have a rim of iron-laden microglia.</p></section>
<section><h1>Results</h1><p>Patients with four or more rim lesions had a <i>42%</i> higher risk of disability progression &amp; faster atrophy.</p>
<p>Neither group improved.</p>
<table><tr><th>Age</th><th>EDSS</th></tr><tr><td>41</td><td>2.5</td></tr></table>
<p>Short label</p>
<h2>Subgroups</h2><p>In the subgroup with Aβ pathology, rims were twice as common as in the others.</p></section>
<section><h1>References</h1><ol><li>Absinta M, et al. Persistent 7-tesla phase rim predicts poor outcome. JAMA Neurol. 2019.</li></ol></section>
</body></html>"#;

#[test]
fn passages_are_the_sections_own_words_at_their_offsets() {
    let t = from_html(VIEW);
    let list = text_passages(&t, &[]).unwrap();
    assert!(!list.is_empty());
    for (sid, _, start, text) in &list {
        let i = t.find(sid).unwrap();
        let section: Vec<char> = t.section_text(i, false).chars().collect();
        let at: String = section[*start..*start + text.chars().count()].iter().collect();
        assert_eq!(&at, text, "{sid} at {start}");
    }
    let texts: Vec<&str> = list.iter().map(|x| x.3.as_str()).collect();
    // the short sentence stays, with the paragraph before it
    assert!(texts.iter().any(|x| x.contains("faster atrophy.\nNeither group improved.")), "{texts:?}");
    // no table rows, short labels, or references
    assert!(!texts.iter().any(|x| x.contains(" | ") || x.contains("Short label") || x.contains("Absinta")), "{texts:?}");
    // sections by name: Results with its subsection; none in the paper: None
    let results = text_passages(&t, &["results".into()]).unwrap();
    assert!(results.iter().any(|x| x.1 == "Results") && results.iter().any(|x| x.1 == "Subgroups"));
    assert!(!results.iter().any(|x| x.1 == "Introduction"));
    assert_eq!(text_passages(&t, &["Methods".into()]), None);
}

#[test]
fn a_long_paragraph_in_runs_of_sentences() {
    let sentence = "Microglia were counted in every second section of the hippocampus by two raters. ";
    let text = format!("Results\n{}\n", sentence.repeat(20).trim());
    let t = from_plain(&text);
    let list = text_passages(&t, &[]).unwrap();
    assert!(list.len() >= 2, "{}", list.len());
    for (_, _, _, p) in &list {
        assert!(p.chars().count() <= 700, "{}", p.chars().count());
        assert!(p.ends_with('.'));
    }
}

// ---------------------------------------------------------------- the search

#[test]
fn ranked_across_papers_with_order_words() {
    let (_d, l) = lib();
    let before = paper(&l, "Before", "Results\nMicroglial activation occurred before neuronal loss in the hippocampus of the mice.\n");
    let after = paper(&l, "After", "Results\nMicroglial activation occurred after neuronal loss in the hippocampus of the mice.\n");
    let other = paper(&l, "Other", "Results\nAstrocytes were counted in the cortex of aged rats with a stereological method.\n");
    let scope = vec![before.clone(), after.clone(), other.clone()];
    let r = l.find_passages(&scope, &[q("q1", "microglial activation after neuronal loss")], &PassageOptions::default()).unwrap();
    assert_eq!(r.hits[0].paper_id, after, "{:?}", r.hits);
    assert_eq!(r.hits.len(), 2, "{:?}", r.hits);
    assert_eq!(r.per_query[0].matched, 2);
    assert_eq!(r.per_query[0].returned, 2);
    assert_eq!(r.coverage.searched, 3);
    let h = &r.hits[0];
    assert_eq!(h.source, PassageSource::FullText);
    assert_eq!((h.section.as_str(), h.section_id.as_str()), ("Results", "s1"));
    assert_eq!(h.matched[0].rank, 1);
    assert!(h.matched[0].words.contains(&"after".to_string()), "{:?}", h.matched[0].words);
    assert!(h.cues.iter().any(|c| c.kind == CueKind::Temporal && c.text == "after" && c.with_query_words));
    assert!(h.link.starts_with("lunta://open?id="));
    // offsets as read_section has them
    let t = l.paper_text(&after).unwrap();
    let sec: Vec<char> = t.section_text(t.find(&h.section_id).unwrap(), false).chars().collect();
    assert_eq!(sec[h.start..h.end].iter().collect::<String>(), h.text);
    assert!(!r.truncated, "{:?}", r.truncated_because);
}

#[test]
fn empty_results_say_what_was_searched() {
    let (_d, l) = lib();
    let a = paper(&l, "A", "Results\nMicroglial activation occurred before neuronal loss in the hippocampus of the mice.\n");
    let abs = l
        .add_paper(PaperMeta { title: "Abstract only".into(), abstract_text: "Zebrafish regrow their spinal cord after injury within weeks.".into(), ..Default::default() }, None, None, None)
        .unwrap()
        .id;
    let bare = l.add_paper(PaperMeta { title: "Nothing here".into(), ..Default::default() }, None, None, None).unwrap().id;
    let scope = vec![a.clone(), abs.clone(), bare.clone(), "no-such-id".into()];
    let r = l.find_passages(&scope, &[q("none", "cardiac fibroblast proliferation"), q("fish", "zebrafish spinal cord injury")], &PassageOptions::default()).unwrap();
    assert_eq!(r.per_query[0].matched, 0);
    assert_eq!(r.per_query[0].returned, 0);
    let c = &r.coverage;
    assert_eq!((c.in_scope, c.searched, c.abstract_only, c.no_text), (4, 2, 1, 1), "{c:?}");
    assert_eq!(c.not_in_library, vec!["no-such-id".to_string()]);
    // the abstract is searched, and marked as such
    assert_eq!(r.hits.len(), 1);
    assert_eq!((r.hits[0].source, r.hits[0].section_id.as_str(), r.hits[0].paper_id.as_str()), (PassageSource::Abstract, "", abs.as_str()));
    assert_eq!(r.hits[0].start, 0);
}

#[test]
fn at_most_per_paper_and_limit() {
    let (_d, l) = lib();
    let lines: String = (1..=5).map(|i| format!("Microglia proliferated near amyloid plaques in cohort number {i} of the study.\n")).collect();
    let many = paper(&l, "Many", &format!("Results\n{lines}"));
    let one = paper(&l, "One", "Results\nMicroglia proliferated near amyloid plaques in the aged mice.\n");
    let r = l.find_passages(&[many.clone(), one.clone()], &[q("q", "microglia proliferated amyloid plaques")], &PassageOptions::default()).unwrap();
    assert_eq!(r.hits.iter().filter(|h| h.paper_id == many).count(), 2);
    assert_eq!(r.hits.iter().filter(|h| h.paper_id == one).count(), 1);
    assert_eq!(r.per_query[0].matched, 6);
    assert!(r.truncated && r.truncated_because == vec!["per_paper"], "{:?}", r.truncated_because);
    let r = l.find_passages(&[many.clone()], &[q("q", "microglia plaques")], &PassageOptions { limit: 1, per_paper: 5, ..Default::default() }).unwrap();
    assert_eq!(r.hits.len(), 1);
    assert_eq!(r.truncated_because, vec!["limit"]);
}

#[test]
fn scope_bounds_and_exclusions() {
    let (_d, l) = lib();
    let ids: Vec<String> = (0..3).map(|i| paper(&l, &format!("P{i}"), "Results\nMicroglia proliferated near amyloid plaques in aged mice.\n")).collect();
    let small = PassageOptions { max_papers: 2, ..Default::default() };
    let e = l.find_passages(&ids, &[q("q", "microglia")], &small).unwrap_err().to_string();
    assert!(e.contains("3 papers") && e.contains("at most 2"), "{e}");
    let r = l.find_passages(&ids, &[q("q", "microglia")], &PassageOptions { exclude_ids: vec![ids[0].clone()], ..small.clone() }).unwrap();
    assert_eq!((r.coverage.in_scope, r.coverage.excluded), (2, 1));
    assert!(r.hits.iter().all(|h| h.paper_id != ids[0]));
    assert!(l.find_passages(&ids, &[], &PassageOptions::default()).is_err());
    assert!(l.find_passages(&ids, &[q("q", "the and of")], &PassageOptions::default()).unwrap_err().to_string().contains("no words"));
    assert!(l.find_passages(&ids, &[q("a", "microglia"), q("a", "plaques")], &PassageOptions::default()).unwrap_err().to_string().contains("two queries"));
    // the text budget: papers past it are listed, not searched
    let r = l.find_passages(&ids, &[q("q", "microglia")], &PassageOptions { text_budget: 120, ..Default::default() }).unwrap();
    assert_eq!(r.coverage.searched + r.coverage.over_budget.len(), 3);
    assert!(!r.coverage.over_budget.is_empty() && r.truncated_because.contains(&"text_budget"), "{:?}", r.coverage);
}

#[test]
fn phrases_and_required_expressions() {
    let (_d, l) = lib();
    let ms = paper(&l, "MS", "Results\nIn MS, microglial activation did not precede neuronal loss in the cortex.\n");
    let ms_time = paper(&l, "ms", "Results\nMicroglial activation and neuronal loss were measured every 10 ms in the slice.\n");
    let scope = vec![ms.clone(), ms_time.clone()];
    // "MS" with its case: milliseconds don't count
    let r = l.find_passages(&scope, &[PassageQuery { require_any: vec!["MS".into()], ..q("q", "microglial activation neuronal loss") }], &PassageOptions::default()).unwrap();
    assert_eq!(r.hits.iter().map(|h| h.paper_id.as_str()).collect::<Vec<_>>(), vec![ms.as_str()]);
    // a phrase counts, and is reported
    let r = l.find_passages(&scope, &[PassageQuery { phrases: vec!["did not precede".into()], ..q("q", "neuronal loss") }], &PassageOptions::default()).unwrap();
    assert_eq!(r.hits[0].paper_id, ms);
    assert_eq!(r.hits[0].matched[0].phrases, vec!["did not precede".to_string()]);
    // a phrase alone is a query
    let r = l.find_passages(&scope, &[PassageQuery { id: "p".into(), phrases: vec!["every 10 ms".into()], ..Default::default() }], &PassageOptions::default()).unwrap();
    assert_eq!(r.hits.len(), 1);
    assert_eq!(r.hits[0].paper_id, ms_time);
}

#[test]
fn required_cues_in_the_sentence_with_the_words() {
    let (_d, l) = lib();
    let neg = paper(&l, "Neg", "Results\nMicroglial activation was not associated with neuronal loss in these mice.\n");
    let pos = paper(&l, "Pos", "Results\nMicroglial activation was associated with neuronal loss in these mice.\n");
    // the negation is in another sentence than the query's words: it doesn't count
    let far = paper(&l, "Far", "Results\nMicroglial activation was associated with neuronal loss in these mice. Body weight did not change.\n");
    let scope = vec![neg.clone(), pos.clone(), far.clone()];
    let query = PassageQuery { require_cues: vec![CueKind::Negation, CueKind::NonsignificanceLanguage], ..q("q", "microglial activation neuronal loss") };
    let r = l.find_passages(&scope, &[query, q("broad", "microglial activation neuronal loss")], &PassageOptions::default()).unwrap();
    assert_eq!(r.per_query[0].matched, 1, "{:?}", r.per_query);
    assert_eq!(r.per_query[1].matched, 3);
    let h = r.hits.iter().find(|h| h.paper_id == neg).unwrap();
    assert_eq!(h.matched.len(), 2, "matched both queries: {:?}", h.matched);
    let f = r.hits.iter().find(|h| h.paper_id == far).unwrap();
    assert!(f.cues.iter().any(|c| c.text == "not" && !c.with_query_words), "{:?}", f.cues);
}

#[test]
fn cue_slots_keep_places_for_other_papers() {
    let (_d, l) = lib();
    let strong: Vec<String> = (0..4)
        .map(|i| paper(&l, &format!("S{i}"), &format!("Results\nTau spreading from the entorhinal cortex to the hippocampus was seen in cohort {i}.\n")))
        .collect();
    let weak = paper(&l, "W", "Results\nIn contrast, tau did not reach the hippocampus in the aged animals of this colony.\n");
    let mut scope = strong.clone();
    scope.push(weak.clone());
    let query = [q("q", "tau spreading entorhinal cortex hippocampus")];
    let plain = l.find_passages(&scope, &query, &PassageOptions { limit: 4, cue_slots: false, ..Default::default() }).unwrap();
    assert!(plain.hits.iter().all(|h| h.paper_id != weak && h.selected_by == "rank"), "{:?}", plain.hits);
    let cued = l.find_passages(&scope, &query, &PassageOptions { limit: 4, cue_slots: true, ..Default::default() }).unwrap();
    assert_eq!(cued.hits.len(), 4);
    let w = cued.hits.iter().find(|h| h.paper_id == weak).expect("the cued paper gets a place");
    assert_eq!(w.selected_by, "cue_slot");
    assert_eq!(cued.hits.iter().filter(|h| h.selected_by == "rank").count(), 3);
}

#[test]
fn papers_kept_away_from_ai_and_notes_are_not_searched() {
    let (d, l) = lib();
    let open = paper(&l, "Open", "Results\nMicroglia proliferated near amyloid plaques in aged mice.\n");
    let secret = paper(&l, "Secret", "Results\nMicroglia proliferated near amyloid plaques in the confidential cohort.\n");
    l.add_highlight(open.clone(), "Microglia proliferated".into(), None, "yellow".into(), "zebrafishnote of mine".into()).unwrap();
    l.set_keep_from_ai(secret.clone(), true).unwrap();
    let scope = vec![open.clone(), secret.clone()];
    // the app's library: the locked paper is left out all the same, as if it weren't there
    let r = l.find_passages(&scope, &[q("q", "microglia plaques")], &PassageOptions::default()).unwrap();
    assert!(r.hits.iter().all(|h| h.paper_id != secret && !h.text.contains("confidential")));
    assert_eq!(r.coverage.not_in_library, vec![secret.clone()]);
    // the agent's library doesn't have it at all
    let agent = Library::open_for_agent(d.path().join("lib").display().to_string(), d.path().join("agent").display().to_string(), "agent-t".into()).unwrap();
    let r = agent.find_passages(&scope, &[q("q", "microglia plaques confidential")], &PassageOptions::default()).unwrap();
    assert!(r.hits.iter().all(|h| h.paper_id != secret && !h.text.contains("confidential")), "{:?}", r.hits);
    assert!(r.coverage.not_in_library.contains(&secret));
    // notes are not text of the paper
    let r = l.find_passages(&[open.clone()], &[q("q", "zebrafishnote")], &PassageOptions::default()).unwrap();
    assert!(r.hits.is_empty());
}

#[test]
fn scope_from_a_collection_and_a_tag() {
    let (_d, l) = lib();
    let a = paper(&l, "A", "Results\nMicroglia proliferated near amyloid plaques.\n");
    let b = paper(&l, "B", "Results\nMicroglia proliferated near amyloid plaques.\n");
    let c = paper(&l, "C", "Results\nMicroglia proliferated near amyloid plaques.\n");
    let col = l.create_collection("Review".into(), None).unwrap();
    l.set_membership(col.id.clone(), a.clone(), true).unwrap();
    l.set_tag(b.clone(), "amyloid".into(), true).unwrap();
    let s = l.passage_scope(&[c.clone(), a.clone()], Some(col.id.clone()), Some("amyloid".into()));
    assert_eq!(s, vec![c, a, b]);
}
