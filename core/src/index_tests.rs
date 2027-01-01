//! The search index keeps each paper's row ids and opens large libraries without waiting
//! (issue #7: a replaced library of thousands of papers sat on "Opening library…" for minutes).

use super::*;
use rusqlite::Connection;
use std::path::Path;
use std::time::{Duration, Instant};

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("lunta-index-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn meta(i: usize) -> PaperMeta {
    PaperMeta { title: format!("Paper {i} about zq{i} and myelin"), authors: vec![format!("Author{i} Smith")], date: "2024".into(), ..Default::default() }
}

fn count(db: &Path, sql: &str) -> i64 {
    Connection::open(db).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// An index made before version 2 (no row ids kept): two papers, a second row for one of
/// them, a row no paper claims, and figures. Opening it keeps the right rows and their ids.
#[test]
fn an_older_index_gets_its_row_ids_once() {
    let dir = tmp();
    let path = dir.join("index.sqlite");
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE VIRTUAL TABLE docs USING fts5(paper_id UNINDEXED, title, authors, abstract, journal, notes, fulltext, tokenize = 'unicode61 remove_diacritics 2');
             CREATE TABLE indexed(paper_id TEXT PRIMARY KEY, sig TEXT NOT NULL);
             CREATE VIRTUAL TABLE figures USING fts5(paper_id UNINDEXED, kind UNINDEXED, ord UNINDEXED, image UNINDEXED, label, caption, tokenize = 'unicode61 remove_diacritics 2');
             CREATE TABLE figures_indexed(paper_id TEXT PRIMARY KEY, sig TEXT NOT NULL);
             INSERT INTO docs(paper_id, title) VALUES ('a', 'old alpha'), ('b', 'beta'), ('a', 'new alpha'), ('gone', 'orphan');
             INSERT INTO indexed VALUES ('a', 'sa'), ('b', 'sb'), ('nodoc', 'sn');
             INSERT INTO figures(paper_id, kind, ord, image, label, caption) VALUES ('a', 'figure', 1, 'f1.png', 'Figure 1', 'cells'), ('a', 'figure', 2, 'f2.png', 'Figure 2', 'mice'), ('x', 'figure', 1, 'x.png', 'Figure 1', 'orphan');
             INSERT INTO figures_indexed VALUES ('a', 'fa');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let mut idx = index::Index::open(&path).unwrap();
    assert_eq!(count(&path, "PRAGMA user_version"), 2);
    // a's later row kept, the orphan and a's older row gone, a paper without a row forgotten
    assert_eq!(count(&path, "SELECT count(*) FROM docs"), 2);
    assert_eq!(count(&path, "SELECT count(*) FROM docs WHERE title = 'new alpha'"), 1);
    assert_eq!(count(&path, "SELECT count(*) FROM indexed WHERE docid IS NOT NULL"), 2);
    assert!(idx.signature_of("nodoc").unwrap().is_none());
    assert_eq!(count(&path, "SELECT count(*) FROM figures"), 2);
    assert_eq!(idx.figures_of("a").unwrap().len(), 2);

    // replacing and removing go by the kept ids
    idx.upsert("a", &meta(1), "", "", "s2").unwrap();
    assert_eq!(count(&path, "SELECT count(*) FROM docs WHERE paper_id = 'a'"), 1);
    idx.remove("b").unwrap();
    assert_eq!(count(&path, "SELECT count(*) FROM docs"), 1);
    idx.set_figures("a", &[], "").unwrap();
    assert_eq!(count(&path, "SELECT count(*) FROM figures"), 0);
    // and it opens again as it is
    drop(idx);
    let idx = index::Index::open(&path).unwrap();
    assert_eq!(idx.search("zq1", 5).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// A library with more papers to index than `OPEN_INDEX_NOW` opens without indexing them
/// first; the rest are indexed in the background, and then every paper is found, a change
/// made meanwhile included, and the rows of papers that are gone are removed.
#[test]
fn a_large_library_opens_before_its_search_is_ready() {
    let dir = tmp();
    let root = dir.join("lib");
    let cache = dir.join("cache");
    let n = OPEN_INDEX_NOW + 150;
    let mut ids = vec![];
    {
        let lib = Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), "mac".into()).unwrap();
        for i in 0..n {
            ids.push(lib.add_paper(meta(i), None, None, None).unwrap().id);
        }
    }
    // an index of another library: the rows of papers that aren't in this one
    {
        let mut other = index::Index::open(&cache.join("index.sqlite")).unwrap();
        other.remove_missing(&BTreeSet::new()).unwrap();
        other.upsert("11111111-1111-4111-8111-111111111111", &meta(99999), "", "", "x").unwrap();
    }
    let lib = Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), "mac".into()).unwrap();
    assert_eq!(lib.papers(PaperFilter::default(), SortKey::Added).len(), n, "the list is there at once");
    lib.update_meta(ids[7].clone(), PaperMeta { title: "Renamed while indexing zqrenamed".into(), ..meta(7) }).unwrap();
    let t = Instant::now();
    let mut seen_progress = false;
    while lib.search_catching_up() {
        assert!(t.elapsed() < Duration::from_secs(60), "the search index never caught up");
        if let Some(p) = lib.search_progress() {
            assert!(p.total > 0 && p.done <= p.total, "progress {p:?}");
            seen_progress = true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for i in [0, OPEN_INDEX_NOW, n - 1] {
        assert_eq!(lib.search(format!("zq{i}"), 5).unwrap().len(), 1, "paper {i} is found");
    }
    assert_eq!(lib.search("zqrenamed".into(), 5).unwrap().len(), 1);
    assert!(lib.search_progress().is_none(), "no progress once search has every paper");
    let _ = seen_progress; // the background may finish before the first look
    assert_eq!(lib.search("zq99999".into(), 5).unwrap().len(), 0, "another library's paper is gone");
    let path = cache.join("index.sqlite");
    drop(lib);
    assert_eq!(count(&path, "SELECT count(*) FROM docs"), n as i64);
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #7's case, timed: an index of 3,132 papers with full texts, replaced by 4,641 new
/// ones (`cargo test --release --lib replacing_a_library_in_the_index -- --ignored --nocapture`).
#[test]
#[ignore]
fn replacing_a_library_in_the_index() {
    let dir = tmp();
    let mut idx = index::Index::open(&dir.join("index.sqlite")).unwrap();
    let words: String = (0..6000).map(|i| format!("w{} ", i % 997)).collect();
    idx.begin_batch().unwrap();
    for i in 0..3132 {
        idx.upsert(&format!("old-{i}"), &meta(i), "", &words, "s").unwrap();
    }
    idx.end_batch(true).unwrap();
    let t = Instant::now();
    idx.begin_batch().unwrap();
    for i in 0..4641 {
        idx.upsert(&format!("new-{i}"), &meta(i), "", "", "s").unwrap();
    }
    idx.end_batch(true).unwrap();
    let added = t.elapsed();
    let keep: BTreeSet<String> = (0..4641).map(|i| format!("new-{i}")).collect();
    let t = Instant::now();
    idx.remove_missing(&keep).unwrap();
    println!("add 4,641 papers: {:.1} s; remove 3,132 with full texts: {:.1} s", added.as_secs_f64(), t.elapsed().as_secs_f64());
    let _ = std::fs::remove_dir_all(dir);
}

/// `Store::files_of` (one listing of the paper's folder) says what `has_file` says for each of
/// the PDF, the reading view and the narration: files, iCloud placeholders, files only in the
/// cloud folder, none, and other files beside them.
#[test]
fn files_of_a_paper_from_one_listing_match_the_checks_one_by_one() {
    let dir = tmp();
    let root = dir.join("lib");
    let lib = Library::open(root.to_string_lossy().into(), dir.join("cache").to_string_lossy().into(), "mac".into()).unwrap();
    let names = [FileKind::Pdf.file_name(), FileKind::Epub.file_name(), FileKind::AudioIndex.file_name()];
    let mut ids = vec![];
    for case in 0..27u32 {
        let id = lib.add_paper(meta(case as usize), None, None, None).unwrap().id;
        let folder = root.join("papers").join(&id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "other").unwrap();
        for (i, name) in names.iter().enumerate() {
            match (case / 3u32.pow(i as u32)) % 3 {
                1 => std::fs::write(folder.join(name), "x").unwrap(),
                2 => std::fs::write(folder.join(format!(".{name}.icloud")), "x").unwrap(),
                _ => {}
            }
        }
        ids.push(id);
    }
    let mut g = lib.inner.lock().unwrap();
    // a Google Drive library's files that aren't on this device yet
    g.store.remote.insert(format!("papers/{}/{}", ids[0], names[1]));
    for id in &ids {
        let one_by_one = (g.store.has_file(id, FileKind::Pdf), g.store.has_file(id, FileKind::Epub), g.store.has_file(id, FileKind::AudioIndex));
        assert_eq!(g.store.files_of(id), one_by_one, "paper {id}");
    }
    assert_eq!(g.store.files_of(&ids[0]), (false, true, false));
    assert_eq!(g.store.files_of("not-a-paper-id"), (false, false, false));
    drop(g);
    let _ = std::fs::remove_dir_all(dir);
}
