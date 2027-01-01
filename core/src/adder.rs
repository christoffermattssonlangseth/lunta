//! Adding papers and making reading views with the Rust converter (feature "convert"), exported
//! to UniFFI for the Android app. Mirrors LibraryModel.add / makeReadingView / attachPDF in
//! apple/Shared and desktop/src-tauri/src/add.rs, and "Use this page's full text" (pagetext) for
//! the app's journal page. Everything here blocks (network), so call it off the main thread.

use crate::convert::{self, ConversionResult, Options};
use crate::pagetext::{self, PageOutcome, PageOutcomeKind, PageSubmission};
use crate::model::{CoreError, FileKind, Paper, PaperMeta, Result};
use crate::{Library, ProgressListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(uniffi::Record, Clone, Debug)]
pub struct AddOutcome {
    pub paper: Paper,
    /// Set when the paper was added but no reading view could be made (the converter's reason).
    pub note: Option<String>,
    /// A PDF added for a paper already in the library that has another PDF: the paper kept its
    /// own (and its reading view), as adding never replaces one; Replace PDF changes it, after
    /// asking. Older apps don't read it.
    #[uniffi(default = false)]
    pub kept_other_pdf: bool,
}

/// What "Use this page's full text" did (pagetext's [`PageOutcome`], for UniFFI).
#[derive(uniffi::Record, Clone, Debug)]
pub struct PageFullText {
    pub kind: PageOutcomeKind,
    pub paper_id: Option<String>,
    /// The core's own sentence (it names the backup folder).
    pub message: String,
    pub words: u32,
    pub images: u32,
    pub notes: Vec<String>,
    /// e.g. "Full text from cell.com"
    pub source: String,
    /// the reader used, e.g. "Atypon"
    pub reader: String,
    /// highlights in the reading view that was there
    pub highlights: u32,
    /// quotes of those the page's text wouldn't have (kept: the reading view stayed)
    pub unmatched: Vec<String>,
    /// the folder the previous reading view (or, when kept, the page's version) was saved in
    pub backup: Option<String>,
    pub dry_run: bool,
}

impl From<PageOutcome> for PageFullText {
    fn from(o: PageOutcome) -> Self {
        PageFullText {
            kind: o.kind,
            paper_id: o.paper_id,
            message: o.message,
            words: o.words as u32,
            images: o.images as u32,
            notes: o.notes,
            source: o.source,
            reader: o.reader,
            highlights: o.highlights as u32,
            unmatched: o.unmatched,
            backup: o.backup,
            dry_run: o.dry_run,
        }
    }
}

/// Where the PDFium library can be found (feature "pdf"); call once at start-up with the app's
/// native library directory. Without it the system library path is searched.
#[uniffi::export]
pub fn set_pdfium_path(path: String) {
    std::env::set_var("PDFIUM_PATH", path);
}

#[derive(Clone)]
struct Say(Option<Arc<dyn ProgressListener>>);

impl Say {
    fn say(&self, m: &str) {
        if let (Some(p), false) = (&self.0, m.trim().is_empty()) {
            p.on_progress(m.trim().to_string());
        }
    }
}

enum Conv {
    Input(String),
    File(PathBuf),
    /// A library paper's PDF, with the paper's DOI (an XML version is looked for by it first).
    PaperPdf(PathBuf, String),
    /// A PDF converted without going online (a paper added without online lookups).
    OfflinePdf(PathBuf),
}

type Converted = (Vec<u8>, String, ConversionResult);

/// A scanned PDF's recognized text (feature "pdf"; nothing without it).
#[cfg(feature = "pdf")]
type Recognized = convert::pdf::recognized::Recognized;
#[cfg(not(feature = "pdf"))]
type Recognized = ();

fn run(input: Conv, say: &Say) -> std::result::Result<Converted, String> {
    run_recognized(input, say, &Recognized::default())
}

