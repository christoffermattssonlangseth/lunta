//! Add Without Online Lookups (`OpKind::AddProtectedPaper`, `Library::add_protected_paper`): one
//! record, safe however much of it is there; older versions skip it; never merged with anything
//! automatically; nothing looked up for it; no automatic citation key.

use super::*;

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("lunta-protected-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn open(root: &std::path::Path, device: &str) -> Arc<Library> {
    let cache = root.parent().unwrap().join(format!("{}-cache-{device}", root.file_name().unwrap().to_string_lossy()));
    Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), device.into()).unwrap()
}

fn open_agent(root: &std::path::Path) -> Arc<Library> {
    let cache = root.parent().unwrap().join(format!("{}-cache-agent", root.file_name().unwrap().to_string_lossy()));
    Library::open_for_agent(root.to_string_lossy().into(), cache.to_string_lossy().into(), "agent-t".into()).unwrap()
}

fn manuscript() -> PaperMeta {
    PaperMeta {
        title: "Confidential manuscript on remyelinating oligodendrocytes".into(),
        authors: vec!["Petra Kukanja".into(), "Ada Reviewed".into()],
        date: "2024".into(),
        journal: "Cell".into(),
        doi: "10.5555/under.review.1".into(),
        ..Default::default()
    }
}

fn ordinary() -> PaperMeta {
    PaperMeta { title: "An ordinary published paper on oligodendrocytes".into(), authors: vec!["Petra Kukanja".into()], date: "2024".into(), ..Default::default() }
}

fn ops_of(root: &std::path::Path, device: &str) -> Vec<String> {
    std::fs::read_to_string(root.join("ops").join(format!("{device}.jsonl"))).unwrap_or_default().lines().map(String::from).collect()
}

#[test]
fn a_protected_add_is_one_record_with_both_settings() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_protected_paper(manuscript(), Some(b"%PDF-1.4 test".to_vec()), None, Some("The text.\n".into()), true, true).unwrap();
    assert!(p.keep_from_ai && p.no_lookups && p.has_pdf);
    let ops = ops_of(&root, "mac");
    assert_eq!(ops.len(), 1, "one record, no SetCiteKey or lock after it: {ops:?}");
    assert!(ops[0].contains("\"op\":\"add_protected_paper\"") && ops[0].contains("\"keep_from_ai\":true") && ops[0].contains("\"no_lookups\":true"), "{}", ops[0]);
    // another device sees it protected from the first record
    let ipad = open(&root, "ipad");
    let q = ipad.paper(p.id.clone()).unwrap();
    assert!(q.keep_from_ai && q.no_lookups);
    assert_eq!(q.cite_key, store::protected_key(&p.id));
    // turning Keep Away from AI off later is its own op; no online lookups stays
    ipad.set_keep_from_ai(p.id.clone(), false).unwrap();
    mac.refresh().unwrap();
    let q = mac.paper(p.id.clone()).unwrap();
    assert!(!q.keep_from_ai && q.no_lookups);
}

