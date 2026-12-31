//! **Export Library…**: the whole library as one folder the user picks, readable without Lunta
//! and complete enough to bring everything back:
//!
//! ```text
//! Lunta Library 2027-01-04/
//!   README.txt                what is where
//!   library.bib, library.ris  every paper (Recently Deleted left out), with their citation keys
//!   PDFs/<folder>/<sub>/<key>.pdf   the PDFs by folder (a paper in two folders is in both;
//!                                   "Not in a Folder" for the rest)
//!   Notes/<key>.md            each paper's details, summary, highlights and notes (the notes
//!                             folder's Markdown, `notesfolder::render_notes`)
//!   Library/                  the library itself: change logs, positions, settings and every
//!                             paper's files, as in the synced folder (lossless; Restore from a
//!                             Folder… merges it into a library, and it opens as one)
//! ```
//!
//! The PDFs under PDFs/ are hard links to those in Library/ where the disk allows it, so they take
//! no more room; otherwise copies. Files are copied one at a time (nothing large is held in
//! memory), with progress, and the export can be cancelled: it is written into a hidden folder
//! first and gets its name only when complete, so a cancelled or failed export leaves nothing
//! half-made behind. Files that are only in the cloud (a Google Drive library downloaded on
//! demand) can't be copied by the core: they are listed in the report, and the apps download them
//! first if the user wants them in.

use crate::model::*;
use crate::{librarycopy, notesfolder, Library};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Progress of a long export, and a way to stop it; implemented by the app.
#[uniffi::export(with_foreign)]
pub trait ExportListener: Send + Sync {
    /// `done` of `total` steps (files), and what is being done ("Copying PDFs…").
    fn on_progress(&self, done: u64, total: u64, step: String);
    /// Checked before every file: true stops the export (nothing is left behind).
    fn is_cancelled(&self) -> bool;
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Default)]
pub struct LibraryExportReport {
    /// The folder made ("" when cancelled).
    pub folder: String,
    pub papers: u32,
    /// PDFs under PDFs/ (a paper in two folders counts twice).
    pub pdfs: u32,
    pub notes: u32,
    /// Library-relative paths of files only in the cloud (not on this device), not exported.
    pub not_here: Vec<String>,
    /// Files that could not be written.
    pub failed: Vec<String>,
    pub cancelled: bool,
}

/// A name for a file or folder on every system: no separators or characters Windows refuses,
/// no leading dots, not too long.
fn clean_name(s: &str, fallback: &str) -> String {
    let c: String = s.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect();
    let c = c.trim().trim_matches('.').trim().to_string();
    let c: String = c.chars().take(100).collect();
    if c.is_empty() {
        fallback.to_string()
    } else {
        c
    }
}

/// Each folder's path from the top, as file-system names.
fn folder_paths(cols: &[PaperCollection]) -> BTreeMap<String, PathBuf> {
    let by_id: BTreeMap<&str, &PaperCollection> = cols.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut out = BTreeMap::new();
    for c in cols {
        let mut parts = vec![];
        let mut cur = Some(c);
        let mut seen = HashSet::new();
        while let Some(x) = cur {
            if !seen.insert(x.id.as_str()) {
                break; // a cycle synced from two devices: stop there
            }
            parts.push(clean_name(&x.name, "Folder"));
            cur = x.parent.as_deref().and_then(|p| by_id.get(p).copied());
        }
        parts.reverse();
        out.insert(c.id.clone(), parts.iter().collect());
    }
    out
}

/// `name` in `dir`, or with " 2", " 3"… before its extension if taken (`taken` holds lowercased
/// paths).
fn free_name(dir: &Path, name: &str, taken: &mut HashSet<String>) -> PathBuf {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut n = 1;
    loop {
        let candidate = if n == 1 { dir.join(name) } else { dir.join(format!("{stem} {n}{ext}")) };
        if taken.insert(candidate.to_string_lossy().to_lowercase()) {
            return candidate;
        }
        n += 1;
    }
}