/// `run`, with the text recognized in a scanned PDF's pages for the pages without their own.
fn run_recognized(input: Conv, say: &Say, recognized: &Recognized) -> std::result::Result<Converted, String> {
    let tmp = std::env::temp_dir().join(format!("lunta-conv-{}", uuid::Uuid::new_v4()));
    let s = say.clone();
    let doi = match &input {
        Conv::PaperPdf(_, d) if !d.is_empty() => Some(d.clone()),
        _ => None,
    };
    let offline = matches!(input, Conv::OfflinePdf(_));
    #[allow(unused_mut)]
    let mut opts = Options { log: Some(Box::new(move |m: &str| s.say(m))), offline, doi, work_type: None, ..Default::default() };
    #[cfg(feature = "pdf")]
    {
        opts.recognized = recognized.clone();
    }
    #[cfg(not(feature = "pdf"))]
    let _ = recognized;
    let r = match &input {
        Conv::Input(s) => convert::convert_with(s, &tmp, &opts),
        Conv::File(p) | Conv::PaperPdf(p, _) | Conv::OfflinePdf(p) => convert::convert_file_with(p, &tmp, &opts),
    };
    let out = match r {
        Ok(r) => std::fs::read(&r.file).map(|d| (d, r.fulltext.clone(), r)).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

/// Fills the details `m` lacks from `got` (authors; a fuller date that agrees with it; an
/// abstract), never replacing any it has. Whether anything changed.
pub(crate) fn fill_missing(m: &mut PaperMeta, got: &PaperMeta) -> bool {
    let mut changed = false;
    if m.authors.is_empty() && !got.authors.is_empty() {
        m.authors = got.authors.clone();
        changed = true;
    }
    if m.date.len() < got.date.len() && got.date.starts_with(&m.date) {
        m.date = got.date.clone();
        changed = true;
    }
    if m.abstract_text.trim().is_empty() && !got.abstract_text.trim().is_empty() {
        m.abstract_text = got.abstract_text.clone();
        changed = true;
    }
    changed
}

#[cfg(test)]
mod fill_missing_tests {
    use super::*;

    #[test]
    fn a_web_page_protected_meanwhile_is_not_joined() {
        let dir = std::env::temp_dir().join(format!("lunta-adder-{}", uuid::Uuid::new_v4()));
        let lib = Library::open(dir.join("lib").to_string_lossy().into(), dir.join("cache").to_string_lossy().into(), "test".into()).unwrap();
        let web = |title: &str, url: &str| PaperMeta { title: title.into(), url: url.into(), work_type: "webpage".into(), ..Default::default() };
        let there = lib.add_paper(web("A post", "https://blog.example.org/post"), None, None, None).unwrap();
        let adding = lib.add_paper(web("blog.example.org/p?id=1", "https://blog.example.org/p?id=1"), None, None, None).unwrap();
        assert_eq!(lib.web_page_there(&adding, "https://blog.example.org/post").map(|p| p.id), Some(there.id.clone()));
        lib.set_keep_from_ai(adding.id.clone(), true).unwrap();
        let adding = lib.paper(adding.id.clone()).unwrap();
        assert!(lib.web_page_there(&adding, "https://blog.example.org/post").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_request_waits_for_a_local_pdf_and_respects_a_later_lock() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().join("lib").display().to_string(), dir.path().join("cache").display().to_string(), "test".into()).unwrap();
        let p = lib.add_protected_paper(PaperMeta { title: "Offline".into(), ..Default::default() }, None, None, None, false, true).unwrap();
        lib.set_remote_files(vec![format!("papers/{}/paper.pdf", p.id)]);
        let token = lib.request_reading_view_remake(p.id.clone(), String::new()).unwrap();
        assert!(lib.make_requested_reading_view(p.id.clone(), token.clone()).is_err());
        assert_eq!(lib.pending_reading_view_remakes()[&p.id], token);
        lib.set_keep_from_ai(p.id.clone(), true).unwrap();
        assert!(lib.pending_reading_view_remakes().is_empty());
        assert!(lib.save_requested_reading_view(p.id.clone(), token, b"book".to_vec(), "words".into()).is_err());
        assert!(!lib.paper(p.id).unwrap().has_epub);
    }

    #[test]
    fn a_remade_reading_view_fills_only_missing_details() {
        let got = PaperMeta { authors: vec!["Ada Lovelace".into()], date: "2026-12-01".into(), abstract_text: "A.".into(), ..Default::default() };
        let mut m = PaperMeta { date: "2026".into(), ..Default::default() };
        assert!(fill_missing(&mut m, &got));
        assert_eq!((m.authors.clone(), m.date.as_str(), m.abstract_text.as_str()), (vec!["Ada Lovelace".to_string()], "2026-12-01", "A."));
        // what the paper has stays
        let mut mine = PaperMeta { authors: vec!["Me".into()], date: "2025-01-02".into(), abstract_text: "Mine.".into(), ..Default::default() };
        assert!(!fill_missing(&mut mine, &got));
        assert_eq!((mine.authors[0].as_str(), mine.date.as_str(), mine.abstract_text.as_str()), ("Me", "2025-01-02", "Mine."));
        // a different year is not a fuller date
        let mut other = PaperMeta { date: "2025".into(), authors: vec!["X".into()], abstract_text: "x".into(), ..Default::default() };
        assert!(!fill_missing(&mut other, &got));
    }
}

fn meta_from(c: &ConversionResult) -> PaperMeta {
    PaperMeta {
        title: c.meta.title.clone(),
        authors: c.meta.authors.clone(),
        date: c.meta.date.clone(),
        journal: c.meta.journal.clone(),
        doi: c.meta.doi.clone(),
        arxiv: c.meta.arxiv.clone(),
        abstract_text: c.meta.abstract_text.clone(),
        license: c.meta.license.clone(),
        keywords: c.meta.keywords.clone(),
        url: c.meta.url.clone(),
        ..Default::default()
    }
}

fn inv(e: impl ToString) -> CoreError {
    CoreError::Invalid(e.to_string())
}

#[uniffi::export]
impl Library {
    /// Adds a paper by DOI, PMCID, PubMed id, arXiv id or link: metadata from the lookup, reading
    /// view from the converter when an open full text exists.
    pub fn add_from_input(&self, input: String, progress: Option<Arc<dyn ProgressListener>>) -> Result<AddOutcome> {
        let say = Say(progress);
        let input = input.trim().to_string();
        if input.is_empty() {
            return Err(inv("Type a DOI, PMCID, arXiv id or link first."));
        }
        // a plain web page or blog post (a page that declares a DOI is added as that paper)
        let mut web_error = None;
        if crate::webmeta::is_web_link(&input) {
            match self.add_web_page(input.clone(), None, say.0.clone()) {
                Ok(o) => return Ok(o),
                Err(e) => web_error = Some(e.to_string()),
            }
        }
        say.say(&format!("Looking up {input}…"));
        let meta = crate::resolve_metadata(input.clone()).ok();
        say.say("Making the reading view…");
        let conv = run(Conv::Input(input.clone()), &say);
        let mut m = meta.unwrap_or_default();
        if m.title.is_empty() {
            if let Ok((_, _, r)) = &conv {
                let from = meta_from(r);
                if m.doi.is_empty() {
                    m = from;
                } else {
                    m.title = from.title;
                    if m.authors.is_empty() {
                        m.authors = from.authors;
                    }
                }
            }
        }
        if m.title.is_empty() && m.doi.is_empty() {
            let why = web_error.unwrap_or_else(|| conv.err().unwrap_or_default());
            return Err(inv(format!("Couldn't find “{input}”. Try a DOI or a link to the article.{}", if why.is_empty() { String::new() } else { format!("\n{why}") })));
        }
        let (epub, text, note) = match conv {
            Ok((e, t, _)) => (Some(e), Some(t), None),
            Err(e) => (None, None, Some(e)),
        };
        let paper = self.add_paper(m, None, epub, text)?;
        Ok(AddOutcome { paper, note, kept_other_pdf: false })
    }

    /// The rest of adding a paper `start_add` put in at once: its details looked up (and the
    /// reading view made from an open XML or HTML version at the same time), then, with no
    /// such version, a free PDF (the paper can be read as its PDF from then on) and the reading
    /// view made from it. `stage` hears what is being done, in turn: "Finding the details…",
    /// "Making the reading view…", "Finding the PDF…", "Making the reading view…" (each a
    /// moment to show the paper again: its details, then its PDF, are in). A title is first
    /// looked up at Crossref ("Finding the paper…"); a web page is read ("Reading example.com…"),
    /// its details and reading view from it (a page that declares a DOI goes on as that paper).
    /// Returns the paper as it is now (another id when it turned out to be in the library
    /// already, see `fill_in`). When the details can't be found (and no full text either), or
    /// the page can't be read (a robot check), the paper stays as it was put in and the error
    /// says why: Retry calls this again. The paper's mark (`pending_add`) goes when it is done,
    /// or keeps the error. One add of a paper at a time in a process (an error for a second).
    /// Blocks (network).
    pub fn finish_add(&self, id: String, input: String, find_pdf: bool, stage: Option<Arc<dyn ProgressListener>>) -> Result<AddOutcome> {
        let input = input.trim().to_string();
        if self.paper(id.clone()).is_some_and(|p| p.no_lookups) {
            return Err(crate::no_lookups_error());
        }
        if !self.claim_add(&id) {
            return Err(inv("This paper is being added already."));
        }
        struct Release<'a>(&'a Library, String);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                self.0.release_add(&self.1);
            }
        }
        let _release = Release(self, id.clone());
        // marked as being added here, from now (Retry, an add taken up again, one from before 1.3)
        let me = self.device();
        if !self.pending_add(id.clone()).is_some_and(|a| a.problem.is_empty() && a.device == me && a.input == input) {
            self.set_adding(id.clone(), input.clone())?;
        }
        let say = Say(stage);
        let r = if crate::webmeta::is_web_link(&input) {
            self.finish_web_add(id.clone(), &input, find_pdf, &say)
        } else if crate::metadata::has_identifier(&input) {
            self.finish_paper_add(id.clone(), input.clone(), find_pdf, &say)
        } else {
            // a title: its paper at Crossref, then as that paper
            say.say("Finding the paper…");
            match crate::refcite::resolve_reference(&input) {
                Ok(Some(ids)) if !ids.doi.is_empty() || !ids.arxiv.is_empty() => {
                    let by = if ids.doi.is_empty() { format!("arXiv:{}", ids.arxiv) } else { ids.doi.clone() };
                    self.finish_paper_add(id.clone(), by, find_pdf, &say)
                }
                Ok(_) => Err(inv(format!("Couldn’t find a paper titled “{input}”. Add it by its DOI or a link to it, or check the title."))),
                Err(e) => Err(inv(format!("Couldn’t look up “{input}”: {e}"))),
            }
        };
        match &r {
            Ok(o) => self.add_done(o.paper.id.clone(), None)?,
            Err(e) => self.add_done(id, Some(e.to_string()))?,
        }
        r
    }
}

