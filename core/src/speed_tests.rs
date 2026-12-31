//! Library speed at 10,000 papers: a synthetic library (10k papers, ~300k ops in three devices'
//! logs) and the time of what the apps do most. Ignored by default; run it with
//! `cargo test --release --lib speed_tests -- --ignored --nocapture`.

use super::*;
use crate::store::{Op, OpKind};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

/// A small deterministic random number generator (xorshift64*), so every run builds the same library.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1)
    }
    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub(crate) fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

const WORDS: [&str; 24] = [
    "oligodendrocyte", "lesion", "spatial", "transcriptomics", "myelin", "microglia", "inflammation", "single-cell",
    "sequencing", "atlas", "progenitor", "white", "matter", "mouse", "human", "cortex", "astrocyte", "signalling",
    "pathology", "multiple", "sclerosis", "remyelination", "neuron", "development",
];

pub(crate) fn words(r: &mut Rng, n: usize) -> String {
    (0..n).map(|_| WORDS[r.below(WORDS.len())]).collect::<Vec<_>>().join(" ")
}

pub(crate) fn paper_id(i: usize) -> String {
    format!("p{i:06}")
}

pub(crate) fn meta(r: &mut Rng, i: usize, abstract_words: usize) -> PaperMeta {
    let surnames = ["Kukanja", "Langseth", "Castelo-Branco", "Garcia", "Smith", "Chen", "Müller", "Andersson"];
    PaperMeta {
        title: format!("{} {i}", words(r, 8)),
        authors: (0..1 + r.below(6)).map(|k| format!("A{k}. {}", surnames[r.below(surnames.len())])).collect(),
        date: format!("{}-{:02}-{:02}", 1995 + r.below(31), 1 + r.below(12), 1 + r.below(28)),
        journal: ["Cell", "Nature", "Science", "eLife", "Neuron"][r.below(5)].into(),
        volume: format!("{}", r.below(300)),
        pages: format!("{}-{}", r.below(900), 900 + r.below(100)),
        doi: format!("10.1000/synthetic.{i}"),
        abstract_text: words(r, abstract_words),
        ..Default::default()
    }
}

pub(crate) fn annotation(r: &mut Rng, paper: &str, id: String, at: i64) -> Annotation {
    Annotation {
        id,
        paper_id: paper.into(),
        kind: if r.chance(20) { AnnotationKind::Note } else { AnnotationKind::Highlight },
        color: ["yellow", "green", "blue", "pink"][r.below(4)].into(),
        location: format!("epub:ch{:02}.xhtml", r.below(12)),
        position: format!("{{\"start\":{},\"end\":{}}}", r.below(50_000), r.below(50_000)),
        quote: words(r, 20),
        prefix: words(r, 4),
        suffix: words(r, 4),
        note: if r.chance(20) { words(r, 15) } else { String::new() },
        created: at,
        modified: at,
        spans: String::new(),
    }
}