const README: &str = "This is an export of a Lunta library.

library.bib and library.ris  every paper, for any reference manager or LaTeX
PDFs/                        the PDFs, in the library's folders (\"Not in a Folder\" for the rest)
Notes/                       one Markdown file per paper: its details, summary, highlights and notes
Library/                     the library itself, complete: change logs, settings and every paper's
                             files, as Lunta keeps them

To bring everything back into Lunta (also on another computer), use Restore from a Folder… in
Lunta's Back Up settings and choose this folder: papers, highlights, notes, tags and folders that
your library no longer has come back, and nothing in it is changed. The Library folder can also be
opened as a library on its own.
";

#[uniffi::export]
impl Library {
    /// Writes the whole library into a new folder "Lunta Library <date>" inside `into` (see the
    /// module's notes). Blocking and long for a large library: call it off the main thread.
    /// `listener` gets progress and can cancel.
    pub fn export_library(&self, into: String, listener: Option<Arc<dyn ExportListener>>) -> Result<LibraryExportReport> {
        let into = PathBuf::from(into);
        std::fs::create_dir_all(&into)?;
        let date = crate::webmeta::today();
        let mut name = format!("Lunta Library {date}");
        let mut n = 2;
        while into.join(&name).exists() {
            name = format!("Lunta Library {date} {n}");
            n += 1;
        }
        let tmp = into.join(format!(".{name}.partial-{}", uuid::Uuid::new_v4().simple()));
        let res = self.export_into(&tmp, listener.as_deref());
        match res {
            Ok(mut r) if !r.cancelled => {
                let to = into.join(&name);
                if let Err(e) = std::fs::rename(&tmp, &to) {
                    let _ = std::fs::remove_dir_all(&tmp);
                    return Err(e.into());
                }
                r.folder = to.to_string_lossy().into_owned();
                Ok(r)
            }
            other => {
                let _ = std::fs::remove_dir_all(&tmp);
                other
            }
        }
    }
}