impl Library {
    /// The paper in the library already with the address a web page being added (`old`) turned
    /// out to have, to join it into. None when `old` was protected meanwhile (Keep Away from AI
    /// turned on while the page was read): it would go for good with the join.
    fn web_page_there(&self, old: &Paper, url: &str) -> Option<Paper> {
        if old.keep_from_ai || old.no_lookups {
            return None;
        }
        self.url_match(url, true).filter(|p| p.id != old.id)
    }

    /// A web page put in by `start_add`: read, then its details and reading view from it.
    fn finish_web_add(&self, id: String, url: &str, find_pdf: bool, say: &Say) -> Result<AddOutcome> {
        let host = url.split('/').nth(2).unwrap_or(url).trim_start_matches("www.");
        say.say(&format!("Reading {host}…"));
        let (final_url, html) = crate::webmeta::fetch(url).map_err(|e| match e {
            CoreError::Invalid(m) => inv(m),
            e => inv(format!("Couldn’t read {host}: {e}")),
        })?;
        let page = crate::webmeta::read(&html, &final_url, "");
        if !page.scholarly_id.is_empty() {
            // the page is a paper's: added as that paper (its address stays its link)
            say.say(&format!("The page is a paper's: {}", page.scholarly_id));
            // (not a web page: the paper's details only)
            let p = self.paper(id.clone()).ok_or(CoreError::NotFound(id.clone()))?;
            let meta = PaperMeta { title: page.scholarly_id.clone(), url: p.meta.url.clone(), ..Default::default() };
            self.op(crate::store::OpKind::SetMeta { paper: id.clone(), meta })?;
            return self.finish_paper_add(id, page.scholarly_id.clone(), find_pdf, say);
        }
        let old = self.paper(id.clone()).ok_or(CoreError::NotFound(id.clone()))?;
        if let Some(there) = self.web_page_there(&old, &page.url) {
            // in the library already by its address (redirected, or its canonical one)
            let now = self.join_into(&old, there.id, &PaperMeta::default())?;
            let paper = self.paper(now.clone()).ok_or(CoreError::NotFound(now))?;
            return Ok(AddOutcome { paper, note: None, kept_other_pdf: false });
        }
        let mut m = page.meta.clone();
        if m.title.trim().is_empty() {
            // (keeps the site and path it was put in with)
            m.title = String::new();
        }
        let id = self.fill_in(id, m)?;
        say.say("Making the reading view…");
        let tmp = std::env::temp_dir().join(format!("lunta-web-{}", uuid::Uuid::new_v4()));
        let s = say.clone();
        let opts = Options { log: Some(Box::new(move |m: &str| s.say(m))), offline: false, doi: None, work_type: None, ..Default::default() };
        let conv = convert::convert_web_page_with(&page, &tmp, &opts)
            .map_err(|e| e.to_string())
            .and_then(|r| std::fs::read(&r.file).map(|d| (d, r.fulltext.clone())).map_err(|e| e.to_string()));
        let _ = std::fs::remove_dir_all(&tmp);
        let note = match conv {
            Ok((epub, text)) => {
                self.attach_file(id.clone(), FileKind::Epub, epub)?;
                self.attach_file(id.clone(), FileKind::Fulltext, text.into_bytes())?;
                None
            }
            Err(e) => Some(e),
        };
        let paper = self.paper(id.clone()).ok_or(CoreError::NotFound(id))?;
        Ok(AddOutcome { paper, note, kept_other_pdf: false })
    }