/// Writes a synthetic library's logs into `root/ops` (one per device, each in time order, as a
/// device writes them): `papers` papers added and then about `ops` changes in all (highlights,
/// notes, tags, folders, read/starred/Must Read, edits, citation keys, Recently Deleted, deletes).
/// Times are in the year before now, so changes made after it come later.
pub(crate) fn write_library(root: &Path, devices: &[&str], papers: usize, ops: usize, seed: u64) {
    let mut r = Rng::new(seed);
    std::fs::create_dir_all(root.join("ops")).unwrap();
    std::fs::create_dir_all(root.join("papers")).unwrap();
    let start = now_ms() - 365 * 24 * 3600 * 1000;
    let step = (365 * 24 * 3600 * 1000 - 3600 * 1000) / (papers + ops) as i64;
    let mut logs: Vec<std::io::BufWriter<std::fs::File>> =
        devices.iter().map(|d| std::io::BufWriter::new(std::fs::File::create(root.join("ops").join(format!("{d}.jsonl"))).unwrap())).collect();
    let mut at = start;
    let mut annotations: Vec<(usize, String)> = Vec::new();
    let collections: Vec<String> = (0..60).map(|i| format!("c{i:03}")).collect();
    let tags: Vec<String> = (0..200).map(|i| format!("tag{i}")).collect();
    let write = |logs: &mut Vec<std::io::BufWriter<std::fs::File>>, r: &mut Rng, at: i64, kind: OpKind| {
        let d = r.below(devices.len());
        let op = Op { at, device: devices[d].to_string(), kind };
        let line = serde_json::to_string(&op).unwrap();
        logs[d].write_all(line.as_bytes()).unwrap();
        logs[d].write_all(b"\n").unwrap();
    };
    for c in &collections {
        at += 1;
        write(&mut logs, &mut r, at, OpKind::CollectionUpsert { id: c.clone(), name: format!("Folder {c}"), parent: None });
    }
    for i in 0..papers {
        at += step;
        let m = meta(&mut r, i, 180);
        write(&mut logs, &mut r, at, OpKind::AddPaper { paper: paper_id(i), meta: m });
    }
    let mut n_ann = 0usize;
    for _ in 0..ops {
        at += step;
        let i = r.below(papers);
        let paper = paper_id(i);
        let roll = r.below(1000);
        let kind = match roll {
            0..=449 => {
                n_ann += 1;
                let id = format!("a{n_ann:07}");
                annotations.push((i, id.clone()));
                OpKind::AnnotationUpsert { annotation: annotation(&mut r, &paper, id, at) }
            }
            450..=519 if !annotations.is_empty() => {
                let (i, id) = annotations[r.below(annotations.len())].clone();
                OpKind::AnnotationUpsert { annotation: annotation(&mut r, &paper_id(i), id, at) }
            }
            520..=559 if !annotations.is_empty() => {
                let (i, id) = annotations.swap_remove(r.below(annotations.len()));
                OpKind::AnnotationDelete { paper: paper_id(i), id }
            }
            560..=719 => OpKind::Tag { paper, tag: tags[r.below(tags.len())].clone(), present: r.chance(80) },
            720..=789 => OpKind::Member { collection: collections[r.below(collections.len())].clone(), paper, present: r.chance(85) },
            790..=869 => OpKind::SetRead { paper, read: r.chance(70) },
            870..=909 => OpKind::SetStarred { paper, starred: r.chance(60) },
            910..=939 => OpKind::SetMustRead { paper, must_read: r.chance(50) },
            940..=974 => OpKind::SetMeta { paper, meta: meta(&mut r, i, 180) },
            975..=989 => OpKind::SetCiteKey { paper, key: format!("Key{i}x{}", r.below(3)) },
            990..=996 => OpKind::SetTrashed { paper, trashed: r.chance(50) },
            _ => OpKind::DeletePaper { paper, trashed_at: None },
        };
        write(&mut logs, &mut r, at, kind);
    }
    for mut l in logs {
        l.flush().unwrap();
    }
}

