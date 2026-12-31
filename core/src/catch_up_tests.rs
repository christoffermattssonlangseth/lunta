//! `Store::catch_up` gives exactly what a full replay gives: random libraries (seeded, so every
//! run is the same), changed step by step by this device and by others (ops older than ones
//! already applied, the same millisecond, deletes, Recently Deleted, folders deleted and made
//! again, citation key claims, damaged and half-written records, new, shorter and replaced
//! logs), the state brought up to date after each step compared with a fresh replay.

use super::*;
use crate::speed_tests::{annotation, Rng};
use crate::store::{Op, OpKind, State, Store};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

/// The state as text, the same for equal states (every map in it is ordered).
fn canon(st: &State) -> String {
    let mut s = st.clone();
    s.generation = 0;
    format!("{s:?}")
}

const PAPERS: usize = 24;

fn pid(r: &mut Rng) -> String {
    format!("p{:02}", r.below(PAPERS))
}

fn small_meta(r: &mut Rng) -> PaperMeta {
    let surnames = ["Kukanja", "Langseth", "Garcia"];
    PaperMeta {
        title: format!("Paper {}", r.below(1000)),
        authors: if r.chance(10) { vec![] } else { (0..1 + r.below(2)).map(|_| format!("A. {}", surnames[r.below(3)])).collect() },
        date: if r.chance(10) { String::new() } else { format!("{}", 2020 + r.below(3)) },
        doi: format!("10.1/{}", r.below(50)),
        ..Default::default()
    }
}

/// What the generator remembers to make ops that interact: when papers were moved to Recently
/// Deleted (for `DeletePaper` from that time).
#[derive(Default)]
struct Memory {
    trashed: Vec<(String, i64)>,
}

fn random_kind(r: &mut Rng, m: &Memory) -> OpKind {
    let paper = pid(r);
    let coll = format!("c{}", r.below(5));
    let ann = format!("a{}", r.below(30));
    match r.below(100) {
        0..=9 => OpKind::AddPaper { paper, meta: small_meta(r) },
        10..=11 => OpKind::AddProtectedPaper { paper, meta: small_meta(r), keep_from_ai: r.chance(70), no_lookups: r.chance(50) },
        12..=16 => OpKind::SetMeta { paper, meta: small_meta(r) },
        17 => OpKind::DeletePaper { paper, trashed_at: None },
        18..=20 => match m.trashed.get(r.below(m.trashed.len().max(1))) {
            Some((p, at)) if r.chance(80) => OpKind::DeletePaper { paper: p.clone(), trashed_at: Some(*at) },
            _ => OpKind::DeletePaper { paper, trashed_at: Some(r.below(1000) as i64) },
        },
        21..=25 => OpKind::SetRead { paper, read: r.chance(50) },
        26..=27 => OpKind::SetStarred { paper, starred: r.chance(50) },
        28 => OpKind::SetMustRead { paper, must_read: r.chance(50) },
        29..=32 => OpKind::SetCiteKey { paper, key: ["K0", "k0", "K1", "Kukanja2020", "kukanja2021a", ""][r.below(6)].into() },
        33..=36 => OpKind::Tag { paper, tag: format!("t{}", r.below(4)), present: r.chance(70) },
        37..=38 => OpKind::CollectionUpsert { id: coll, name: format!("F{}", r.below(9)), parent: None },
        39 => OpKind::CollectionDelete { id: coll },
        40 => OpKind::CollectionBib { collection: coll, bib: if r.chance(30) { String::new() } else { format!("@misc{{x{},}}", r.below(9)) } },
        41..=45 => OpKind::Member { collection: coll, paper, present: r.chance(75) },
        46..=55 => {
            let at = r.below(1000) as i64;
            let mut a = annotation(r, &paper, ann, at);
            a.quote = format!("q{}", r.below(99));
            a.prefix.clear();
            a.suffix.clear();
            OpKind::AnnotationUpsert { annotation: a }
        }
        56..=58 => OpKind::AnnotationDelete { paper, id: ann },
        59 => OpKind::SetUpdates { paper, updates: crate::checks::PaperUpdates { declined_doi: if r.chance(30) { String::new() } else { "10.2/x".into() }, ..Default::default() } },
        60 => OpKind::SetBibFields { paper, fields: if r.chance(30) { vec![] } else { vec![("note".into(), format!("n{}", r.below(5)))] } },
        61 => OpKind::SetBibtexOptions { max_authors: r.below(20) as u32, shown_authors: r.below(10) as u32 },
        62 => OpKind::SetAdding { paper, adding: r.chance(50).then(|| PendingAdd { input: "10.1/x".into(), ..Default::default() }) },
        63 => OpKind::SetReadingViewRemake { paper, request: format!("r{}", r.below(3)), reason: r.chance(60).then(String::new) },
        64..=69 => {
            let trashed = r.chance(60);
            OpKind::SetTrashed { paper, trashed }
        }
        70..=71 => OpKind::SetReview {
            paper,
            annotation: ann,
            state: crate::review::ReviewState { kept: r.below(3) as u32, due: r.below(3) as i64, done: r.chance(20), reviewed: 1 },
        },
        72..=73 => {
            let to = pid(r);
            OpKind::LinkUpsert {
                link: crate::links::FindingLink {
                    id: format!("l{}", r.below(6)),
                    from_paper: paper,
                    from_highlight: ann,
                    to_paper: to,
                    to_highlight: format!("a{}", r.below(30)),
                    relation: crate::links::LinkRelation::Agrees,
                    note: String::new(),
                    created: 1,
                    modified: 1,
                },
            }
        }
        74 => OpKind::LinkDelete { id: format!("l{}", r.below(6)) },
        75 => OpKind::AgentUndone { changes: vec!["x@1.0".into()] },
        76 => OpKind::SetSoftware { paper, entries: if r.chance(30) { vec![] } else { vec![crate::software::SoftwareVersion { name: "Scanpy".into(), ..Default::default() }] } },
        77 => OpKind::SetContribution { paper, text: if r.chance(30) { " ".into() } else { "I wrote it".into() } },
        78 => OpKind::PdfMarksImported { paper, marks: vec![crate::pdfmarks::ImportedMark { key: format!("m{}", r.below(4)), annotation: ann, author: "X".into() }] },
        79..=81 => OpKind::SetKeepFromAi { paper, keep: r.chance(50) },
        82 => OpKind::SetUpdateChecks { automatic: r.chance(50) },
        83 => OpKind::AnnotationsMerged { paper, copies: vec![] },
        84..=85 => OpKind::SetAdded { paper, added: r.below(10_000) as i64 },
        86 => OpKind::PdfAttached { paper, name: "x.pdf".into(), size: 1, fingerprint: "f".into(), replaced: None },
        _ => OpKind::AddPaper { paper, meta: small_meta(r) },
    }
}