    /// A paper put in by `start_add` with an identifier (`input`): its details, reading view and PDF.
    fn finish_paper_add(&self, id: String, input: String, find_pdf: bool, say: &Say) -> Result<AddOutcome> {
        let say = say.clone();
        let quiet = Say(None);
        say.say("Finding the details…");
        std::thread::scope(|s| -> Result<AddOutcome> {
            // the reading view needs none of the details: made while they are looked up
            let mut making = Some(s.spawn(|| run(Conv::Input(input.clone()), &quiet)));
            let meta = crate::resolve_metadata(input.clone());
            let mut m = meta.as_ref().ok().cloned().unwrap_or_default();
            let mut early = None;
            if m.title.is_empty() && m.doi.is_empty() {
                // nothing found: what the reading view read, if one is made
                let c = making.take().map(|h| h.join().unwrap_or_else(|_| Err("The converter stopped.".to_string()))).unwrap_or_else(|| Err(String::new()));
                if let Ok((_, _, r)) = &c {
                    m = meta_from(r);
                }
                if m.title.is_empty() && m.doi.is_empty() {
                    let why = match (&meta, &c) {
                        (Err(e), _) => e.to_string(),
                        (_, Err(e)) => e.clone(),
                        _ => String::new(),
                    };
                    return Err(inv(format!("Couldn’t find the details of “{input}”.{}", if why.is_empty() { String::new() } else { format!(" {why}") })));
                }
                early = Some(c);
            }
            let id = self.fill_in(id, m)?;
            let conv = match early {
                Some(c) => c,
                None => {
                    let conv = making.take().ok_or(CoreError::NotFound(id.clone()))?;
                    if !conv.is_finished() {
                        say.say("Making the reading view…");
                    }
                    // an open XML version is quick to make (or to fail); one that isn't, a free PDF
                    // meanwhile, so the paper can be read as its PDF while it is made
                    let wait = std::time::Instant::now() + std::time::Duration::from_secs(3);
                    while !conv.is_finished() && std::time::Instant::now() < wait {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    if !conv.is_finished() && find_pdf {
                        self.pdf_while_adding(&id, &say);
                        if !conv.is_finished() {
                            say.say("Making the reading view…");
                        }
                    }
                    conv.join().unwrap_or_else(|_| Err("The converter stopped.".to_string()))
                }
            };
            let mut note = None;
            match conv {
                Ok((epub, text, r)) => {
                    // details without a title (a DOI Crossref has no title for): the reading view's
                    if self.paper(id.clone()).is_some_and(|p| p.meta.title == input) && !r.meta.title.is_empty() {
                        let from = meta_from(&r);
                        self.fill_in(id.clone(), PaperMeta { title: from.title, authors: from.authors, ..Default::default() })?;
                    }
                    // (a paper it turned out to be, that has its own reading view, keeps it)
                    if !self.paper(id.clone()).is_some_and(|p| p.has_epub) {
                        self.attach_file(id.clone(), FileKind::Epub, epub)?;
                        self.attach_file(id.clone(), FileKind::Fulltext, text.into_bytes())?;
                    }
                }
                Err(_) if self.paper(id.clone()).is_some_and(|p| p.has_epub) => {}
                Err(e) => {
                    note = Some(e);
                    if find_pdf {
                        self.pdf_while_adding(&id, &say);
                    }
                    let p = self.paper(id.clone()).ok_or(CoreError::NotFound(id.clone()))?;
                    if let Some(pdf) = self.file_path(id.clone(), FileKind::Pdf) {
                        say.say("Making the reading view…");
                        match run(Conv::PaperPdf(PathBuf::from(pdf), p.meta.doi.clone()), &quiet) {
                            Ok((epub, text, _)) => {
                                self.attach_file(id.clone(), FileKind::Epub, epub)?;
                                self.attach_file(id.clone(), FileKind::Fulltext, text.into_bytes())?;
                                note = None;
                            }
                            Err(e) => note = Some(e),
                        }
                    }
                }
            }
            let paper = self.paper(id.clone()).ok_or(CoreError::NotFound(id))?;
            Ok(AddOutcome { paper, note, kept_other_pdf: false })
        })
    }
}

#[uniffi::export]
impl Library {
    /// Adds a web page or blog post by its address: its details from the page (read today), its
    /// reading view from its main text (images fetched). `html`: the page as the browser has it
    /// (the browser extension's Save); without it the page is fetched once. A page that declares
    /// a DOI is added as that paper; one already in the library (same address) is kept, and
    /// gets the reading view if it had none. A page with too little text for a reading view is
    /// added with its details and a note saying so.
    pub fn add_web_page(&self, url: String, html: Option<String>, progress: Option<Arc<dyn ProgressListener>>) -> Result<AddOutcome> {
        let say = Say(progress.clone());
        let url = url.trim().to_string();
        let page = match html.filter(|h| !h.trim().is_empty()) {
            Some(h) => crate::webmeta::read(&h, &url, ""),
            None => {
                say.say(&format!("Reading {}…", url.split('/').nth(2).unwrap_or(&url)));
                let (final_url, h) = crate::webmeta::fetch(&url)?;
                crate::webmeta::read(&h, &final_url, "")
            }
        };
        if !page.scholarly_id.is_empty() {
            say.say(&format!("The page is a paper's: {}", page.scholarly_id));
            return self.add_from_input(page.scholarly_id.clone(), progress);
        }
        if let Some(p) = self.url_match(&page.url, true) {
            if p.has_epub {
                return Ok(AddOutcome { paper: p, note: None, kept_other_pdf: false });
            }
        }
        say.say("Making the reading view…");
        let tmp = std::env::temp_dir().join(format!("lunta-web-{}", uuid::Uuid::new_v4()));
        let s = say.clone();
        let opts = Options { log: Some(Box::new(move |m: &str| s.say(m))), offline: false, doi: None, work_type: None, ..Default::default() };
        let conv = convert::convert_web_page_with(&page, &tmp, &opts)
            .map_err(|e| e.to_string())
            .and_then(|r| std::fs::read(&r.file).map(|d| (d, r.fulltext.clone())).map_err(|e| e.to_string()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut m = page.meta.clone();
        if m.title.is_empty() {
            m.title = page.url.clone();
        }
        let (epub, text, note) = match conv {
            Ok((e, t)) => (Some(e), Some(t), None),
            Err(e) => (None, None, Some(e)),
        };
        let paper = self.add_paper(m, None, epub, text)?;
        Ok(AddOutcome { paper, note, kept_other_pdf: false })
    }

    /// Adds a PDF file as a new paper (the converter reads its metadata and, via the DOI, an open
    /// full text if there is one); the PDF is kept.
    pub fn add_from_pdf(&self, path: String, progress: Option<Arc<dyn ProgressListener>>) -> Result<AddOutcome> {
        let say = Say(progress);
        let data = std::fs::read(&path).map_err(|e| inv(format!("Couldn't read the file: {e}")))?;
        if !data.starts_with(b"%PDF") {
            return Err(inv("That isn't a readable PDF."));
        }
        say.say("Reading the PDF…");
        let conv = run(Conv::File(PathBuf::from(&path)), &say);
        let mut m = match &conv {
            Ok((_, _, r)) => meta_from(r),
            // A failed reading view needn't cost the PDF its identity or its metadata lookup.
            Err(_) => {
                let doi = convert::pdf_doi(&data).unwrap_or_default();
                PaperMeta { arxiv: crate::metadata::arxiv_in(&doi).unwrap_or_default(), doi, ..Default::default() }
            }
        };
        if !m.doi.is_empty() {
            if let Ok(full) = crate::resolve_metadata(m.doi.clone()) {
                if !full.title.is_empty() {
                    m = full;
                }
            }
        }
        if m.title.trim().is_empty() {
            m.title = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into());
        }
        let (epub, text, note) = match conv {
            Ok((e, t, _)) => (Some(e), Some(t), None),
            Err(e) => (None, None, Some(e)),
        };
        // a paper already in the library (the PDF downloaded after Find PDF pointed to PubMed
        // Central, shared to Lunta): it gets the PDF and the reading view only if it has none, so
        // a PDF it has, and a reading view made from the publisher's text (and the highlights in
        // them), stay. One that keeps another PDF doesn't get this one's reading view either: a
        // missing one is made from the PDF it keeps.
        if !m.doi.is_empty() {
            if let Some(p) = self.doi_match(&m.doi, true) {
                let f = self.add_missing_files(p.id.clone(), Some(data), epub, text)?;
                let mut note = if p.has_epub || f.reading_view_added { None } else { note };
                if f.kept_other_pdf && !p.has_epub {
                    note = self.make_reading_view(p.id.clone(), say.0.clone()).err().map(|e| e.to_string());
                }
                let paper = self.paper(p.id.clone()).ok_or(CoreError::NotFound(p.id))?;
                return Ok(AddOutcome { paper, note, kept_other_pdf: f.kept_other_pdf });
            }
        }
        let paper = self.add_paper(m, Some(data), epub, text)?;
        Ok(AddOutcome { paper, note, kept_other_pdf: false })
    }

    /// Add Without Online Lookups, from a PDF file: a new paper (never joined with one in the
    /// library) with the details the PDF itself has and its reading view made from it, offline;
    /// nothing about it is looked up, now or later (`Library::add_protected_paper`, with
    /// `keep_from_ai` as given). For manuscripts under review.
    pub fn add_protected_from_pdf(&self, path: String, keep_from_ai: bool, progress: Option<Arc<dyn ProgressListener>>) -> Result<AddOutcome> {
        let say = Say(progress);
        let data = std::fs::read(&path).map_err(|e| inv(format!("Couldn't read the file: {e}")))?;
        if !data.starts_with(b"%PDF") {
            return Err(inv("That isn't a readable PDF."));
        }
        say.say("Reading the PDF (nothing is looked up online)…");
        let conv = run(Conv::OfflinePdf(PathBuf::from(&path)), &say);
        let mut m = match &conv {
            Ok((_, _, r)) => meta_from(r),
            Err(_) => PaperMeta::default(),
        };
        if m.title.trim().is_empty() {
            m.title = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into());
        }
        let (epub, text, note) = match conv {
            Ok((e, t, _)) => (Some(e), Some(t), None),
            Err(e) => (None, None, Some(e)),
        };
        let paper = self.add_protected_paper(m, Some(data), epub, text, keep_from_ai, true)?;
        Ok(AddOutcome { paper, note, kept_other_pdf: false })
    }