impl Library {
    fn export_into(&self, out: &Path, listener: Option<&dyn ExportListener>) -> Result<LibraryExportReport> {
        let mut report = LibraryExportReport::default();
        let cancelled = || listener.is_some_and(|l| l.is_cancelled());
        let say = |done: u64, total: u64, step: &str| {
            if let Some(l) = listener {
                l.on_progress(done, total, step.to_string());
            }
        };
        std::fs::create_dir_all(out)?;
        let (root, remote) = {
            let g = self.inner.lock().unwrap();
            (g.store.root.clone(), g.store.remote.clone())
        };
        let mut papers = self.full_papers(PaperFilter::default(), SortKey::Title);
        let ids: Vec<String> = papers.iter().map(|p| p.id.clone()).collect();
        // citation keys fixed first, so file names, .bib and notes agree
        let _ = self.cite_keys(ids.clone());
        papers = self.full_papers(PaperFilter::default(), SortKey::Title);
        report.papers = papers.len() as u32;
        let lib_files = librarycopy::library_files(&root);
        let with_pdf: Vec<&Paper> = papers.iter().filter(|p| p.has_pdf).collect();
        let placements: usize = with_pdf.iter().map(|p| p.collections.len().max(1)).sum();
        let total = (lib_files.len() + placements + papers.len() + 2) as u64;
        let mut done = 0u64;

        // the library itself, lossless
        for rel in &lib_files {
            if cancelled() {
                report.cancelled = true;
                return Ok(report);
            }
            if done % 20 == 0 {
                say(done, total, "Copying the library…");
            }
            done += 1;
            if crate::backup::copy_file(&root.join(rel), &out.join("Library").join(rel)).is_err() {
                report.failed.push(format!("Library/{rel}"));
            }
        }
        for rel in remote.iter().filter(|r| !lib_files.contains(r)) {
            report.not_here.push(rel.clone());
        }

        // .bib and .ris
        say(done, total, "Writing library.bib and library.ris…");
        std::fs::write(out.join("library.bib"), self.export_bibtex(ids.clone()))?;
        std::fs::write(out.join("library.ris"), self.export_ris(ids.clone()))?;
        std::fs::write(out.join("README.txt"), README)?;
        done += 2;

        // PDFs by folder
        let folders = folder_paths(&self.collections());
        let mut taken = HashSet::new();
        let pdfs = out.join("PDFs");
        for p in &with_pdf {
            let from = out.join("Library").join("papers").join(&p.id).join(FileKind::Pdf.file_name());
            if !from.exists() {
                // only in the cloud (listed above), or it couldn't be copied
                done += p.collections.len().max(1) as u64;
                continue;
            }
            let name = notesfolder::notes_file_name(p).trim_end_matches(".md").to_string() + ".pdf";
            let mut dirs: Vec<PathBuf> = p.collections.iter().filter_map(|c| folders.get(c)).map(|f| pdfs.join(f)).collect();
            if dirs.is_empty() {
                dirs.push(pdfs.join("Not in a Folder"));
            }
            dirs.dedup();
            for dir in dirs {
                if cancelled() {
                    report.cancelled = true;
                    return Ok(report);
                }
                if done % 20 == 0 {
                    say(done, total, "Putting the PDFs in folders…");
                }
                done += 1;
                let to = free_name(&dir, &name, &mut taken);
                let ok = std::fs::create_dir_all(&dir).is_ok() && (std::fs::hard_link(&from, &to).is_ok() || crate::backup::copy_file(&from, &to).is_ok());
                if ok {
                    report.pdfs += 1;
                } else {
                    report.failed.push(to.strip_prefix(out).unwrap_or(&to).to_string_lossy().into_owned());
                }
            }
        }

        // Markdown notes
        let notes = out.join("Notes");
        std::fs::create_dir_all(&notes)?;
        for p in &papers {
            if cancelled() {
                report.cancelled = true;
                return Ok(report);
            }
            if done % 20 == 0 {
                say(done, total, "Writing the notes…");
            }
            done += 1;
            let Some(text) = self.paper_notes_markdown(p.id.clone()) else { continue };
            let to = free_name(&notes, &notesfolder::notes_file_name(p), &mut taken);
            match std::fs::write(&to, text) {
                Ok(()) => report.notes += 1,
                Err(_) => report.failed.push(format!("Notes/{}", to.file_name().unwrap_or_default().to_string_lossy())),
            }
        }
        say(total, total, "Done");
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    struct Listen {
        calls: AtomicU64,
        stop_after: u64,
        stopped: AtomicBool,
    }

    impl ExportListener for Listen {
        fn on_progress(&self, _done: u64, _total: u64, _step: String) {
            self.calls.fetch_add(1, Ordering::SeqCst);
        }
        fn is_cancelled(&self) -> bool {
            let n = self.calls.load(Ordering::SeqCst);
            let stop = n >= self.stop_after;
            if stop {
                self.stopped.store(true, Ordering::SeqCst);
            }
            stop
        }
    }

    fn small_library(d: &Path) -> Arc<Library> {
        let l = Library::open(d.join("lib").to_string_lossy().into(), d.join("cache").to_string_lossy().into(), "mac".into()).unwrap();
        let top = l.create_collection("Lesions/Rims".into(), None).unwrap();
        let sub = l.create_collection("Iron".into(), Some(top.id.clone())).unwrap();
        let m = |t: &str, a: &str, doi: &str| PaperMeta { title: t.into(), authors: vec![a.into()], date: "2021".into(), doi: doi.into(), ..Default::default() };
        let a = l.add_paper(m("Iron rims in chronic lesions", "Anna Smith", "10.1000/a"), Some(b"%PDF-a".to_vec()), None, None).unwrap();
        let b = l.add_paper(m("Paramagnetic rims", "Bo Lee", "10.1000/b"), Some(b"%PDF-b".to_vec()), None, None).unwrap();
        l.add_paper(m("No PDF here", "Cy Doe", "10.1000/c"), None, None, None).unwrap();
        l.set_membership(sub.id.clone(), a.id.clone(), true).unwrap();
        l.set_membership(top.id.clone(), a.id.clone(), true).unwrap();
        l.save_annotation(Annotation {
            id: String::new(),
            paper_id: a.id.clone(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: "epub".into(),
            position: String::new(),
            quote: "iron rims".into(),
            prefix: String::new(),
            suffix: String::new(),
            note: "the key finding".into(),
            created: 0,
            modified: 0,
            spans: String::new(),
        })
        .unwrap();
        let _ = b;
        l
    }

    #[test]
    fn exports_the_expected_files() {
        let d = tempfile::tempdir().unwrap();
        let l = small_library(d.path());
        let listen = Arc::new(Listen { calls: AtomicU64::new(0), stop_after: u64::MAX, stopped: AtomicBool::new(false) });
        let r = l.export_library(d.path().join("out").to_string_lossy().into(), Some(listen.clone())).unwrap();
        assert!(r.failed.is_empty() && !r.cancelled, "{r:?}");
        assert_eq!((r.papers, r.pdfs, r.notes), (3, 3, 3));
        assert!(listen.calls.load(Ordering::SeqCst) > 0);
        let f = Path::new(&r.folder);
        assert!(f.file_name().unwrap().to_string_lossy().starts_with("Lunta Library "));
        let bib = std::fs::read_to_string(f.join("library.bib")).unwrap();
        assert!(bib.contains("Smith2021iron") && bib.contains("Lee2021paramagnetic") && bib.contains("Doe2021no"), "{bib}");
        assert!(std::fs::read_to_string(f.join("library.ris")).unwrap().contains("TY  - "));
        assert!(f.join("README.txt").exists());
        // by folder: a in its folder and its subfolder, b in none
        assert_eq!(std::fs::read(f.join("PDFs/Lesions-Rims/Smith2021iron.pdf")).unwrap(), b"%PDF-a");
        assert!(f.join("PDFs/Lesions-Rims/Iron/Smith2021iron.pdf").exists());
        assert!(f.join("PDFs/Not in a Folder/Lee2021paramagnetic.pdf").exists());
        let note = std::fs::read_to_string(f.join("Notes/Smith2021iron.md")).unwrap();
        assert!(note.contains("iron rims") && note.contains("the key finding"));
        assert!(f.join("Notes/Doe2021no.md").exists());
        // the library, lossless: it opens as one, with everything
        assert!(f.join("Library/ops/mac.jsonl").exists());
        let o = Library::open(f.join("Library").to_string_lossy().into(), d.path().join("cache-o").to_string_lossy().into(), "reader".into()).unwrap();
        assert_eq!(o.full_papers(PaperFilter::default(), SortKey::Added).len(), 3);
        assert_eq!(o.collections().len(), 2);
        // a second export the same day gets its own folder
        let r2 = l.export_library(d.path().join("out").to_string_lossy().into(), None).unwrap();
        assert_ne!(r2.folder, r.folder);
        // and Restore takes the export folder itself
        assert!(l.restore_preview(r.folder.clone()).unwrap().papers.is_empty());
    }

    #[test]
    fn a_cancelled_export_leaves_nothing() {
        let d = tempfile::tempdir().unwrap();
        let l = small_library(d.path());
        let listen = Arc::new(Listen { calls: AtomicU64::new(0), stop_after: 1, stopped: AtomicBool::new(false) });
        let r = l.export_library(d.path().join("out").to_string_lossy().into(), Some(listen.clone())).unwrap();
        assert!(r.cancelled && r.folder.is_empty());
        assert!(listen.stopped.load(Ordering::SeqCst));
        assert_eq!(std::fs::read_dir(d.path().join("out")).unwrap().count(), 0, "nothing half-made left");
    }
}