/// The median of `n` runs of `f`, in milliseconds.
fn time_ms(n: usize, mut f: impl FnMut()) -> f64 {
    let mut v: Vec<f64> = (0..n)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// Appends ops to a device's log as that device would (after everything there), now.
fn append_other(root: &Path, device: &str, ops: Vec<OpKind>) {
    let mut f = std::fs::OpenOptions::new().append(true).open(root.join("ops").join(format!("{device}.jsonl"))).unwrap();
    let at = now_ms();
    for (k, kind) in ops.into_iter().enumerate() {
        let line = serde_json::to_string(&Op { at: at + k as i64, device: device.into(), kind }).unwrap();
        writeln!(f, "{line}").unwrap();
    }
}

#[test]
#[ignore]
fn speed_10k() {
    let papers: usize = std::env::var("LUNTA_SPEED_PAPERS").ok().and_then(|s| s.parse().ok()).unwrap_or(10_000);
    let ops: usize = std::env::var("LUNTA_SPEED_OPS").ok().and_then(|s| s.parse().ok()).unwrap_or(300_000);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    let cache = dir.path().join("cache");
    let t = Instant::now();
    write_library(&root, &["mac", "phone", "ipad"], papers, ops, 42);
    let size: u64 = std::fs::read_dir(root.join("ops")).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum();
    println!("built {papers} papers, {ops} ops ({:.1} MB of logs) in {:.0} ms", size as f64 / 1e6, t.elapsed().as_secs_f64() * 1000.0);

    let open = || Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), "mac".into()).unwrap();
    let t = Instant::now();
    let lib = open();
    println!("open, first (builds the search index):  {:8.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    drop(lib);
    let mut lib = None;
    let open_ms = time_ms(3, || lib = Some(open()));
    let lib = lib.unwrap();
    println!("open, again:                            {open_ms:8.1} ms");
    let replay_ms = time_ms(3, || {
        let mut g = lib.inner.lock().unwrap();
        let st = g.store.replay().unwrap();
        g.state = st;
    });
    println!("  of which a full replay of the logs:   {replay_ms:8.1} ms");
    let n = lib.papers(PaperFilter::default(), SortKey::Added).len();
    println!("papers in the library: {n}");
    let ids: Vec<String> = lib.papers(PaperFilter::default(), SortKey::Added).into_iter().map(|p| p.id).take(50).collect();

    let mut k = 0usize;
    let read_ms = time_ms(9, || {
        k += 1;
        lib.set_read(ids[k % ids.len()].clone(), k % 2 == 0).unwrap();
    });
    println!("set read (one paper):                   {read_ms:8.1} ms");
    let tag_ms = time_ms(9, || {
        k += 1;
        lib.set_tag(ids[k % ids.len()].clone(), format!("speed{k}"), true).unwrap();
    });
    println!("add a tag:                              {tag_ms:8.1} ms");
    let mut r = Rng::new(7);
    let hl_ms = time_ms(9, || {
        k += 1;
        let mut a = annotation(&mut r, &ids[k % ids.len()], String::new(), 0);
        a.id = String::new();
        lib.save_annotation(a).unwrap();
    });
    println!("add a highlight:                        {hl_ms:8.1} ms");
    let edit_ms = time_ms(5, || {
        k += 1;
        let id = ids[k % ids.len()].clone();
        let mut m = lib.paper(id.clone()).unwrap().meta;
        m.title = format!("{} edited {k}", m.title);
        lib.update_meta(id, m).unwrap();
    });
    println!("edit a paper's details:                 {edit_ms:8.1} ms");

    let refresh_ms = time_ms(5, || {
        k += 1;
        let a = annotation(&mut r, &ids[k % ids.len()], format!("other{k}"), now_ms());
        append_other(
            &root,
            "phone",
            vec![
                OpKind::SetRead { paper: ids[(k + 1) % ids.len()].clone(), read: true },
                OpKind::Tag { paper: ids[(k + 2) % ids.len()].clone(), tag: "from-phone".into(), present: true },
                OpKind::AnnotationUpsert { annotation: a },
            ],
        );
        assert!(lib.refresh().unwrap());
    });
    println!("refresh after another device's 3 ops:  {refresh_ms:8.1} ms");
    let idle_ms = time_ms(9, || {
        assert!(!lib.refresh().unwrap());
    });
    println!("refresh with nothing new:               {idle_ms:8.1} ms");

    let list_ms = time_ms(9, || {
        let v = lib.papers(PaperFilter::default(), SortKey::Added);
        assert!(v.len() > 1000);
    });
    println!("list all papers (sorted by added):      {list_ms:8.1} ms");
    let list_title_ms = time_ms(9, || {
        let v = lib.papers(PaperFilter::default(), SortKey::Title);
        assert!(v.len() > 1000);
    });
    println!("list all papers (sorted by title):      {list_title_ms:8.1} ms");
    // what the apps get over the FFI per listing: before (abstracts in it, as `full_papers`
    // gives) and now (`papers` leaves them out)
    let size = |v: &[Paper]| -> (usize, usize) {
        let abstracts = v.iter().map(|p| p.meta.abstract_text.len()).sum();
        let all = v.iter().map(|p| serde_json::to_string(&p.meta).unwrap().len() + p.tags.iter().chain(&p.collections).map(|s| s.len()).sum::<usize>()).sum();
        (all, abstracts)
    };
    let (before, abstracts) = size(&lib.full_papers(PaperFilter::default(), SortKey::Added));
    let (after, left) = size(&lib.papers(PaperFilter::default(), SortKey::Added));
    println!("list records with abstracts:  ~{:.1} MB of text, {:.0}% of it abstracts", before as f64 / 1e6, 100.0 * abstracts as f64 / before as f64);
    println!("list records as sent now:     ~{:.1} MB of text ({:.0}% smaller)", after as f64 / 1e6, 100.0 * (1.0 - after as f64 / before as f64));
    assert_eq!(left, 0, "the list leaves abstracts out");
}