    /// Makes the reading view for a paper that has none: arXiv's HTML for arXiv papers, else the
    /// converter on the PDF, else the PMCID / DOI, else an open-access PDF. For a paper added
    /// without online lookups: from its own PDF only, offline.
    pub fn make_reading_view(&self, id: String, progress: Option<Arc<dyn ProgressListener>>) -> Result<()> {
        self.make_reading_view_recognized(id, progress, &Recognized::default())
    }
}

/// Recognize Text for a scanned PDF (no text layer) on Windows, Linux and Android, as the Mac,
/// iPhone and iPad do it (apple/Shared/TextRecognition.swift): the app reads the pages without
/// text on the device (Windows.Media.Ocr, Tesseract, ML Kit) and passes their lines here; the
/// reading view is then made as usual from them. Nothing is uploaded and the PDF is not changed.
#[cfg(feature = "pdf")]
#[uniffi::export]
impl Library {
    /// The paper's PDF on this device is a scanned image with no text layer (or almost none), so
    /// Recognize Text is offered for it. False without a PDF here.
    pub fn pdf_needs_text_recognition(&self, id: String) -> bool {
        let Some(pdf) = self.file_path(id, FileKind::Pdf) else { return false };
        std::fs::read(pdf).map(|d| convert::pdf::recognized::needs_recognition(&d)).unwrap_or(false)
    }