fn log_path(root: &Path, device: &str) -> PathBuf {
    root.join("ops").join(format!("{device}.jsonl"))
}

fn append_bytes(root: &Path, device: &str, bytes: &[u8]) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(log_path(root, device)).unwrap();
    f.write_all(bytes).unwrap();
}

/// Another device writes ops into its log: at about now, some older than what this device
/// wrote last, some in the same millisecond; now and then as an agent.
fn other_writes(root: &Path, r: &mut Rng, m: &mut Memory, device: &str, n: usize, partial: &mut BTreeMap<String, Vec<u8>>) {
    let mut out = Vec::new();
    // first the rest of a record left half-written
    if let Some(rest) = partial.remove(device) {
        out.extend_from_slice(&rest);
    }
    let base = now_ms() - r.below(4000) as i64 + 500;
    for k in 0..n {
        let at = if r.chance(15) { base } else { base + k as i64 * r.below(3) as i64 };
        let dev = if r.chance(10) { "agent-claude".to_string() } else { device.to_string() };
        let kind = random_kind(r, m);
        if let OpKind::SetTrashed { paper, trashed: true } = &kind {
            m.trashed.push((paper.clone(), at));
        }
        out.extend_from_slice(serde_json::to_string(&Op { at, device: dev, kind }).unwrap().as_bytes());
        out.push(b'\n');
    }
    append_bytes(root, device, &out);
}

/// Fresh replay of the library and the store's state compared, with what both found damaged.
fn check_same(root: &Path, hide: bool, store: &Store, st: &State, what: &str) {
    let mut fresh = Store::open(root, "verify").unwrap();
    fresh.hide_from_ai = hide;
    let want = fresh.replay().unwrap();
    let (a, b) = (canon(st), canon(&want));
    if a != b {
        let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        let from = at.saturating_sub(300);
        panic!("{what}: the state brought up to date differs from a full replay\n  caught up: …{}…\n  replayed:  …{}…", &a[from..(at + 300).min(a.len())], &b[from..(at + 300).min(b.len())]);
    }
    assert_eq!(store.problems, fresh.problems, "{what}: damaged records");
    assert_eq!(store.protection_damage, fresh.protection_damage, "{what}: damaged protection records");
    assert_eq!(store.protection_unreadable, fresh.protection_unreadable, "{what}: unreadable protection");
}

