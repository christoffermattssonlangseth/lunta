//! Times adding papers (network) on a scratch library in the temporary folder: how long until the
//! paper is in the library and can be opened, before (the details looked up first: `resolve`,
//! and on Android and Windows/Linux the reading view made after them) and now (`start_add`), and
//! when its details, PDF and reading view come in the background (`finish_add`'s stages).
//!
//!   cargo run --release --example add_timing -- [DOI | arXiv id | PMCID …]

use lunta_core::{metadata, Library, ProgressListener};
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct Stages(Instant, Mutex<Vec<(u128, String)>>);

impl ProgressListener for Stages {
    fn on_progress(&self, message: String) {
        self.1.lock().unwrap().push((self.0.elapsed().as_millis(), message));
    }
}

fn main() {
    let mut ids: Vec<String> = std::env::args().skip(1).collect();
    if ids.is_empty() {
        ids = ["10.1038/s41592-019-0686-2", "10.1101/2020.03.22.002386", "10.1016/j.cell.2020.02.052", "arXiv:1706.03762", "PMC4718556"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    }
    let root = std::env::temp_dir().join(format!("lunta-add-timing-{}", std::process::id()));
    let lib = Library::open(root.join("lib").to_string_lossy().into(), root.join("cache").to_string_lossy().into(), "mac-timing".into()).unwrap();
    let old = Library::open(root.join("old").to_string_lossy().into(), root.join("old-cache").to_string_lossy().into(), "mac-timing".into()).unwrap();
    for id in ids {
        println!("== {id}");
        let t = Instant::now();
        let m = metadata::resolve(&id);
        println!("  before: iPhone, iPad, Mac         {:>6} ms  (details looked up first)  {}", t.elapsed().as_millis(), m.map(|m| m.title.chars().take(50).collect::<String>()).unwrap_or_else(|e| e.to_string()));
        let t = Instant::now();
        let o = old.add_from_input(id.clone(), None);
        println!("  before: Android, Windows, Linux   {:>6} ms  (add_from_input: details, then reading view){}", t.elapsed().as_millis(), o.err().map(|e| format!(" failed: {e}")).unwrap_or_default());
        let t = Instant::now();
        let s = lib.start_add(id.clone(), None).unwrap().unwrap();
        println!("  now: in the library (start_add)   {:>6} ms", t.elapsed().as_micros() as f64 / 1000.0);
        let stages = Arc::new(Stages(Instant::now(), Mutex::new(vec![])));
        let r = lib.finish_add(s.paper.id.clone(), id.clone(), true, Some(stages.clone()));
        for (ms, m) in stages.1.lock().unwrap().iter() {
            println!("    {ms:>6} ms  {m}");
        }
        match r {
            Ok(o) => println!("    {:>6} ms  done: PDF {} reading view {}{}", stages.0.elapsed().as_millis(), o.paper.has_pdf, o.paper.has_epub, o.note.map(|n| format!(" ({})", n.lines().next().unwrap_or(""))).unwrap_or_default()),
            Err(e) => println!("    {:>6} ms  failed: {e}", stages.0.elapsed().as_millis()),
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}