    /// The pages of the paper's PDF (from 0) without text of their own: the ones to recognize.
    pub fn pdf_pages_without_text(&self, id: String) -> Result<Vec<u32>> {
        let pdf = self.file_path(id, FileKind::Pdf).ok_or_else(|| inv("This paper has no PDF on this device."))?;
        let data = std::fs::read(pdf).map_err(inv)?;
        Ok(convert::pdf::recognized::pages_without_text(&data).map_err(inv)?.into_iter().map(|i| i as u32).collect())
    }

    /// Makes the reading view (as Make Reading View does; an open XML version by DOI still comes
    /// first) with the text recognized in the PDF's pages without their own.
    pub fn make_reading_view_from_recognized_text(&self, id: String, pages: Vec<convert::pdf::recognized::ScannedPage>, progress: Option<Arc<dyn ProgressListener>>) -> Result<()> {
        if !pages.iter().any(|p| !p.lines.is_empty()) {
            return Err(inv("No text was recognized in this PDF."));
        }
        self.make_reading_view_recognized(id, progress, &convert::pdf::recognized::from_scanned(pages))
    }
}

impl Library {
    fn make_reading_view_recognized(&self, id: String, progress: Option<Arc<dyn ProgressListener>>, recognized: &Recognized) -> Result<()> {
        let (epub, text, report) = self.convert_reading_view(id.clone(), progress, recognized)?;
        self.attach_file(id.clone(), FileKind::Epub, epub)?;
        self.attach_file(id.clone(), FileKind::Fulltext, text.into_bytes())?;
        // details the paper lacks (a PDF added before the converter could read its byline): filled
        // from the new conversion, never replacing what the paper has
        if let Some(p) = self.paper(id.clone()).filter(|p| !p.no_lookups) {
            let got = meta_from(&report);
            let mut m = p.meta.clone();
            if fill_missing(&mut m, &got) {
                self.update_meta(id, m)?;
            }
        }
        Ok(())
    }
}

impl Library {
    /// Windows and Linux use the Rust converter. A failed conversion leaves the request
    /// for another device. An agent's request only replaces the view, never the metadata.
    pub fn make_requested_reading_view(&self, id: String, request: String) -> Result<()> {
        if self.pending_reading_view_remakes().get(&id) != Some(&request) || self.file_path(id.clone(), FileKind::Pdf).is_none() {
            return Err(inv("No pending request with a PDF on this device."));
        }
        let (epub, text, _) = self.convert_reading_view(id.clone(), None, &Recognized::default())?;
        self.save_requested_reading_view(id, request, epub, text)
    }