/// Every prefix of the record, alone at the end of the log (being written or synced) or cut
/// short with later records after it: either no paper, or the paper protected; and never any of
/// it for an agent.
#[test]
fn every_truncated_prefix_gives_no_paper_or_a_protected_one() {
    let base = tmp();
    let src = base.join("src");
    let mac = open(&src, "mac");
    let plain = mac.add_paper(ordinary(), None, None, None).unwrap();
    let before = ops_of(&src, "mac");
    let p = mac.add_protected_paper(manuscript(), None, None, Some("Lesions grow at the rim.\n".into()), true, true).unwrap();
    mac.add_highlight(p.id.clone(), "grow at the rim".into(), None, "yellow".into(), "ask the authors".into()).unwrap();
    mac.set_starred(p.id.clone(), true).unwrap();
    mac.set_tag(p.id.clone(), "review".into(), true).unwrap();
    let all = ops_of(&src, "mac");
    let record = all[before.len()].clone();
    assert!(record.contains("add_protected_paper"));
    let after: Vec<String> = all[before.len() + 1..].to_vec();
    assert!(after.len() >= 3, "{after:?}");

    let root = base.join("lib");
    std::fs::create_dir_all(root.join("ops")).unwrap();
    std::fs::create_dir_all(root.join("papers")).unwrap();
    let log = root.join("ops").join("mac.jsonl");
    let head = before.join("\n") + "\n";
    let shown = |l: &Library| {
        let ids: Vec<String> = l.full_papers(PaperFilter::default(), SortKey::Added).into_iter().map(|x| x.id).collect();
        let notes = l.find_annotations(Default::default());
        (ids, notes)
    };
    let mut cut = 0;
    let bytes = record.as_bytes();
    for n in 0..=bytes.len() {
        if !record.is_char_boundary(n) {
            continue;
        }
        let prefix = &record[..n];
        for later in [false, true] {
            let text = if later { format!("{head}{prefix}\n{}\n", after.join("\n")) } else { format!("{head}{prefix}") };
            std::fs::write(&log, &text).unwrap();
            // the apps: no paper, or the paper with both settings
            let app = open(&root, "reader");
            match app.paper(p.id.clone()) {
                None => assert!(app.annotations(p.id.clone()).is_empty()),
                Some(q) => {
                    assert!(q.keep_from_ai && q.no_lookups, "prefix {n} (later records: {later}): unprotected paper");
                    assert_eq!(n, bytes.len(), "only the whole record makes the paper");
                }
            }
            assert!(app.paper(plain.id.clone()).is_some());
            // an agent: never any of it
            let agent = open_agent(&root);
            let (ids, notes) = shown(&agent);
            assert!(!ids.contains(&p.id), "prefix {n} (later records: {later}): the agent lists it");
            assert!(ids.contains(&plain.id) || agent.agent_unavailable().is_some());
            assert!(notes.iter().all(|a| a.paper_id != p.id && a.note != "ask the authors"), "prefix {n}: its note");
            assert!(agent.paper(p.id.clone()).is_none());
            assert!(!agent.search("remyelinating".into(), 10).unwrap_or_default().iter().any(|h| h.paper.id == p.id));
            cut += 1;
        }
    }
    assert!(cut > 2 * 100, "{cut}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A damaged lock (a cut-short `SetKeepFromAi` with records after it): an agent leaves out the
/// paper it names, and when it names none that can be read, the library is unavailable to it.
#[test]
fn a_damaged_lock_hides_its_paper_from_agents() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let a = mac.add_paper(manuscript(), None, None, None).unwrap();
    let b = mac.add_paper(ordinary(), None, None, None).unwrap();
    mac.set_keep_from_ai(a.id.clone(), true).unwrap();
    let ops = ops_of(&root, "mac");
    let lock = ops.iter().position(|l| l.contains("set_keep_from_ai")).unwrap();
    let rec = ops[lock].clone();
    let at = rec.find("\"paper\":\"").unwrap() + 9;
    let write = |cut: usize| {
        let mut v = ops.clone();
        v[lock] = rec[..cut].to_string();
        v.push(ops[0].replace("add_paper", "set_read").split(",\"meta\"").next().unwrap().to_string() + ",\"read\":true}");
        std::fs::write(root.join("ops/mac.jsonl"), v.join("\n") + "\n").unwrap();
    };
    // cut inside the id: papers whose id starts so are left out
    write(at + 6);
    let agent = open_agent(&root);
    assert!(agent.paper(a.id.clone()).is_none());
    assert!(agent.agent_unavailable().is_none());
    assert_eq!(agent.paper(b.id.clone()).is_some(), !b.id.starts_with(&a.id[..6]));
    // cut before the id: unavailable
    write(at - 2);
    let agent = open_agent(&root);
    assert!(agent.agent_unavailable().unwrap().contains("damaged record"));
    // a cut-short record that isn't a lock changes nothing
    let mut v = ops.clone();
    v.insert(1, ops[0][..40].to_string());
    std::fs::write(root.join("ops/mac.jsonl"), v.join("\n") + "\n").unwrap();
    let agent = open_agent(&root);
    assert!(agent.agent_unavailable().is_none() && agent.paper(b.id.clone()).is_some() && agent.paper(a.id.clone()).is_none());
    // a change log not downloaded yet: unavailable to agents, not to the apps
    std::fs::write(root.join("ops/.ipad.jsonl.icloud"), b"").unwrap();
    assert!(open_agent(&root).agent_unavailable().unwrap().contains("syncing"));
    assert!(open(&root, "mac").agent_unavailable().is_none());
}

/// Older versions skip the record as one they don't know (1.4.2 and before: any record they
/// can't read), so they never show the paper; their own records replay as before, and every
/// other paper's citation key is the same with and without it.
#[test]
fn mixed_versions_replay() {
    #[derive(serde::Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OldKind {
        AddPaper { paper: String, meta: PaperMeta },
        SetRead { paper: String, read: bool },
        SetCiteKey { paper: String, key: String },
        SetKeepFromAi { paper: String, keep: bool },
    }
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct OldOp {
        at: i64,
        device: String,
        #[serde(flatten)]
        kind: OldKind,
    }
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    // same authors and year: one base key for all of them
    let p = mac.add_protected_paper(manuscript(), None, None, None, true, true).unwrap();
    let ops = ops_of(&root, "mac");
    assert!(serde_json::from_str::<OldOp>(&ops[0]).is_err(), "an older version can't read it");
    let e = serde_json::from_str::<store::Op>(&ops[0].replace("add_protected_paper", "add_protected_paper_v2")).unwrap_err();
    assert!(e.to_string().contains("unknown variant"), "and skips such records quietly: {e}");
    // an older device's papers, added after it, keys not fixed (as versions before fixed keys wrote them)
    let mut old = String::new();
    let mut olds = vec![];
    for (i, t) in ["First ordinary paper on oligodendrocytes", "Second ordinary paper on oligodendrocytes"].iter().enumerate() {
        let id = format!("old-paper-{i}");
        let m = PaperMeta { title: t.to_string(), ..manuscript() };
        let m = PaperMeta { doi: String::new(), ..m };
        old += &format!("{}\n", serde_json::json!({"at": model::now_ms() + 10 + i as i64, "device": "old", "op": "add_paper", "paper": id, "meta": m}));
        olds.push(id);
    }
    old += &format!("{}\n", serde_json::json!({"at": model::now_ms() + 20, "device": "old", "op": "set_read", "paper": olds[0], "read": true}));
    std::fs::write(root.join("ops/old.jsonl"), &old).unwrap();
    for l in old.lines() {
        assert!(serde_json::from_str::<OldOp>(l).is_ok());
    }
    mac.refresh().unwrap();
    let keys: Vec<String> = olds.iter().map(|id| mac.paper(id.clone()).unwrap().cite_key).collect();
    assert!(mac.paper(olds[0].clone()).unwrap().read);
    // what the older device has: the logs without the record
    let other = tmp().join("lib");
    std::fs::create_dir_all(other.join("ops")).unwrap();
    std::fs::write(other.join("ops/old.jsonl"), &old).unwrap();
    let older = open(&other, "old2");
    assert!(older.paper(p.id.clone()).is_none());
    let theirs: Vec<String> = olds.iter().map(|id| older.paper(id.clone()).unwrap().cite_key).collect();
    assert_eq!(keys, theirs, "the protected paper moved no other paper's key");
    // its own key: from its id, not written, nor invented anew by a BibTeX export
    assert_eq!(mac.paper(p.id.clone()).unwrap().cite_key, store::protected_key(&p.id));
    let bib = mac.export_bibtex(vec![p.id.clone(), olds[0].clone()]);
    assert!(bib.contains(&format!("{{{},", store::protected_key(&p.id))), "{bib}");
    let _ = mac.cite_keys(vec![p.id.clone()]);
    assert!(!ops_of(&root, "mac").iter().any(|l| l.contains("set_cite_key") && l.contains(&p.id)), "its key is never written as its own");
    // a key the user gives it is its own
    assert_eq!(mac.set_cite_key(p.id.clone(), "review2024".into()).unwrap(), "review2024");
    assert_eq!(mac.paper(p.id.clone()).unwrap().cite_key, "review2024");
    // a paper locked later keeps the key it had
    let q = mac.add_paper(ordinary(), None, None, None).unwrap();
    let k = mac.paper(q.id.clone()).unwrap().cite_key;
    mac.set_keep_from_ai(q.id.clone(), true).unwrap();
    assert_eq!(mac.paper(q.id.clone()).unwrap().cite_key, k);
}