/// One random library and `steps` changes to it, checked after each; returns (steps brought
/// up to date without a full replay, full replays), and counts why it replayed in `why`.
fn round(seed: u64, steps: usize, hide: bool, why: &mut BTreeMap<&'static str, u64>) -> (u64, u64) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    let mut r = Rng::new(seed);
    let mut m = Memory::default();
    let mut partial: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut store = Store::open(&root, "mac").unwrap();
    store.hide_from_ai = hide;
    // a library to start from, in every device's log
    for d in ["mac", "phone", "ipad"] {
        let n = 5 + r.below(30);
        other_writes(&root, &mut r, &mut m, d, n, &mut partial);
    }
    let mut st = store.replay().unwrap();
    check_same(&root, hide, &store, &st, &format!("seed {seed}, start"));
    let mut incremental = 0;
    for step in 0..steps {
        let others = ["phone", "ipad", "watch"];
        let what;
        match r.below(100) {
            0..=34 => {
                what = "local change";
                for _ in 0..1 + r.below(3) {
                    let kind = random_kind(&mut r, &m);
                    let trashed = matches!(&kind, OpKind::SetTrashed { trashed: true, .. });
                    let op = store.append(kind).unwrap();
                    if trashed {
                        m.trashed.push((op.kind.paper_ids()[0].to_string(), op.at));
                    }
                }
            }
            35..=69 => {
                what = "another device's ops";
                let d = others[r.below(2)];
                let n = 1 + r.below(6);
                other_writes(&root, &mut r, &mut m, d, n, &mut partial);
            }
            70..=73 => {
                what = "a record half-written";
                let d = others[r.below(2)];
                if !partial.contains_key(d) {
                    let line = serde_json::to_string(&Op { at: now_ms(), device: d.into(), kind: random_kind(&mut r, &m) }).unwrap() + "\n";
                    let cut = 1 + r.below(line.len() - 1);
                    append_bytes(&root, d, &line.as_bytes()[..cut]);
                    partial.insert(d.to_string(), line.as_bytes()[cut..].to_vec());
                }
            }
            74..=77 => {
                what = "a damaged record";
                let d = others[r.below(2)];
                let line = match r.below(4) {
                    0 => "{\"at\":12,\"device\":\"phone\",\"op\":\"set_re".to_string(),
                    1 => format!("{{\"at\":{},\"device\":\"phone\",\"op\":\"set_read\",\"paper\":\"../x\",\"read\":true}}", now_ms()),
                    2 => format!("{{\"at\":{},\"device\":\"phone\",\"op\":\"set_something_new\",\"paper\":\"p01\"}}", now_ms()),
                    _ => format!("{{\"at\":{},\"device\":\"phone\",\"op\":\"set_keep_from_ai\",\"paper\":\"p0{}\",\"ke", now_ms(), r.below(9)),
                };
                let mut bytes = partial.remove(d).unwrap_or_default();
                bytes.extend_from_slice(line.as_bytes());
                bytes.push(b'\n');
                append_bytes(&root, d, &bytes);
            }
            78..=80 => {
                what = "a new device's log";
                if !log_path(&root, "watch").exists() || r.chance(50) {
                    let n = 1 + r.below(5);
                    other_writes(&root, &mut r, &mut m, "watch", n, &mut partial);
                }
            }
            81..=82 => {
                what = "a log shorter than before";
                let d = others[r.below(2)];
                let p = log_path(&root, d);
                if let Ok(text) = std::fs::read(&p) {
                    let ends: Vec<usize> = text.iter().enumerate().filter(|(_, &b)| b == b'\n').map(|(i, _)| i + 1).collect();
                    if !ends.is_empty() {
                        std::fs::write(&p, &text[..ends[r.below(ends.len())]]).unwrap();
                        partial.remove(d);
                    }
                }
            }
            83..=84 => {
                what = "a log replaced by another";
                let d = others[r.below(2)];
                let p = log_path(&root, d);
                if let Ok(text) = std::fs::read(&p) {
                    let mut new = serde_json::to_string(&Op { at: 5, device: d.into(), kind: random_kind(&mut r, &m) }).unwrap().into_bytes();
                    new.push(b'\n');
                    new.extend_from_slice(&text);
                    std::fs::write(&p, &new).unwrap();
                }
            }
            85..=87 => {
                what = "a log touched";
                let p = log_path(&root, others[r.below(2)]);
                if let Ok(f) = std::fs::OpenOptions::new().append(true).open(&p) {
                    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(1 + r.below(100) as u64)).unwrap();
                }
            }
            88..=91 => {
                what = "this device and another at once";
                let op = store.append(random_kind(&mut r, &m)).unwrap();
                let _ = op;
                let n = 1 + r.below(3);
                let d = others[r.below(2)];
                other_writes(&root, &mut r, &mut m, d, n, &mut partial);
            }
            _ => what = "nothing new",
        }
        let before = store.replays;
        store.catch_up(&mut st).unwrap();
        if store.replays == before {
            incremental += 1;
        } else {
            *why.entry(store.replayed_because).or_default() += 1;
        }
        check_same(&root, hide, &store, &st, &format!("seed {seed}, step {step} ({what})"));
    }
    (incremental, store.replays)
}