    fn convert_reading_view(&self, id: String, progress: Option<Arc<dyn ProgressListener>>, recognized: &Recognized) -> Result<Converted> {
        let say = Say(progress);
        let p = self.paper(id.clone()).ok_or(CoreError::NotFound(id.clone()))?;
        if p.no_lookups {
            // from its own PDF only, offline (no XML version looked for by its DOI)
            let pdf = self.file_path(id.clone(), FileKind::Pdf).ok_or_else(|| inv("This paper has no PDF on this device to make its reading view from."))?;
            return run_recognized(Conv::OfflinePdf(PathBuf::from(pdf)), &say, recognized).map_err(inv);
        }
        let arxiv = if !p.meta.arxiv.is_empty() {
            p.meta.arxiv.clone()
        } else if p.meta.doi.to_lowercase().starts_with("10.48550/arxiv.") {
            p.meta.doi["10.48550/arxiv.".len()..].to_string()
        } else {
            String::new()
        };
        let mut errors: Vec<String> = vec![];
        let mut result = None;
        if !arxiv.is_empty() {
            match run(Conv::Input(format!("arxiv:{arxiv}")), &say) {
                Ok(r) => result = Some(r),
                Err(e) => errors.push(e),
            }
        }
        // a PMC paper without a DOI: its XML beats the PDF
        if result.is_none() && p.meta.doi.is_empty() && !p.meta.pmcid.is_empty() {
            match run(Conv::Input(p.meta.pmcid.clone()), &say) {
                Ok(r) => result = Some(r),
                Err(e) => errors.push(e),
            }
        }
        if result.is_none() {
            if let Some(pdf) = self.file_path(id.clone(), FileKind::Pdf) {
                match run_recognized(Conv::PaperPdf(PathBuf::from(pdf), p.meta.doi.clone()), &say, recognized) {
                    Ok(r) => result = Some(r),
                    Err(e) => errors.push(e),
                }
            }
        }
        if result.is_none() {
            for input in [&p.meta.pmcid, &p.meta.doi] {
                if input.is_empty() {
                    continue;
                }
                match run(Conv::Input(input.clone()), &say) {
                    Ok(r) => {
                        result = Some(r);
                        break;
                    }
                    Err(e) => errors.push(e),
                }
            }
        }
        if result.is_none() && !p.has_pdf && (!p.meta.doi.is_empty() || !p.meta.arxiv.is_empty()) {
            say.say("Looking for an open-access PDF…");
            if let Ok(Some(_)) = self.find_pdf(id.clone()) {
                if let Some(pdf) = self.file_path(id.clone(), FileKind::Pdf) {
                    match run_recognized(Conv::PaperPdf(PathBuf::from(pdf), p.meta.doi.clone()), &say, recognized) {
                        Ok(r) => result = Some(r),
                        Err(e) => errors.push(e),
                    }
                }
            }
        }
        let Some(converted) = result else {
            errors.dedup();
            return Err(inv(if errors.is_empty() { "No open full text found for this paper.".to_string() } else { errors.join("\n") }));
        };
        Ok(converted)
    }
}

#[uniffi::export]
impl Library {
    /// Gives a paper its PDF (replacing any it had), then makes the reading view if it has none.
    /// Returns a note when the PDF went in but no reading view could be made.
    pub fn attach_pdf_file(&self, id: String, path: String, progress: Option<Arc<dyn ProgressListener>>) -> Result<Option<String>> {
        let say = Say(progress.clone());
        let data = std::fs::read(&path).map_err(|e| inv(format!("Couldn't read the file: {e}")))?;
        if !data.starts_with(b"%PDF") {
            return Err(inv("That isn't a readable PDF."));
        }
        say.say("Adding the PDF…");
        self.attach_file(id.clone(), FileKind::Pdf, data)?;
        if self.paper(id.clone()).map_or(false, |p| !p.has_epub) {
            say.say("Making the reading view…");
            if let Err(e) = self.make_reading_view(id, progress) {
                return Ok(Some(e.to_string()));
            }
        }
        Ok(None)
    }