#[test]
fn protected_papers_are_never_joined_automatically() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let doi = "10.5555/under.review.1";
    // the published paper there first: a protected add with its DOI is a new paper, the other untouched
    let published = mac.add_paper(PaperMeta { title: "The published version".into(), doi: doi.into(), ..ordinary() }, None, None, None).unwrap();
    let n = ops_of(&root, "mac").len();
    let p = mac.add_protected_paper(manuscript(), Some(b"%PDF-1.4 secret".to_vec()), None, None, true, true).unwrap();
    assert_ne!(p.id, published.id);
    assert_eq!(ops_of(&root, "mac").len(), n + 1);
    assert_eq!(mac.paper(published.id.clone()).unwrap().meta.title, "The published version");
    assert!(!mac.paper(published.id.clone()).unwrap().has_pdf);
    assert_eq!(mac.find_by_doi_to_add(doi.into()).unwrap().id, published.id);

    // the protected one there first: adding, importing or filling in by its DOI never reaches it
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_protected_paper(manuscript(), Some(b"%PDF-1.4 secret".to_vec()), None, None, true, true).unwrap();
    assert!(mac.find_by_doi_to_add(doi.into()).is_none());
    assert!(mac.find_by_input(doi.into()).is_none());
    assert_eq!(mac.find_by_doi(doi.into()).unwrap().id, p.id, "still found as itself (a citation of it)");
    // adding it again by its DOI is refused (since 1.4.5: no plain copy, a_protected_paper_added_again_is_skipped_and_said)
    assert!(mac.start_add(doi.into(), None).is_err());
    assert!(mac.add_paper(PaperMeta { title: "Again".into(), doi: doi.into(), ..Default::default() }, Some(b"%PDF-1.4 other".to_vec()), None, None).is_err());
    // a paper whose looked-up details turn out to name its DOI: not joined with it
    let other = mac.add_paper(PaperMeta { title: "A paper added from a web page".into(), ..Default::default() }, None, None, None).unwrap();
    let now = mac.fill_in(other.id.clone(), PaperMeta { title: "The published version".into(), doi: doi.into(), ..ordinary() }).unwrap();
    assert_eq!(now, other.id);
    assert!(mac.paper(p.id.clone()).is_some() && mac.paper(now.clone()).is_some());
    assert_eq!(std::fs::read(mac.file_path(p.id.clone(), FileKind::Pdf).unwrap()).unwrap(), b"%PDF-1.4 secret");
    let r = mac
        .import_entries(vec![import::ImportEntry { meta: manuscript(), files: vec![], tags: vec!["imported".into()], note: String::new(), added: 0 }])
        .unwrap();
    assert!(!r.paper_ids.contains(&p.id), "an import doesn't merge into it, by DOI or title");
    assert!(mac.paper(p.id.clone()).unwrap().tags.is_empty());
    // a protected paper's own details are never joined into another
    let k = mac.add_protected_paper(PaperMeta { doi: String::new(), ..manuscript() }, None, None, None, true, false).unwrap();
    assert_eq!(mac.fill_in(k.id.clone(), PaperMeta { doi: doi.into(), ..manuscript() }).unwrap(), k.id);
    assert!(mac.paper(k.id.clone()).is_some());
}