#[test]
fn catch_up_gives_what_a_full_replay_gives() {
    let (mut incremental, mut replays) = (0, 0);
    let mut why = BTreeMap::new();
    for seed in 0..120 {
        let (i, n) = round(seed, 60, false, &mut why);
        incremental += i;
        replays += n;
    }
    println!("catch_up: {incremental} steps without a replay, {replays} replays: {why:?}");
    // the library is small and devices change the same papers at once, so many steps must
    // replay; but many must not, or this tests little
    assert!(incremental * 3 > 120 * 60, "{incremental} steps without a replay, {replays} replays");
    for reason in ["an older op touching what newer ones touched", "a log is shorter", "a log was replaced", "a log's last line is unfinished", "a log's last line was unfinished"] {
        assert!(why.contains_key(reason), "never replayed because {reason}");
    }
}

#[test]
fn catch_up_gives_what_a_full_replay_gives_in_the_agents_view() {
    let (mut incremental, mut replays) = (0, 0);
    let mut why = BTreeMap::new();
    for seed in 1000..1040 {
        let (i, n) = round(seed, 60, true, &mut why);
        incremental += i;
        replays += n;
    }
    println!("catch_up (agent's view): {incremental} steps without a replay, {replays} replays: {why:?}");
    assert!(incremental * 3 > 40 * 60, "{incremental} steps without a replay, {replays} replays");
}

/// A state not made by this store's last reading (another replay since, or a default one) is
/// replaced by a full replay, never brought up to date from the wrong start.
#[test]
fn catch_up_replays_a_state_it_did_not_make_last() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    let mut store = Store::open(&root, "mac").unwrap();
    store.append(OpKind::AddPaper { paper: "p1".into(), meta: PaperMeta { title: "One".into(), ..Default::default() } }).unwrap();
    let mut old = store.replay().unwrap();
    store.append(OpKind::SetRead { paper: "p1".into(), read: true }).unwrap();
    let newer = store.replay().unwrap();
    assert!(newer.papers["p1"].read);
    let before = store.replays;
    assert!(store.catch_up(&mut old).unwrap());
    assert_eq!(store.replays, before + 1);
    assert_eq!(canon(&old), canon(&newer));
    let mut blank = State::default();
    store.catch_up(&mut blank).unwrap();
    assert_eq!(canon(&blank), canon(&newer));
}