    /// "Use this page's full text": the journal page the reader has open in the app (with their
    /// access), with the figure images it fetched, becomes the paper's reading view: added,
    /// attached, or replaced after backing up the current one (book.epub and its text) into
    /// `backups_dir`, but kept when a highlight wouldn't be found in the page's text. `dry_run`
    /// converts and checks but changes nothing. A page that isn't the full text (only the
    /// abstract, a sign-in page) is an error with the converter's message.
    pub fn use_page_full_text(
        &self,
        page: PageSubmission,
        backups_dir: String,
        dry_run: bool,
        progress: Option<Arc<dyn ProgressListener>>,
    ) -> Result<PageFullText> {
        let say = Say(progress);
        say.say("Making the reading view…");
        let s = say.clone();
        let opts = Options { log: Some(Box::new(move |m: &str| s.say(m))), offline: false, doi: None, work_type: None, ..Default::default() };
        let o = pagetext::use_page_full_text(self, &page, Path::new(&backups_dir), dry_run, &opts).map_err(inv)?;
        if !dry_run && matches!(o.kind, PageOutcomeKind::Attached | PageOutcomeKind::Replaced) {
            // the unpacked book of the reading view that was there (open_epub's cache)
            if let Some(id) = &o.paper_id {
                let dir = self.inner.lock().unwrap().cache.join("epub").join(id);
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        Ok(o.into())
    }
}

impl Library {
    /// A free PDF for a paper being added (`finish_add`), if it has none and an id to find it by.
    fn pdf_while_adding(&self, id: &str, say: &Say) {
        let Some(p) = self.paper(id.to_string()) else { return };
        if p.has_pdf || (p.meta.doi.is_empty() && p.meta.arxiv.is_empty() && p.meta.pmcid.is_empty()) {
            return;
        }
        say.say("Finding the PDF…");
        let _ = self.find_pdf(id.to_string());
    }
}