#[test]
fn merge_duplicates_keeps_protection_apart() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let doi = "10.5555/same.doi";
    let a = mac.add_paper(PaperMeta { doi: doi.into(), ..ordinary() }, None, None, None).unwrap();
    let b = mac.add_protected_paper(PaperMeta { doi: doi.into(), ..ordinary() }, None, None, None, true, true).unwrap();
    // two ordinary copies are still found beside a protected third
    let c = {
        let id = uuid::Uuid::new_v4().to_string();
        mac.op(OpKind::AddPaper { paper: id.clone(), meta: PaperMeta { doi: doi.into(), ..ordinary() } }).unwrap();
        mac.reindex().unwrap();
        id
    };
    let groups = mac.tidy_duplicates();
    assert_eq!(groups.len(), 1, "{groups:?}");
    let mut ids = groups[0].paper_ids.clone();
    ids.sort();
    let mut want = vec![a.id.clone(), c.clone()];
    want.sort();
    assert_eq!(ids, want);
    assert!(mac.tidy_report().duplicates.iter().all(|g| !g.paper_ids.contains(&b.id)));
    // asked for anyway: refused, nothing changed
    mac.add_highlight(b.id.clone(), "x".into(), None, "yellow".into(), "secret note".into()).ok();
    let n = ops_of(&root, "mac").len();
    for (keep, other) in [(a.id.clone(), b.id.clone()), (b.id.clone(), a.id.clone())] {
        let e = mac.merge_papers(keep, vec![other]).unwrap_err().to_string();
        assert!(e.contains("can't be merged") && e.contains("kept away from AI"), "{e}");
    }
    assert_eq!(ops_of(&root, "mac").len(), n);
    assert!(mac.paper(b.id.clone()).is_some() && mac.paper(a.id.clone()).is_some());
    // locked on another device while this one hadn't seen it: the check just before copying refuses
    let ipad = open(&root, "ipad");
    ipad.set_keep_from_ai(c.clone(), true).unwrap();
    let e = mac.merge_papers(a.id.clone(), vec![c.clone()]).unwrap_err().to_string();
    assert!(e.contains("can't be merged"), "{e}");
    assert!(mac.paper(c.clone()).is_some(), "not moved to Recently Deleted");
    // alike: merged as before
    ipad.set_keep_from_ai(c.clone(), false).unwrap();
    mac.refresh().unwrap();
    mac.merge_papers(a.id.clone(), vec![c.clone()]).unwrap();
}