/// Through the library: this device's changes (with the citation keys they write) and other
/// devices' synced ops, the library's state after each the same as a full replay's.
#[test]
fn library_changes_and_refreshes_match_a_full_replay() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    let cache = dir.path().join("cache");
    let lib = Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), "mac".into()).unwrap();
    let mut r = Rng::new(99);
    let mut m = Memory::default();
    let mut partial = BTreeMap::new();
    let mut ids: Vec<String> = Vec::new();
    for _ in 0..12 {
        ids.push(lib.add_paper(small_meta(&mut r), None, None, None).unwrap().id);
    }
    let coll = lib.create_collection("Folder".into(), None).unwrap().id;
    for step in 0..300 {
        let id = ids[r.below(ids.len())].clone();
        let _ = match r.below(14) {
            0 => lib.set_read(id, r.chance(50)),
            1 => lib.set_tag(id, format!("t{}", r.below(3)), r.chance(70)),
            2 => lib.set_starred(id, r.chance(50)),
            3 => lib.update_meta(id, small_meta(&mut r)),
            4 => lib.delete_paper(id),
            5 => lib.restore_paper(id).map(|_| ()),
            6 => lib.set_cite_key(id, format!("Key{}", r.below(4))).map(|_| ()),
            7 => lib.set_membership(coll.clone(), id, r.chance(70)),
            8 => {
                let mut a = annotation(&mut r, &id, String::new(), 0);
                a.id.clear();
                lib.save_annotation(a).map(|_| ())
            }
            9 => {
                let _ = lib.cite_keys(vec![id]);
                Ok(())
            }
            10 => lib.add_paper(small_meta(&mut r), None, None, None).map(|p| ids.push(p.id)),
            _ => {
                let n = 1 + r.below(4);
                let d = ["phone", "ipad"][r.below(2)];
                other_writes(&root, &mut r, &mut m, d, n, &mut partial);
                lib.refresh().map(|_| ())
            }
        };
        let g = lib.inner.lock().unwrap();
        check_same(&root, false, &g.store, &g.state, &format!("library step {step}"));
        check_indexed(&g, &ids, &format!("library step {step}"));
    }
}

/// The search index and file flags are what indexing every paper gives (`reindex_quick` after a
/// sync indexes only the papers the synced ops touched): a row for each paper, current for its
/// details and notes, and none for papers that are gone.
fn check_indexed(g: &Inner, ids: &[String], what: &str) {
    // this device's papers, and every paper id other devices' ops can name (`pid`)
    let mut all: BTreeSet<String> = ids.iter().cloned().collect();
    all.extend(g.state.papers.keys().cloned());
    all.extend((0..PAPERS).map(|i| format!("p{i:02}")));
    for id in &all {
        let have = g.index.signature_of(id).unwrap();
        match g.state.papers.get(id) {
            Some(p) => {
                let base = crate::index::signature(&p.meta, &notes_text(&g.state, id), 0);
                let prefix = base.split('-').next().unwrap();
                let ok = have.as_deref().is_some_and(|h| h == format!("quick-{base}") || h.starts_with(prefix));
                assert!(ok, "{what}: index row of {id} out of date ({have:?}, want {base})");
                assert!(g.files.contains_key(id), "{what}: no file flags for {id}");
            }
            None => {
                assert!(have.is_none(), "{what}: index still has {id}, which is gone");
                assert!(!g.files.contains_key(id), "{what}: file flags kept for {id}, which is gone");
            }
        }
    }
}

/// A folder deleted on another device before a paper was put in it here, synced after: the
/// paper was put in a folder that was gone, so when a folder with that id is made again it
/// must be in it, as a full replay has it (deleting a folder takes its members whole).
#[test]
fn an_older_folder_delete_synced_after_a_newer_member() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    let mut store = Store::open(&root, "mac").unwrap();
    let line = |at: i64, kind: OpKind| serde_json::to_string(&Op { at, device: "phone".into(), kind }).unwrap() + "\n";
    let t = now_ms();
    append_bytes(&root, "phone", line(t - 60_000, OpKind::CollectionUpsert { id: "c1".into(), name: "F".into(), parent: None }).as_bytes());
    append_bytes(&root, "phone", line(t - 60_000, OpKind::AddPaper { paper: "p1".into(), meta: PaperMeta { title: "One".into(), ..Default::default() } }).as_bytes());
    let mut st = store.replay().unwrap();
    store.append(OpKind::Member { collection: "c1".into(), paper: "p1".into(), present: true }).unwrap();
    store.catch_up(&mut st).unwrap();
    check_same(&root, false, &store, &st, "member");
    append_bytes(&root, "phone", line(t - 30_000, OpKind::CollectionDelete { id: "c1".into() }).as_bytes());
    store.catch_up(&mut st).unwrap();
    check_same(&root, false, &store, &st, "older delete");
    append_bytes(&root, "phone", line(t + 60_000, OpKind::CollectionUpsert { id: "c1".into(), name: "F again".into(), parent: None }).as_bytes());
    store.catch_up(&mut st).unwrap();
    check_same(&root, false, &store, &st, "made again");
    assert_eq!(st.papers["p1"].collections.iter().collect::<Vec<_>>(), vec!["c1"]);
}