#[test]
fn nothing_is_looked_up_for_it() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_protected_paper(manuscript(), None, None, None, false, true).unwrap();
    let o = mac.add_paper(PaperMeta { doi: "10.5555/open".into(), ..ordinary() }, None, None, None).unwrap();
    let msg = no_lookups_message();
    assert_eq!(mac.find_pdf(p.id.clone()).unwrap_err().to_string(), msg);
    assert_eq!(mac.paper_connections(p.id.clone(), false).unwrap_err().to_string(), msg);
    assert_eq!(mac.fill_in(p.id.clone(), ordinary()).unwrap_err().to_string(), msg);
    let subjects: Vec<String> = mac.subjects(&[]).into_iter().map(|s| s.id).collect();
    assert_eq!(subjects, vec![o.id.clone()], "the update checks leave it out");
    assert!(mac.subjects(&[p.id.clone()]).is_empty());
    let m = mac.tidy_report().missing;
    assert!(!m.no_doi.contains(&p.id) && !m.no_pdf.contains(&p.id));
    #[cfg(feature = "convert")]
    {
        assert_eq!(mac.finish_add(p.id.clone(), "10.5555/under.review.1".into(), true, None).unwrap_err().to_string(), msg);
        // no PDF here: its reading view is not looked for online
        assert!(mac.make_reading_view(p.id.clone(), None).unwrap_err().to_string().contains("no PDF"));
    }
}

/// A protected paper added again (the app's Add, the extension, a BibTeX or RIS import, Zotero):
/// skipped and said, never a plain copy agents could read and lookups would fill in (owner, 29 Dec).
#[test]
fn a_protected_paper_added_again_is_skipped_and_said() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let kept = mac.add_protected_paper(manuscript(), None, None, Some("The text.\n".into()), true, true).unwrap();
    let n = mac.full_papers(PaperFilter::default(), SortKey::Added).len();

    // by its DOI, and by its title alone
    let e = mac.add_paper(PaperMeta { title: "Anything".into(), doi: "https://doi.org/10.5555/UNDER.REVIEW.1".into(), ..Default::default() }, None, None, None).unwrap_err();
    assert!(e.to_string().contains("already in your library, kept away from AI or added without online lookups"), "{e}");
    let by_title = PaperMeta { doi: String::new(), ..manuscript() };
    assert!(mac.add_paper(by_title.clone(), None, None, None).is_err());
    // Add by identifier
    assert!(mac.start_add("10.5555/under.review.1".into(), None).is_err());

    // an import skips it and counts it; the rest goes in
    let entry = |meta: PaperMeta| import::ImportEntry { meta, ..Default::default() };
    let r = mac.import_entries(vec![entry(manuscript()), entry(by_title), entry(ordinary())]).unwrap();
    assert_eq!((r.added, r.merged, r.kept_protected), (1, 0, 2));
    assert_eq!(mac.full_papers(PaperFilter::default(), SortKey::Added).len(), n + 1);
    // the protected paper is as it was
    let k = mac.paper(kept.id.clone()).unwrap();
    assert!(k.keep_from_ai && k.no_lookups);

    // a paper protected only from lookups is skipped too
    let nl = mac.add_protected_paper(PaperMeta { title: "A preprint kept from online lookups only".into(), doi: "10.5555/nl.2".into(), ..Default::default() }, None, None, None, false, true).unwrap();
    assert!(!nl.keep_from_ai);
    assert!(mac.add_paper(PaperMeta { title: "x".into(), doi: "10.5555/nl.2".into(), ..Default::default() }, None, None, None).is_err());
}

/// When the library also has a plain copy of the paper (made before 1.4.5), an import fills that one
/// in as before: nothing new is made, so nothing is skipped.
#[test]
fn a_plain_copy_already_there_is_filled_in_as_before() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let plain = mac.add_paper(manuscript(), None, None, None).unwrap();
    mac.add_protected_paper(manuscript(), None, None, None, true, true).unwrap();
    let r = mac.import_entries(vec![import::ImportEntry { meta: PaperMeta { journal: "Cell Reports".into(), ..manuscript() }, ..Default::default() }]).unwrap();
    assert_eq!((r.added, r.merged, r.kept_protected), (0, 1, 0));
    assert_eq!(r.paper_ids, vec![plain.id]);
}
