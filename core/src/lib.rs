//! Lunta core: the shared library engine for the Mac and iPhone apps.
//!
//! The Swift apps own the UI and the PDF/JATS → EPUB conversion (PDFKit); this crate owns the
//! library: storage and sync layout, metadata lookup, annotations, full-text search and export.
//! `convert` (feature "convert") is a Rust port of that converter for non-Apple apps; `adder`
//! exports it to the Android app through UniFFI (add by DOI/link, make reading views). `drive`
//! (feature "drive") exports Google sign-in and the Syncer. Neither feature is in the Apple build.

uniffi::setup_scaffolding!();

mod tls;

/// What happened in the library since a day: added, read, highlighted, waiting (agents' digest).
pub mod activity;
#[cfg(feature = "convert")]
pub mod adder;
pub mod agent_changes;
pub mod agent_folders;
/// A PDF an agent attaches from a file on this computer, kept undoable in Agent Changes.
pub mod agent_pdf;
pub mod agent_safety;
pub mod agent_home;
pub mod agent_tools;
/// A paper's PDF, reading view and text as one set: adding a paper again fills in only what it lacks.
pub mod attachments;
/// Daily snapshots of the library's sync state, kept on this device, and Restore from one.
pub mod backup;
pub mod bibimport;
/// Checks against the published record: reference lists, retractions, published preprints.
pub mod checks;
/// Check Citations: does the cited paper plausibly say what the citing sentence says?
pub mod claims;
pub mod citeimport;
/// Export Comments…: a paper's highlights and notes as a document (Markdown, PDF) with their pages and lines.
pub mod comments;
/// Connected papers: cited by, references and similar papers (OpenAlex), and what a collection is missing.
pub mod citation_map;
pub mod cloud_model;
pub mod connected;
pub mod csl;
pub mod docsource;
/// Organize: papers grouped by what they are about, for tags and folders the user (or an agent, proposing) adds.
pub mod categorize;
#[cfg(feature = "convert")]
pub mod convert;
/// Without the converter (the Apple build): only its forgiving HTML parser and DOM, which the
/// web-page reader (`webarticle`) needs in every build.
#[cfg(not(feature = "convert"))]
#[allow(dead_code)]
pub(crate) mod convert {
    pub mod html;
    pub(crate) mod sanitize;
    pub mod xml;

    #[derive(Debug, thiserror::Error)]
    pub enum ConvertError {
        #[error("{0}")]
        Message(String),
    }
}
#[cfg(feature = "drive")]
pub mod drive;
pub mod epub;
/// Evidence tools for agents: sections, quotes, a manuscript's citations, citing sentences.
pub mod evidence;
pub mod explain;
pub mod export;
/// New for You on Windows, Linux and Android (the Apple apps' feed, same files).
pub mod foryou;
/// Figure marks: regions marked on a figure's image in the figure viewer.
pub mod figmark;
/// Find a paper by its figure: the reading views' figure and table captions, searched and listed.
pub mod figures;
pub mod highlight;
pub mod import;
/// Import from what was picked (folder, ZIP, export), for the desktop and Android apps.
#[cfg(feature = "pdf")]
pub mod import_source;
pub mod index;
pub mod journal;
/// Copying a library into another folder when it moves (the Apple apps' copy rules).
pub mod librarycopy;
/// Export Library…: the whole library as a folder (PDFs by folder, .bib, .ris, Markdown notes, a
/// lossless copy).
pub mod library_export;
pub mod links;
#[cfg(feature = "llm")]
pub mod llm;
pub mod metadata;
pub mod notesfolder;
pub mod model;
/// Outline from Highlights: a folder's (tag's, search's, selection's) highlights and notes as a
/// Markdown outline with citations.
pub mod outline;
/// Resolve Citations: placeholders typed while writing, and the papers they may mean.
pub mod placeholders;
pub mod proposals;
/// Quick Cite in any app (`[@key]`, `@key`, `\cite{key}`, "(Smith et al., 2021)") and the kept CSL-JSON file.
pub mod quickcite;
pub mod refcite;
pub mod review;
pub mod selected;
#[cfg(feature = "convert")]
pub mod pagetext;
/// Import Highlights from PDF: other apps' highlights and notes in a PDF, made Lunta highlights.
pub mod pdfmarks;
#[cfg(feature = "pdf")]
pub mod pdfmarks_read;
/// Sentences of a paragraph (the voice's pieces, Highlight Sentence while listening).
pub mod sentences;
pub mod store;
/// A summary of a whole paper, written by a language model and kept in the paper.
pub mod summary;
/// Check Statistics: reported p-values recomputed from their test statistics (as statcheck).
pub mod statcheck;
/// Tidy the Library: duplicates, missing details, tags and folders to suggest.
pub mod software;
pub mod tidy;
#[cfg(feature = "tts")]
pub mod tts;
/// Web pages and blog posts: the main text of a page, for its reading view.
pub mod webarticle;
/// Web pages and blog posts: their details (title, authors, date, site) from the page.
pub mod webmeta;
pub mod worktype;
/// Import from Zotero: its database (collections, notes, tags, PDFs and highlights), read from a copy.
pub mod zotero;

use model::*;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use store::{OpKind, State, Store};

struct Inner {
    store: Store,
    state: State,
    index: index::Index,
    cache: PathBuf,
    /// paper id -> (has PDF, has reading view); refreshed by reindex(), avoids disk checks per listing
    files: std::collections::HashMap<String, (bool, bool, bool)>,
    /// paper id -> index signature whose full text could not be read in this round of
    /// `index_fulltext` (not downloaded yet, unreadable): skipped until the round ends, then tried again
    ft_failed: std::collections::HashMap<String, String>,
    /// The search index is being brought up to date in the background (`Library::open`, a library
    /// that is new here or was replaced): searches meanwhile find only the papers done so far.
    index_behind: bool,
    /// While `index_behind`: papers indexed so far in this pass, of how many (`search_progress`).
    index_done: u32,
    index_total: u32,
}

/// How far the search index is in being brought up to date after opening (`Library::search_progress`).
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct SearchProgress {
    pub done: u32,
    pub total: u32,
}

/// Makes the search rows `open_index` left, a chunk per lock of the library, until every
/// paper's row is current and the rows of papers that are gone are removed. Stops if the
/// library is closed.
fn catch_up_index(lib: std::sync::Weak<Library>) {
    let stop = |g: &mut Inner, e: CoreError| {
        eprintln!("Lunta: search index: {e}");
        g.index_behind = false;
    };
    loop {
        // every paper not current yet; looked at again after each pass, for changes meanwhile
        let todo = {
            let Some(lib) = lib.upgrade() else { return };
            let mut g = lib.inner.lock().unwrap();
            match g.papers_to_index() {
                Ok(t) if t.is_empty() => {
                    let keep: BTreeSet<String> = g.state.papers.keys().cloned().collect();
                    if let Err(e) = g.index.remove_missing(&keep) {
                        eprintln!("Lunta: search index: {e}");
                    }
                    g.index_behind = false;
                    return;
                }
                Ok(t) => {
                    // a later pass (changes made meanwhile) counts on from the first
                    g.index_total = g.index_done + t.len() as u32;
                    t
                }
                Err(e) => return stop(&mut g, e),
            }
        };
        for chunk in todo.chunks(OPEN_INDEX_CHUNK) {
            let Some(lib) = lib.upgrade() else { return };
            let mut g = lib.inner.lock().unwrap();
            let done = g.index.begin_batch().and_then(|_| {
                for id in chunk {
                    // gone meanwhile: `remove_missing` at the end
                    if g.state.papers.contains_key(id) {
                        g.quick_index_paper(id)?;
                    }
                }
                Ok(())
            });
            let ended = g.index.end_batch(done.is_ok());
            if let Err(e) = done.and(ended) {
                return stop(&mut g, e);
            }
            g.index_done += chunk.len() as u32;
            drop(g);
            drop(lib);
            std::thread::yield_now();
        }
    }
}


/// At most this many papers' search rows are made before `Library::open` returns; more, and
/// the rest are made in the background.
const OPEN_INDEX_NOW: usize = 300;
/// Papers indexed per lock of the library in the background, so the apps aren't kept waiting.
const OPEN_INDEX_CHUNK: usize = 200;

/// Receives short progress lines ("Looking up 10.1038/…", "Making the reading view…") from long
/// operations; implemented by the app.
#[uniffi::export(with_foreign)]
pub trait ProgressListener: Send + Sync {
    fn on_progress(&self, message: String);
}

/// What a search result or reference gives the browser extension for a local library check.
#[derive(uniffi::Record, Clone, Debug)]
pub struct BrowserPaperQuery {
    pub doi: String,
    pub pmid: String,
    pub title: String,
}

/// A paper library rooted at a folder (local or in iCloud Drive).
#[derive(uniffi::Object)]
pub struct Library {
    inner: Mutex<Inner>,
    /// Papers whose add is going on in this process (`finish_add`): not started twice.
    finishing: Mutex<std::collections::HashSet<String>>,
    map_abstracts: citation_map::AbstractCache,
}

#[uniffi::export]
impl Library {
    /// `root`: the library folder (e.g. inside the iCloud container). `cache_dir`: device-local
    /// folder for the search index. `device_id`: stable, unique per device.
    #[uniffi::constructor]
    pub fn open(root: String, cache_dir: String, device_id: String) -> Result<Arc<Self>> {
        Self::open_with(root, cache_dir, device_id, false)
    }

    /// Picks up changes synced from other devices. Returns true if anything changed.
    pub fn refresh(&self) -> Result<bool> {
        {
            let mut g = self.inner.lock().unwrap();
            // `synced`: another device's ops read in with a change made here, not indexed yet
            if !g.store.needs_replay()? && !g.store.synced {
                return Ok(false);
            }
            let Inner { store, state, .. } = &mut *g;
            if !store.catch_up(state)? && !store.synced {
                return Ok(false);
            }
        }
        self.reindex_quick()?;
        Ok(true)
    }

    /// Indexes metadata and notes for new or changed papers without reading full texts (which
    /// may still be in iCloud). Full texts are added later by `index_fulltext`.
    pub fn reindex_quick(&self) -> Result<u32> {
        let mut g = self.inner.lock().unwrap();
        g.store.synced = false;
        if g.index_behind && g.store.unindexed.is_none() {
            // replayed while the index is caught up in the background: that finishes it (it
            // looks again at every paper before it stops); the file flags now
            let ids: Vec<String> = g.state.papers.keys().cloned().collect();
            g.files = ids.iter().map(|id| (id.clone(), g.store.files_of(id))).collect();
            g.store.unindexed = Some(BTreeSet::new());
            return Ok(0);
        }
        // only the papers ops changed since the index was last brought up to date (or that were
        // removed); all of them after a replay. Failing midway, the next call does them all.
        let changed = g.store.unindexed.take();
        let done = match changed {
            Some(changed) => g.quick_index_some(&changed),
            None => g.quick_index_all(),
        };
        if done.is_ok() {
            g.store.unindexed = Some(BTreeSet::new());
        }
        done
    }

    /// Whether the search index is still being brought up to date after opening (a library new
    /// on this device, or replaced): searches find only the papers done so far. The apps can say
    /// "Preparing search…" meanwhile.
    pub fn search_catching_up(&self) -> bool {
        self.inner.lock().unwrap().index_behind
    }

    /// While the search index is being brought up to date after opening (`search_catching_up`):
    /// how many papers are done, of how many, for "Preparing search… 1,200 of 4,641". None
    /// when search has every paper.
    pub fn search_progress(&self) -> Option<SearchProgress> {
        let g = self.inner.lock().unwrap();
        g.index_behind.then(|| SearchProgress { done: g.index_done.min(g.index_total), total: g.index_total })
    }

    /// `reindex_quick` at opening: the file flags of every paper, and the search rows if only a
    /// few are missing or out of date. True if more are: `catch_up_index` makes them in the
    /// background, so the library opens at once (issue #7: thousands of papers took minutes).
    fn open_index(&self) -> Result<bool> {
        let mut g = self.inner.lock().unwrap();
        let todo = g.papers_to_index()?;
        if todo.len() <= OPEN_INDEX_NOW {
            drop(g);
            self.reindex_quick()?;
            return Ok(false);
        }
        g.store.synced = false;
        let ids: Vec<String> = g.state.papers.keys().cloned().collect();
        g.files = ids.iter().map(|id| (id.clone(), g.store.files_of(id))).collect();
        // changes from here on are noted as usual (`reindex_quick` does them); the rest is ours
        g.store.unindexed = Some(BTreeSet::new());
        g.index_behind = true;
        g.index_done = 0;
        g.index_total = todo.len() as u32;
        Ok(true)
    }

    /// Adds full texts to the search index, at most `max` papers per call (reading a file may wait
    /// for iCloud to download it, so call this off the main thread, repeatedly). Returns how many
    /// papers it indexed; 0 means the index is complete.
    pub fn index_fulltext(&self, max: u32) -> Result<u32> {
        let todo: Vec<(String, PaperMeta, String, PathBuf, u64)> = {
            let g = self.inner.lock().unwrap();
            let mut v = vec![];
            for (id, p) in &g.state.papers {
                let notes = notes_text(&g.state, id);
                let path = g.store.file_path(id, FileKind::Fulltext);
                let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                if len == 0 {
                    continue;
                }
                let sig = index::signature(&p.meta, &notes, len);
                if g.ft_failed.get(id) == Some(&sig) {
                    continue;
                }
                if g.index.signature_of(id)?.as_deref() != Some(sig.as_str()) {
                    v.push((id.clone(), p.meta.clone(), notes, path, len));
                    if v.len() as u32 >= max {
                        break;
                    }
                }
            }
            v
        };
        let mut n = 0;
        for (id, meta, notes, path, len) in todo {
            let sig = index::signature(&meta, &notes, len);
            // read without holding the lock: this may block while iCloud downloads the file
            let read = std::fs::read_to_string(&path);
            let mut g = self.inner.lock().unwrap();
            match read {
                Ok(text) => {
                    g.index.upsert(&id, &meta, &notes, &text, &sig)?;
                    g.ft_failed.remove(&id);
                    n += 1;
                }
                // not recorded as indexed (it would never be read again until the file changed);
                // the paper keeps the row it had (metadata and notes at least)
                Err(_) => {
                    g.ft_failed.insert(id, sig);
                }
            }
        }
        if n == 0 {
            // the round is over (0 ends the callers' loops): what failed in it is tried again in the next
            self.inner.lock().unwrap().ft_failed.clear();
        }
        Ok(n)
    }

    /// Updates search-index rows whose metadata, notes or full text changed (incremental).
    pub fn reindex(&self) -> Result<u32> {
        let mut g = self.inner.lock().unwrap();
        g.store.synced = false;
        g.store.unindexed = None;
        let ids: Vec<String> = g.state.papers.keys().cloned().collect();
        let mut n = 0;
        for id in &ids {
            if g.index_paper(id)? {
                n += 1;
            }
        }
        let files = ids
            .iter()
            .map(|id| (id.clone(), g.store.files_of(id)))
            .collect();
        g.files = files;
        let keep: BTreeSet<String> = ids.into_iter().collect();
        g.index.remove_missing(&keep)?;
        g.store.unindexed = Some(BTreeSet::new());
        Ok(n)
    }

    // ---- papers ----

    /// The papers in a list, without their abstracts: each entry's `meta.abstract_text` is
    /// empty and `meta.abstract_left_out` set (abstracts are most of a large library's list, so
    /// leaving them out keeps it small to send to the apps). `paper` gives a paper whole, with
    /// its abstract: use it to show, export, send to AI or edit one. A list entry's meta saved
    /// back as it is keeps the abstract (`PaperMeta::abstract_left_out`).
    pub fn papers(&self, filter: PaperFilter, sort: SortKey) -> Vec<Paper> {
        self.full_papers(filter, sort)
            .into_iter()
            .map(|p| Paper { meta: p.meta.without_abstract(), ..p })
            .collect()
    }

    /// A paper by its id; also a software version kept with a paper, by its own id
    /// (`<paper>~sw-<entry>`, see `software`), as a citable work.
    pub fn paper(&self, id: String) -> Option<Paper> {
        let g = self.inner.lock().unwrap();
        if g.state.papers.contains_key(&id) {
            return Some(paper_of(&g, &id));
        }
        software::citable(&g, &id)
    }

    pub fn find_by_doi(&self, doi: String) -> Option<Paper> {
        self.doi_match(&doi, false)
    }

    /// The paper with this DOI that a paper being added with it would join (its files go to it,
    /// or it is opened instead): `find_by_doi`, but never a protected paper (kept away from AI,
    /// or added without online lookups), which is never merged with anything automatically.
    pub fn find_by_doi_to_add(&self, doi: String) -> Option<Paper> {
        self.doi_match(&doi, true)
    }

    /// The web page or blog post in the library at this address (http or https, "www.", a
    /// trailing slash and tracking parameters aside).
    pub fn find_by_url(&self, url: String) -> Option<Paper> {
        self.url_match(&url, false)
    }

    /// Adds a paper (or, if one with the same DOI exists, gives it those of the new files it
    /// lacks, `attachments::fill_files`: a PDF or reading view it has stays; a web page: one at
    /// the same address).
    pub fn add_paper(&self, meta: PaperMeta, pdf: Option<Vec<u8>>, epub: Option<Vec<u8>>, fulltext: Option<String>) -> Result<Paper> {
        // an agent adding a paper kept away from AI again (by its DOI, PubMed ID, PMCID, arXiv id
        // or address) is told only that it is there
        if self.kept_from_ai_has(&meta) {
            return Err(already_in_library());
        }
        // a paper the library keeps away from AI or from online lookups is never added again as a
        // plain copy (which agents could read and lookups would fill in): skipped, and said
        if self.protected_twin(&meta) {
            return Err(already_protected());
        }
        // a preprint server by its own name ("bioRxiv (Cold Spring Harbor Laboratory)" from a feed kept
        // from before the core named it so)
        let meta = PaperMeta { journal: journal::server_name(&meta.journal), ..meta };
        // (never a protected paper: see `find_by_doi_to_add`)
        let existing = self.doi_match(&meta.doi, true).map(|p| p.id).or_else(|| self.find_by_other_id(&meta, None)).or_else(|| {
            if meta.doi.is_empty() && worktype::is_web(&meta.work_type) { self.url_match(&meta.url, true).map(|p| p.id) } else { None }
        });
        let id = existing.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        {
            let mut g = self.inner.lock().unwrap();
            // a paper already in the library keeps the PDF and reading view it has, and gets only
            // the files it lacks, as a set (attachments::fill_files; Replace PDF changes a PDF)
            attachments::fill_files(&g.store, &id, existing.is_some(), pdf.as_deref(), epub.as_deref(), fulltext.as_deref())?;
            if existing.is_some() {
                // keep the richer metadata
                let old = g.state.papers[&id].meta.clone();
                let mut m = old.clone();
                merge_meta(&mut m, &meta);
                g.write(OpKind::SetMeta { paper: id.clone(), meta: m })?;
            } else {
                // the key is fixed right away, unless the details are too thin for a good one
                // (no author or year yet): then when they are filled in, or the key is first used
                let complete = has_key_details(&meta);
                g.write(OpKind::AddPaper { paper: id.clone(), meta })?;
                if complete {
                    g.fix_keys(&[id.clone()])?;
                }
            }
        }
        self.reindex()?;
        Ok(self.paper(id.clone()).ok_or(CoreError::NotFound(id))?)
    }

    /// The paper with the same arXiv id, or (when one of the two has no DOI) the same PubMed ID
    /// or PMCID: the same paper added before by another of its ids (an arXiv paper added with the
    /// journal's DOI arXiv gave, before Lunta kept arXiv's own; a paper added by its PMID without
    /// a DOI, then by its DOI). Never a protected paper: this finds the paper to merge into.
    fn find_by_other_id(&self, meta: &PaperMeta, except: Option<String>) -> Option<String> {
        let g = self.inner.lock().unwrap();
        let low = |s: &str| s.trim().to_lowercase();
        let arxiv = low(&meta.arxiv);
        let (pmid, pmcid) = (low(&meta.pmid), low(&meta.pmcid));
        let same = |p: &PaperMeta| {
            (!arxiv.is_empty() && low(&p.arxiv) == arxiv)
                || ((meta.doi.is_empty() || p.doi.is_empty()) && ((!pmid.is_empty() && low(&p.pmid) == pmid) || (!pmcid.is_empty() && low(&p.pmcid) == pmcid)))
        };
        g.state.papers.iter().find(|(id, p)| except.as_deref() != Some(id.as_str()) && !p.protected() && same(&p.meta)).map(|(id, _)| id.clone())
    }

    /// The paper in the library that an input names (its DOI, PubMed ID, PMCID or arXiv id, as
    /// `metadata::placeholder` reads them), without asking anyone: Add opens it instead of adding
    /// it again.
    pub fn find_by_input(&self, input: String) -> Option<Paper> {
        let m = metadata::placeholder(&input)?;
        self.doi_match(&m.doi, true).or_else(|| self.find_by_other_id(&m, None).and_then(|id| self.paper(id)))
    }

    /// The extension's /lookup. Scan the library once for the whole page, without cloning
    /// every paper and sending it across UniFFI for each title. As for /status, prefer an
    /// identifier, then an exact normalised title (newest first), never a protected paper.
    pub fn lookup_browser_papers(&self, items: Vec<BrowserPaperQuery>) -> Vec<Option<Paper>> {
        use std::collections::HashMap;
        let norm = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let mut dois = HashMap::new();
        let mut pmids = HashMap::new();
        let mut titles = HashMap::new();
        let by_doi = items.iter().any(|q| !q.doi.is_empty());
        let by_title = items.iter().any(|q| q.title.chars().count() > 12);
        let g = self.inner.lock().unwrap();
        for (id, p) in &g.state.papers {
            if p.protected() { continue; }
            if by_doi && !p.meta.doi.is_empty() {
                let key = metadata::normalize_doi(&p.meta.doi);
                if !key.is_empty() { dois.entry(key).or_insert(id); }
            }
            if !p.meta.pmid.trim().is_empty() {
                pmids.entry(p.meta.pmid.trim()).or_insert(id);
            }
            if by_title {
                let key = norm(&p.meta.title);
                if !key.is_empty() {
                    let entry = titles.entry(key).or_insert((p.date_added(), id));
                    if p.date_added() > entry.0 { *entry = (p.date_added(), id); }
                }
            }
        }
        items.iter().map(|q| {
            let id = dois.get(&metadata::normalize_doi(&q.doi)).or_else(|| pmids.get(q.pmid.trim())).copied()
                .or_else(|| if q.title.chars().count() > 12 { titles.get(&norm(&q.title)).map(|(_, id)| *id) } else { None });
            id.map(|id| paper_of(&g, id))
        }).collect()
    }

    /// Adding a paper without waiting for the network: it is in the library at once with what is
    /// known (the identifier in `input`, with the input as its title; `known`, a search result's
    /// or a feed's details, over that), to be opened while its details, PDF and reading view
    /// come (`fill_in`, then the files; `finish_add` does it all). A web page is put in by its
    /// address (titled by its site and path until the page is read), a title as typed (its paper
    /// found by it). A paper already in the library by one of these ids, or a page by its
    /// address, is given instead (`existing`). It is marked as being added by this device
    /// (`pending_add`), so the add goes on if the app is closed before it is done
    /// (`adds_to_resume`). None only for an empty input.
    pub fn start_add(&self, input: String, known: Option<PaperMeta>) -> Result<Option<AddStart>> {
        if metadata::placeholder(&input).is_some_and(|m| self.kept_from_ai_has(&m)) || known.as_ref().is_some_and(|m| self.kept_from_ai_has(m)) {
            return Err(already_in_library());
        }
        let input = input.trim().to_string();
        let known = known.filter(|k| !k.title.trim().is_empty() || !k.doi.trim().is_empty());
        let web = known.is_none() && webmeta::is_web_link(&input);
        let mut meta = match (metadata::placeholder(&input), &known) {
            (Some(m), _) => m,
            (None, Some(_)) => PaperMeta::default(),
            (None, None) if input.is_empty() => return Ok(None),
            (None, None) if web => PaperMeta { title: web_placeholder_title(&input), url: input.clone(), work_type: "webpage".into(), ..Default::default() },
            (None, None) => PaperMeta { title: input.clone(), ..Default::default() },
        };
        if let Some(k) = &known {
            // a search result's title over the input as typed
            if !k.title.trim().is_empty() {
                meta.title.clear();
            }
            merge_meta(&mut meta, k);
        }
        if meta.title.trim().is_empty() {
            meta.title = input.clone();
        }
        let found = if web {
            self.url_match(&input, true)
        } else {
            self.doi_match(&meta.doi, true).or_else(|| self.find_by_other_id(&meta, None).and_then(|id| self.paper(id)))
        };
        if let Some(paper) = found {
            return Ok(Some(AddStart { paper, existing: true }));
        }
        let paper = self.add_paper(meta, None, None, None)?;
        self.set_adding(paper.id.clone(), input)?;
        Ok(Some(AddStart { paper, existing: false }))
    }

    /// Marks a paper as being added by this device, from now (`start_add`; Retry and an add taken
    /// up again write it anew): by `input`, with no problem.
    pub fn set_adding(&self, id: String, input: String) -> Result<()> {
        if self.paper(id.clone()).is_none() {
            return Err(CoreError::NotFound(id));
        }
        self.op(OpKind::SetAdding { paper: id, adding: Some(PendingAdd { input: input.trim().to_string(), ..Default::default() }) })
    }

    /// An add is over: done (`problem` None: the mark goes), or its details couldn't be found
    /// (`problem`: kept with the mark, for Retry, also after the app is opened again). Nothing is
    /// written for a paper that isn't marked and has no problem, or that is gone.
    pub fn add_done(&self, id: String, problem: Option<String>) -> Result<()> {
        let Some(now) = self.pending_add(id.clone()).map(Some).or_else(|| self.paper(id.clone()).map(|_| None)) else { return Ok(()) };
        let problem = problem.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        match (now, problem) {
            (None, None) => Ok(()),
            (Some(_), None) => self.op(OpKind::SetAdding { paper: id, adding: None }),
            (now, Some(p)) => {
                let input = now.map(|n| n.input).unwrap_or_default();
                self.op(OpKind::SetAdding { paper: id, adding: Some(PendingAdd { input, problem: p, ..Default::default() }) })
            }
        }
    }

    /// The paper's add, if it is being added (on this device or another) or its details couldn't
    /// be found (`problem`).
    pub fn pending_add(&self, id: String) -> Option<PendingAdd> {
        self.inner.lock().unwrap().state.papers.get(&id).and_then(|p| p.adding.clone())
    }

    /// Papers whose details couldn't be found when they were added, and why: their rows and
    /// pages say so, with Retry.
    pub fn add_problems(&self) -> std::collections::HashMap<String, String> {
        let g = self.inner.lock().unwrap();
        g.state.papers.iter().filter_map(|(id, p)| p.adding.as_ref().filter(|a| !a.problem.is_empty()).map(|a| (id.clone(), a.problem.clone()))).collect()
    }

    /// Adds cut short (the app closed while a paper's details, PDF or reading view were on their
    /// way) to go on with here, now (at launch): this device's own, and another device's that
    /// it hasn't touched for `ADD_STALE_MS` (it was closed too, or gone; this device takes it
    /// over, so the other doesn't take it up again too). Not those going on in this process, nor
    /// those whose details weren't found (they wait for Retry).
    pub fn adds_to_resume(&self) -> Vec<AddToResume> {
        let now = model::now_ms();
        let (me, pending): (String, Vec<(String, PendingAdd)>) = {
            let g = self.inner.lock().unwrap();
            (g.store.device.clone(), g.state.papers.iter().filter_map(|(id, p)| p.adding.clone().map(|a| (id.clone(), a))).collect())
        };
        let busy = self.finishing.lock().unwrap().clone();
        let mut out = vec![];
        for (id, a) in pending {
            if !a.problem.is_empty() || busy.contains(&id) || a.input.is_empty() {
                continue;
            }
            if a.device != me {
                if now - a.since < ADD_STALE_MS {
                    continue;
                }
                if self.set_adding(id.clone(), a.input.clone()).is_err() {
                    continue;
                }
            }
            out.push(AddToResume { paper_id: id, input: a.input });
        }
        out
    }

    /// The details looked up for a paper `start_add` put in: they replace what it had (the input
    /// as its title, a search result's details), which fills in what they lack. When they show
    /// the paper was in the library already (added before by another of its ids: its DOI found
    /// for a PubMed ID), that one gets them, with the new one's Must Read, star, tags and
    /// folders, and the new one goes. Returns the id the paper has now.
    ///
    /// A paper added without online lookups gets no details looked up (an error says so), and a
    /// protected one (kept away from AI too) is never joined with another, nor another with it.
    pub fn fill_in(&self, id: String, meta: PaperMeta) -> Result<String> {
        let old = self.paper(id.clone()).ok_or_else(|| CoreError::NotFound(id.clone()))?;
        if old.no_lookups {
            return Err(no_lookups_error());
        }
        let protected = old.keep_from_ai;
        let mut m = PaperMeta { journal: journal::server_name(&meta.journal), ..meta };
        if m.title.trim().is_empty() {
            m.title = old.meta.title.clone();
        }
        merge_meta(&mut m, &old.meta);
        let want = metadata::normalize_doi(&m.doi);
        let other = {
            let g = self.inner.lock().unwrap();
            (!want.is_empty() && !protected)
                .then(|| {
                    g.state.papers.iter().find(|(pid, p)| **pid != id && !p.protected() && metadata::normalize_doi(&p.meta.doi) == want).map(|(pid, _)| pid.clone())
                })
                .flatten()
        }
        .or_else(|| if protected { None } else { self.find_by_other_id(&m, Some(id.clone())) });
        if let Some(other) = other {
            return self.join_into(&old, other, &m);
        }
        {
            let mut g = self.inner.lock().unwrap();
            let complete = has_key_details(&m);
            g.write(OpKind::SetMeta { paper: id.clone(), meta: m })?;
            if complete {
                g.fix_keys(&[id.clone()])?;
            }
        }
        self.reindex()?;
        Ok(id)
    }

    pub fn attach_file(&self, id: String, kind: FileKind, data: Vec<u8>) -> Result<()> {
        {
            let g = self.inner.lock().unwrap();
            if !g.state.papers.contains_key(&id) {
                return Err(CoreError::NotFound(id));
            }
            g.store.write_file(&id, kind, &data)?;
        }
        self.reindex()?;
        Ok(())
    }

    /// Gives a paper `data` as its PDF only if it has none (on this device or in the cloud): a
    /// PDF it has is kept, so adding a paper again doesn't swap the file its highlights were made
    /// in (Replace PDF is for that). True if the PDF was given.
    #[cfg_attr(not(feature = "convert"), allow(dead_code))]
    pub(crate) fn attach_pdf_if_missing(&self, id: String, data: Vec<u8>) -> Result<bool> {
        if self.inner.lock().unwrap().store.has_file(&id, FileKind::Pdf) {
            return Ok(false);
        }
        self.attach_file(id, FileKind::Pdf, data)?;
        Ok(true)
    }

    /// Paper files that are in the library's cloud folder but not on this device: a Google Drive
    /// library synced on demand (an iPhone's, `LibrarySync::remote_paper_files`). Library-relative
    /// paths ("papers/<id>/paper.pdf"); replaces the previous set. They count as present, like
    /// iCloud's placeholders: `has_pdf`/`has_epub` are true and `file_status` says `InCloud`, so
    /// nothing offers to find or remake them. Returns true if any paper's PDF / reading view /
    /// narration flags changed (reload the list).
    pub fn set_remote_files(&self, paths: Vec<String>) -> bool {
        let mut g = self.inner.lock().unwrap();
        g.store.remote = paths.into_iter().filter(|p| store::is_paper_file_path(p)).collect();
        let ids: Vec<String> = g.state.papers.keys().cloned().collect();
        let files: std::collections::HashMap<String, (bool, bool, bool)> = ids
            .iter()
            .map(|id| (id.clone(), g.store.files_of(id)))
            .collect();
        let changed = files != g.files;
        g.files = files;
        changed
    }

    /// Where a paper's file is: on this device, only in the cloud (iCloud, or the Google Drive
    /// folder of a library synced on demand; not downloaded yet), or nowhere.
    pub fn file_status(&self, id: String, kind: FileKind) -> FileStatus {
        let g = self.inner.lock().unwrap();
        if g.store.local_file(&id, kind).is_some() {
            FileStatus::Local
        } else if g.store.has_file(&id, kind) {
            FileStatus::InCloud
        } else {
            FileStatus::Missing
        }
    }

    /// Absolute path the file has (or will have once downloaded) — for asking iCloud to download it.
    pub fn expected_file_path(&self, id: String, kind: FileKind) -> String {
        self.inner.lock().unwrap().store.file_path(&id, kind).to_string_lossy().to_string()
    }

    /// Absolute path of a paper's file, if it is on this device.
    pub fn file_path(&self, id: String, kind: FileKind) -> Option<String> {
        let g = self.inner.lock().unwrap();
        g.store.local_file(&id, kind).map(|p| p.to_string_lossy().to_string())
    }

    pub fn update_meta(&self, id: String, meta: PaperMeta) -> Result<()> {
        self.op(OpKind::SetMeta { paper: id.clone(), meta })?;
        self.reindex_paper(&id)
    }

    /// Sets when the paper was added (Unix ms), as the library shows and sorts it
    /// (`OpKind::SetAdded`): the date added in another reference manager, say.
    pub fn set_date_added(&self, id: String, added: i64) -> Result<()> {
        if self.paper(id.clone()).is_none() {
            return Err(CoreError::NotFound(id));
        }
        if added < 0 {
            return Err(CoreError::Invalid("a date added before 1970".into()));
        }
        self.op(OpKind::SetAdded { paper: id, added })
    }

    /// Marks a paper read or unread. Marking it read takes it off the Must Read list.
    pub fn set_read(&self, id: String, read: bool) -> Result<()> {
        if read && self.paper(id.clone()).is_some_and(|p| p.must_read) {
            self.op(OpKind::SetMustRead { paper: id.clone(), must_read: false })?;
        }
        self.op(OpKind::SetRead { paper: id, read })
    }

    /// Puts a paper on the Must Read list (marking it unread) or takes it off.
    pub fn set_must_read(&self, id: String, must_read: bool) -> Result<()> {
        if must_read && self.paper(id.clone()).is_some_and(|p| p.read) {
            self.op(OpKind::SetRead { paper: id.clone(), read: false })?;
        }
        self.op(OpKind::SetMustRead { paper: id, must_read })
    }

    /// Marks a paper read on opening it: unlike `set_read`, it stays on the Must Read list.
    pub fn mark_opened(&self, id: String) -> Result<()> {
        match self.paper(id.clone()) {
            Some(p) if !p.read => self.op(OpKind::SetRead { paper: id, read: true }),
            _ => Ok(()),
        }
    }

    pub fn set_starred(&self, id: String, starred: bool) -> Result<()> {
        self.op(OpKind::SetStarred { paper: id, starred })
    }

    /// Keep Away from AI, on every device: agents (lunta-mcp) no longer see the paper at all (nor
    /// add it again), and no model is given any of it, on the device or online (the prompts the
    /// core builds refuse or leave it out; `kept_from_ai_message` says why). For confidential
    /// papers, such as manuscripts under review. Nothing happens for a paper not in
    /// the library or already so.
    pub fn set_keep_from_ai(&self, id: String, keep: bool) -> Result<()> {
        match self.paper(id.clone()) {
            Some(p) if p.keep_from_ai != keep => self.op(OpKind::SetKeepFromAi { paper: id, keep }),
            _ => Ok(()),
        }
    }

    /// Adds a paper protected from the first record on (Add Without Online Lookups; one
    /// `OpKind::AddProtectedPaper`): always a new paper, never joined with one already in the
    /// library (nor, later, another with it), with Keep Away from AI (`keep_from_ai`) and no
    /// online lookups (`no_lookups`: no update checks, recommendations, PDF searches, Connected
    /// Papers or detail lookups for it) as they are given. Nothing here goes online. Its
    /// citation key comes from its id until one is set (`store::protected_key`). Versions before
    /// 1.4.4 don't show it at all (they skip the record).
    pub fn add_protected_paper(
        &self,
        meta: PaperMeta,
        pdf: Option<Vec<u8>>,
        epub: Option<Vec<u8>>,
        fulltext: Option<String>,
        keep_from_ai: bool,
        no_lookups: bool,
    ) -> Result<Paper> {
        let meta = PaperMeta { journal: journal::server_name(&meta.journal), ..meta };
        let id = uuid::Uuid::new_v4().to_string();
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(d) = &pdf {
                g.store.write_file(&id, FileKind::Pdf, d)?;
            }
            if let Some(d) = &epub {
                g.store.write_file(&id, FileKind::Epub, d)?;
            }
            if let Some(t) = &fulltext {
                g.store.write_file(&id, FileKind::Fulltext, t.as_bytes())?;
            }
            g.write(OpKind::AddProtectedPaper { paper: id.clone(), meta, keep_from_ai, no_lookups })?;
        }
        self.reindex()?;
        self.paper(id.clone()).ok_or(CoreError::NotFound(id))
    }

    /// The ids of the papers kept away from AI (for leaving them out of Spotlight, widgets and the like).
    pub fn kept_from_ai(&self) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        g.state.papers.iter().filter(|(_, p)| p.keep_from_ai).map(|(id, _)| id.clone()).collect()
    }

    /// Moves a paper to Recently Deleted, on every device: it leaves every list, count, search,
    /// folder and smart folder, and citing, but its files stay in its folder and its highlights,
    /// notes, tags and folders in the logs, so `restore_paper` brings it back as it was. It stays
    /// until `delete_paper_now` deletes it for good (the apps don't call `purge_trash`).
    /// (Versions before Recently Deleted still show it.) Nothing happens for a paper already
    /// there or not in the library.
    pub fn delete_paper(&self, id: String) -> Result<()> {
        if !self.inner.lock().unwrap().state.papers.contains_key(&id) {
            return Ok(());
        }
        self.op(OpKind::SetTrashed { paper: id, trashed: true })?;
        self.reindex_quick()?;
        Ok(())
    }

    /// Recently Deleted: the papers moved there and not yet deleted for good, the latest first.
    pub fn trashed_papers(&self) -> Vec<TrashedPaper> {
        let g = self.inner.lock().unwrap();
        let mut v: Vec<TrashedPaper> = g
            .state
            .trashed
            .iter()
            .map(|(id, t)| {
                let files = g.store.files_of(id);
                TrashedPaper {
                    paper: paper_from(&g, id, &t.paper, files, t.annotations.len() as u32),
                    trashed_at: t.at,
                    purge_at: t.at + TRASH_MS,
                }
            })
            .collect();
        v.sort_by(|a, b| (b.trashed_at, &b.paper.id).cmp(&(a.trashed_at, &a.paper.id)));
        v
    }

    /// Brings a paper back from Recently Deleted on every device, with its files, highlights and
    /// notes, tags and folders (folders deleted meanwhile aside). If another paper has taken its
    /// citation key meanwhile, it gets a free one (the other keeps its key). Returns the paper;
    /// one in the library already is returned as it is. NotFound when it is in neither (deleted
    /// for good).
    pub fn restore_paper(&self, id: String) -> Result<Paper> {
        let (in_trash, new_key) = {
            let g = self.inner.lock().unwrap();
            match g.state.trashed.get(&id).map(|t| t.paper.key_claim.as_ref().map(|c| c.0.clone()).unwrap_or_default()) {
                None => (false, None),
                // its own key, taken by another paper while it was away
                Some(k) if !k.is_empty() && g.state.cite_keys.values().any(|o| o.eq_ignore_ascii_case(&k)) => {
                    let taken: std::collections::HashSet<String> = g.state.cite_keys.values().map(|k| k.to_lowercase()).collect();
                    (true, Some(export::unique_key(&k, &taken)))
                }
                Some(_) => (true, None),
            }
        };
        if !in_trash {
            return self.paper(id.clone()).ok_or(CoreError::NotFound(id));
        }
        if let Some(key) = new_key {
            self.op(OpKind::SetCiteKey { paper: id.clone(), key })?;
        }
        self.op(OpKind::SetTrashed { paper: id.clone(), trashed: false })?;
        self.reindex()?;
        self.paper(id.clone()).ok_or(CoreError::NotFound(id))
    }

    /// Deletes a paper for good on every device, its files too: Recently Deleted's Delete Now
    /// (any paper: one still in the library as well). Not undoable; the apps ask first. A paper
    /// in Recently Deleted is deleted only as it was moved there (`OpKind::DeletePaper`'s
    /// `trashed_at`): if it was put back on another device meanwhile, it stays, files and all,
    /// and an error says so (it is back in the library), here now if that device's log has
    /// arrived, or on every device once it does.
    pub fn delete_paper_now(&self, id: String) -> Result<()> {
        let trashed_at = self.inner.lock().unwrap().state.trashed.get(&id).map(|t| t.at);
        self.delete_for_good_from(&id, trashed_at)
    }

    /// Deletes for good the papers that have been in Recently Deleted for `TRASH_DAYS` days or
    /// more at `now` (Unix ms; the apps pass the current time, after `refresh`). Reads every
    /// device's log first, and checks each paper again just before deleting it, so a paper put
    /// back on another device (and synced here) is never deleted. Does nothing while a log is
    /// still an iCloud placeholder or a log has damaged records (either could hide a paper put
    /// back). Returns the ids deleted; calling it again deletes nothing more.
    ///
    /// The apps don't call it (1.4.4): a device that hadn't yet synced a paper put back on another
    /// would still delete it, and deleting is final. It waits for trash generations, so a put-back
    /// wins whatever order the two arrive in.
    pub fn purge_trash(&self, now: i64) -> Result<Vec<String>> {
        let mut done = vec![];
        {
            let mut g = self.inner.lock().unwrap();
            g.state = g.store.replay()?;
            let ops_dir = g.store.root.join("ops");
            let unread_log = g.store.placeholders().iter().any(|p| std::path::Path::new(p).parent() == Some(ops_dir.as_path()));
            if unread_log || !g.store.problems.is_empty() {
                drop(g);
                self.reindex_quick()?;
                return Ok(done);
            }
            let due: Vec<String> = g.state.trashed.iter().filter(|(_, t)| now - t.at >= TRASH_MS).map(|(id, _)| id.clone()).collect();
            for id in due {
                // each write reads the logs again: what was synced meanwhile counts
                if !g.state.trashed.get(&id).is_some_and(|t| now - t.at >= TRASH_MS) {
                    continue;
                }
                let at = g.state.trashed.get(&id).map(|t| t.at);
                g.write(OpKind::DeletePaper { paper: id.clone(), trashed_at: at })?;
                if g.state.deleted.contains(&id) {
                    g.remove_paper_files(&id);
                    done.push(id);
                }
            }
        }
        self.reindex_quick()?;
        Ok(done)
    }

    // ---- tags & collections ----

    pub fn tags(&self) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        let all: BTreeSet<String> = g.state.papers.values().flat_map(|p| p.tags.iter().cloned()).collect();
        all.into_iter().collect()
    }

    pub fn set_tag(&self, id: String, tag: String, present: bool) -> Result<()> {
        let tag = tag.trim().to_string();
        if tag.is_empty() {
            return Err(CoreError::Invalid("empty tag".into()));
        }
        self.op(OpKind::Tag { paper: id, tag, present })
    }

    /// Ask an app to remake a reading view. Repeating a pending request leaves it alone.
    pub fn request_reading_view_remake(&self, id: String, reason: String) -> Result<String> {
        let mut g = self.inner.lock().unwrap();
        let p = g.state.papers.get(&id).filter(|p| !p.keep_from_ai).ok_or_else(|| CoreError::NotFound(id.clone()))?;
        if !g.store.has_file(&id, FileKind::Pdf) {
            return Err(CoreError::Invalid("This paper has no PDF.".into()));
        }
        if let Some(request) = &p.reading_view_remake {
            return Ok(request.clone());
        }
        let request = uuid::Uuid::new_v4().to_string();
        g.write(OpKind::SetReadingViewRemake { paper: id, request: request.clone(), reason: Some(reason) })?;
        Ok(request)
    }

    /// Paper id to request id, across the library regardless of the app's current filter.
    pub fn pending_reading_view_remakes(&self) -> std::collections::HashMap<String, String> {
        let g = self.inner.lock().unwrap();
        g.state.papers.iter().filter(|(_, p)| !p.keep_from_ai)
            .filter_map(|(id, p)| p.reading_view_remake.clone().map(|request| (id.clone(), request))).collect()
    }

    /// The app has converted the paper. Check again before replacing files in case
    /// the request was cancelled or another device finished while it was working.
    pub fn save_requested_reading_view(&self, id: String, request: String, epub: Vec<u8>, fulltext: String) -> Result<()> {
        self.refresh()?;
        let mut g = self.inner.lock().unwrap();
        let pending = g.state.papers.get(&id).filter(|p| !p.keep_from_ai).and_then(|p| p.reading_view_remake.as_ref());
        if pending != Some(&request) {
            return Err(CoreError::Invalid("This reading view request is no longer pending.".into()));
        }
        if epub.is_empty() || !g.store.has_file(&id, FileKind::Pdf) {
            return Err(CoreError::Invalid("Missing PDF or reading view.".into()));
        }
        g.store.write_file(&id, FileKind::Epub, &epub)?;
        g.store.write_file(&id, FileKind::Fulltext, fulltext.as_bytes())?;
        // Both caches normally detect a change by file size. The replacement can
        // be exactly as long as the original.
        let _ = std::fs::remove_dir_all(g.cache.join("epub").join(&id));
        g.files.entry(id.clone()).or_default().1 = true;
        let meta = g.state.papers[&id].meta.clone();
        let notes = notes_text(&g.state, &id);
        let sig = index::signature(&meta, &notes, fulltext.len() as u64);
        g.index.upsert(&id, &meta, &notes, &fulltext, &sig)?;
        g.write(OpKind::SetReadingViewRemake { paper: id, request, reason: None })
    }

    pub fn collections(&self) -> Vec<PaperCollection> {
        let g = self.inner.lock().unwrap();
        let mut v: Vec<PaperCollection> = g
            .state
            .collections
            .iter()
            .map(|(id, (name, parent))| PaperCollection {
                id: id.clone(),
                name: name.clone(),
                parent: parent.clone(),
                paper_count: g.state.papers.values().filter(|p| p.collections.contains(id)).count() as u32,
            })
            .collect();
        v.sort_by_key(|c| c.name.to_lowercase());
        v
    }

    pub fn create_collection(&self, name: String, parent: Option<String>) -> Result<PaperCollection> {
        let id = uuid::Uuid::new_v4().to_string();
        let mut g = self.inner.lock().unwrap();
        g.state.check_parent(&id, parent.as_deref())?;
        g.write(OpKind::CollectionUpsert { id: id.clone(), name: name.clone(), parent: parent.clone() })?;
        Ok(PaperCollection { id, name, parent, paper_count: 0 })
    }

    pub fn rename_collection(&self, id: String, name: String) -> Result<()> {
        let mut g = self.inner.lock().unwrap();
        let parent = g.state.collections.get(&id).ok_or(CoreError::NotFound(id.clone()))?.1.clone();
        g.write(OpKind::CollectionUpsert { id, name, parent })
    }

    /// Moves a collection under another one (None = top level). Refuses to move it into itself
    /// or one of its own subcollections.
    pub fn move_collection(&self, id: String, parent: Option<String>) -> Result<()> {
        let mut g = self.inner.lock().unwrap();
        let name = g.state.collections.get(&id).ok_or(CoreError::NotFound(id.clone()))?.0.clone();
        g.state.check_parent(&id, parent.as_deref())?;
        g.write(OpKind::CollectionUpsert { id, name, parent })
    }

    pub fn delete_collection(&self, id: String) -> Result<()> {
        self.op(OpKind::CollectionDelete { id })
    }

    pub fn set_membership(&self, collection: String, paper: String, present: bool) -> Result<()> {
        self.op(OpKind::Member { collection, paper, present })
    }

    // ---- annotations ----

    pub fn annotations(&self, paper: String) -> Vec<Annotation> {
        let g = self.inner.lock().unwrap();
        let mut v: Vec<Annotation> = g.state.annotations.get(&paper).map(|m| m.values().cloned().collect()).unwrap_or_default();
        v.sort_by(|a, b| (&a.location, a.created).cmp(&(&b.location, b.created)));
        v
    }

    /// The abstracts of these papers (id → abstract; papers without one, or not in the library,
    /// left out), in one call: the list (`papers`) leaves abstracts out, and an app wanting a
    /// few hundred of them (a widget's blurbs, ranking by similarity) needn't ask paper by paper.
    pub fn abstracts(&self, ids: Vec<String>) -> std::collections::HashMap<String, String> {
        let g = self.inner.lock().unwrap();
        ids.into_iter()
            .filter_map(|id| {
                let a = &g.state.papers.get(&id)?.meta.abstract_text;
                (!a.is_empty()).then(|| (id, a.clone()))
            })
            .collect()
    }

    /// The whole-paper summaries in the library: paper id → the newest summary's text, for the
    /// papers that have one. One call, so an app can show them for many papers at once (the
    /// iPhone's Home Screen widget) without asking paper by paper.
    pub fn paper_summaries(&self) -> std::collections::HashMap<String, String> {
        let g = self.inner.lock().unwrap();
        let mut out = std::collections::HashMap::new();
        for (paper, anns) in g.state.annotations.iter() {
            if let Some(a) = anns.values().filter(|a| summary::is_paper_summary(a)).max_by_key(|a| a.created) {
                out.insert(paper.clone(), a.note.clone());
            }
        }
        out
    }

    /// Creates or updates an annotation. Leave `id` empty to create; timestamps are set here.
    pub fn save_annotation(&self, mut a: Annotation) -> Result<Annotation> {
        // a figure mark stays one, whatever an editor made of its kind from its note
        if figmark::is_mark(&a) {
            a.kind = AnnotationKind::FigureMark;
            a.location = figmark::LOCATION.into();
        }
        // an explanation stays one, whatever an editor made of its kind from its note, and keeps its
        // colour: the model that wrote it (an editor's colour swatches don't change who wrote it)
        if !a.id.is_empty() {
            if let Some(old) = self.annotation(a.id.clone()).filter(|old| old.kind == AnnotationKind::Explanation) {
                a.kind = AnnotationKind::Explanation;
                a.color = old.color;
            }
        }
        let now = now_ms();
        if a.id.is_empty() {
            a.id = uuid::Uuid::new_v4().to_string();
            a.created = now;
        }
        a.modified = now;
        self.op(OpKind::AnnotationUpsert { annotation: a.clone() })?;
        self.reindex_paper(&a.paper_id)?;
        Ok(a)
    }

    pub fn delete_annotation(&self, paper: String, id: String) -> Result<()> {
        self.op(OpKind::AnnotationDelete { paper: paper.clone(), id })?;
        self.reindex_paper(&paper)
    }

    /// Highlights and notes across the library, newest first, filtered (see `AnnotationFilter`).
    pub fn find_annotations(&self, filter: highlight::AnnotationFilter) -> Vec<Annotation> {
        let g = self.inner.lock().unwrap();
        let want_color = filter.color.as_deref().map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty());
        let query = filter.query.as_deref().map(str::trim).filter(|q| !q.is_empty());
        let mut v: Vec<Annotation> = g
            .state
            .annotations
            .iter()
            .filter(|(pid, _)| filter.paper.as_ref().map_or(true, |p| p == *pid))
            .filter(|(pid, _)| {
                let Some(p) = g.state.papers.get(*pid) else { return false };
                filter.tag.as_ref().map_or(true, |t| p.tags.iter().any(|x| x.eq_ignore_ascii_case(t)))
                    && filter.collection.as_ref().map_or(true, |c| p.collections.contains(c))
            })
            .flat_map(|(_, m)| m.values())
            .filter(|a| want_color.as_ref().map_or(true, |c| a.color.eq_ignore_ascii_case(c)))
            .filter(|a| query.map_or(true, |q| highlight::matches_query(a, q)))
            .cloned()
            .collect();
        v.sort_by(|a, b| (b.created, b.modified, &b.id).cmp(&(a.created, a.modified, &a.id)));
        v
    }

    /// The citation add-ins' search with the reader's evidence (Cite from a Finding): `search_citable`'s
    /// papers, each with its highlights and notes that have every word of the query (at most
    /// `per_paper`, newest first), then the papers not found otherwise whose highlights or notes
    /// match (newest finding first, at most `limit` of them). Figure marks and model explanations are
    /// left out, and papers in Recently Deleted; an agent's note comes, with colour "agent" so the
    /// add-ins say whose it is (the owner's choice, 28 Dec 2026).
    pub fn search_citable_findings(&self, query: String, limit: u32, per_paper: u32) -> Vec<highlight::CitableHit> {
        let q = query.trim().to_string();
        if q.is_empty() {
            return vec![];
        }
        let papers = self.search_citable(q.clone(), limit);
        let mut by_paper: Vec<(String, Vec<highlight::CitationFinding>)> = Vec::new();
        for a in self.find_annotations(highlight::AnnotationFilter { query: Some(q), ..Default::default() }) {
            let Some(f) = highlight::citation_finding(&a) else { continue };
            match by_paper.iter_mut().find(|(p, _)| *p == a.paper_id) {
                Some((_, v)) => v.push(f),
                None => by_paper.push((a.paper_id.clone(), vec![f])),
            }
        }
        let per = per_paper.max(1) as usize;
        let take = |by_paper: &mut Vec<(String, Vec<highlight::CitationFinding>)>, id: &str| -> Vec<highlight::CitationFinding> {
            by_paper.iter_mut().find(|(p, _)| p == id).map(|(_, v)| std::mem::take(v).into_iter().take(per).collect()).unwrap_or_default()
        };
        let mut out: Vec<highlight::CitableHit> = Vec::new();
        for p in papers {
            let findings = take(&mut by_paper, &p.id);
            out.push(highlight::CitableHit { paper: p, findings });
        }
        let extra: Vec<String> = by_paper.iter().filter(|(_, v)| !v.is_empty()).map(|(p, _)| p.clone()).take(limit.max(1) as usize).collect();
        for id in extra {
            if let Some(p) = self.paper(id.clone()) {
                let findings = take(&mut by_paper, &id);
                out.push(highlight::CitableHit { paper: p, findings });
            }
        }
        out
    }

    /// A highlight or note by its id (in any paper).
    pub fn annotation(&self, id: String) -> Option<Annotation> {
        let g = self.inner.lock().unwrap();
        g.state.annotations.values().find_map(|m| m.get(&id).cloned())
    }

    /// Finds `quote` in the paper's reading view (or, without one, its full text) and returns an
    /// unsaved highlight anchored there the way the reader anchors a selection. Whitespace, case,
    /// curly quotes and dashes may differ from the page, and the quote may run across italics,
    /// links and paragraphs. `before`: a few words just before the passage, to pick one of several
    /// occurrences. Errors if the passage isn't found or occurs more than once.
    pub fn anchor_highlight(&self, paper: String, quote: String, before: Option<String>) -> Result<Annotation> {
        let p = self.paper(paper.clone()).ok_or(CoreError::NotFound(paper.clone()))?;
        let (text, location) = if self.file_path(paper.clone(), FileKind::Epub).is_some() {
            let book = self.open_epub(paper.clone())?;
            (highlight::dom_text(&std::fs::read_to_string(&book.combined)?), "epub")
        } else if p.has_epub {
            // (in iCloud or Google Drive: anchoring in the full text instead would put the highlight on the PDF)
            return Err(CoreError::NotFound("the paper's reading view isn't downloaded on this device yet (it's in iCloud or Google Drive): open the paper in Lunta, then try again".into()));
        } else if let Some(ft) = self.file_path(paper.clone(), FileKind::Fulltext) {
            (std::fs::read_to_string(ft)?, "pdf")
        } else {
            return Err(CoreError::NotFound("the paper has no reading view or full text to highlight in".into()));
        };
        let range = highlight::locate(&text, &quote, before.as_deref().filter(|b| !b.trim().is_empty()))?;
        Ok(highlight::anchor(&paper, &text, range, location))
    }

    /// Highlights a passage by quoting it (see `anchor_highlight`), with a colour ("yellow",
    /// "green", "blue", "pink") and an optional note, and saves it.
    pub fn add_highlight(&self, paper: String, quote: String, before: Option<String>, color: String, note: String) -> Result<Annotation> {
        let color = if color.trim().is_empty() { "yellow".to_string() } else { color.trim().to_lowercase() };
        if !highlight::COLORS.contains(&color.as_str()) {
            return Err(CoreError::Invalid(format!("unknown colour {color}: use yellow, green, blue or pink")));
        }
        let mut a = self.anchor_highlight(paper, quote, before)?;
        a.color = color;
        a.note = note.trim().to_string();
        if !a.note.is_empty() {
            a.kind = AnnotationKind::Note;
        }
        self.save_annotation(a)
    }

    /// Highlight Sentence while listening (a button in the player, the lock screen, headphones):
    /// highlights, in yellow, the sentence of `paragraph` (a narration item's text) being read.
    /// `heard` and `fraction` say where the voice is (see `sentences::heard_sentence`). The
    /// sentence is found in the reading view as `add_highlight` finds a quote, the paragraph's
    /// words before it telling apart a sentence that occurs more than once. Asked twice for the
    /// same sentence: the highlight already there, not a second one.
    pub fn highlight_heard(&self, paper: String, paragraph: String, heard: String, fraction: f64) -> Result<Annotation> {
        let chars: Vec<char> = paragraph.chars().collect();
        let (s, e) = sentences::heard_sentence(&paragraph, &heard, fraction)
            .ok_or_else(|| CoreError::Invalid("nothing is being read to highlight".into()))?;
        let quote: String = chars[s..e].iter().collect();
        let before_text: String = chars[..s].iter().collect();
        let before_words: Vec<&str> = before_text.split_whitespace().collect();
        let before = (!before_words.is_empty()).then(|| before_words[before_words.len().saturating_sub(6)..].join(" "));
        let mut a = self.anchor_highlight(paper.clone(), quote, before)?;
        if let Some(old) = self
            .annotations(paper)
            .into_iter()
            .find(|o| o.location == a.location && o.position == a.position && o.quote == a.quote)
        {
            return Ok(old);
        }
        a.color = "yellow".into();
        self.save_annotation(a)
    }

    // ---- search & export ----

    /// Papers matching the query, best first. A DOI, PubMed ID, PMCID or arXiv ID in the query
    /// (bare, with "doi:" and the like, or as a link) finds the paper that has it, ranked first;
    /// the query's other words are searched as usual (with only identifiers: the full texts that
    /// mention them, after).
    pub fn search(&self, query: String, limit: u32) -> Result<Vec<SearchHit>> {
        self.search_impl(query, limit, None)
    }

    /// `search` among these papers only (a collection, a tag, a smart folder): the best `limit`
    /// matches among them, best first, with snippets. Searching the whole library and filtering
    /// after missed a collection's papers when the rest of the library had more, better matches.
    pub fn search_among(&self, query: String, limit: u32, ids: Vec<String>) -> Result<Vec<SearchHit>> {
        self.search_impl(query, limit, Some(ids.into_iter().collect()))
    }
}

impl Library {
    /// `papers` with every paper whole, abstracts included: for the core and the Rust
    /// programs built on it (the MCP server, the desktop app's commands), which use the
    /// abstracts in exports, searches and prompts. Not for the apps across the FFI.
    pub fn full_papers(&self, filter: PaperFilter, sort: SortKey) -> Vec<Paper> {
        let g = self.inner.lock().unwrap();
        let mut v: Vec<Paper> = g
            .state
            .papers
            .keys()
            .map(|id| paper_of(&g, id))
            .filter(|p| {
                filter.collection.as_ref().map_or(true, |c| p.collections.contains(c))
                    && filter.tag.as_ref().map_or(true, |t| p.tags.contains(t))
                    && (!filter.starred_only || p.starred)
                    && (!filter.must_read_only || p.must_read)
                    && (!filter.unread_only || !p.read)
            })
            .collect();
        match sort {
            SortKey::Added => v.sort_by(|a, b| b.added.cmp(&a.added)),
            SortKey::Year => v.sort_by(|a, b| b.meta.date.cmp(&a.meta.date)),
            SortKey::Title => v.sort_by_key(|p| p.meta.title.to_lowercase()),
            SortKey::FirstAuthor => v.sort_by_key(|p| {
                p.meta.authors.first().map(|a| export::split_name(a).0.to_lowercase()).unwrap_or_default()
            }),
            // the keys are made once per paper, not at every comparison (10,000 papers in a list)
            SortKey::Journal => v.sort_by_cached_key(|p| {
                let journal = p.meta.journal.trim().to_lowercase();
                (journal.is_empty(), journal, p.meta.title.to_lowercase())
            }),
            SortKey::CiteKey => v.sort_by_cached_key(|p| p.cite_key.to_lowercase()),
            SortKey::Highlights => v.sort_by(|a, b| b.annotation_count.cmp(&a.annotation_count).then(b.added.cmp(&a.added))),
            SortKey::Status => v.sort_by(|a, b| {
                let rank = |p: &Paper| if p.must_read { 0 } else if !p.read { 1 } else { 2 };
                rank(a).cmp(&rank(b)).then(b.added.cmp(&a.added))
            }),
        }
        v
    }
}

impl Library {
    /// The library's folder, as opened (for refusing it as a place agents read files from,
    /// agent_folders.rs).
    pub fn root_dir(&self) -> std::path::PathBuf {
        self.inner.lock().unwrap().store.root.clone()
    }

    fn search_impl(&self, query: String, limit: u32, only: Option<std::collections::HashSet<String>>) -> Result<Vec<SearchHit>> {
        let (filters, query) = index::query_filters(&query);
        let g = self.inner.lock().unwrap();
        // only filters ("tag:atlas year:2021"): every paper they allow, newest first
        if query.trim().is_empty() {
            if filters.is_empty() {
                return Ok(vec![]);
            }
            let mut ps: Vec<(&String, &store::PaperState)> = g
                .state
                .papers
                .iter()
                .filter(|(id, p)| p.adding.is_none() && filters.allows(&p.meta.year(), &p.tags) && only.as_ref().map_or(true, |o| o.contains(*id)))
                .collect();
            ps.sort_by(|a, b| b.1.date_added().cmp(&a.1.date_added()));
            return Ok(ps
                .into_iter()
                .take(limit as usize)
                .map(|(id, _)| SearchHit { paper: paper_of(&g, id), snippet: String::new(), score: 0.0 })
                .collect());
        }
        let allowed = |id: &str| {
            only.as_ref().map_or(true, |o| o.contains(id)) && g.state.papers.get(id).is_some_and(|p| filters.allows(&p.meta.year(), &p.tags))
        };
        let (ids, rest) = index::query_ids(&query);
        let mut out: Vec<SearchHit> = Vec::new();
        let mut words = rest;
        let mut id_words = Vec::new();
        for (qid, word) in &ids {
            let mut found = false;
            for (pid, p) in &g.state.papers {
                if qid.matches(&p.meta) && allowed(pid) {
                    found = true;
                    if !out.iter().any(|h| h.paper.id == *pid) {
                        let snippet = format!("{} [{}]", id_label(qid), qid.text());
                        out.push(SearchHit { paper: paper_of(&g, pid), snippet, score: 1e6 });
                    }
                }
            }
            // A number that is no paper's PubMed ID may be just a number in the text.
            if !found && matches!(qid, index::QueryId::Pmid(_)) {
                words.push(word.clone());
            } else if !id_words.contains(&qid.text().to_string()) {
                id_words.push(qid.text().to_string());
            }
        }
        if words.is_empty() {
            words = id_words;
        }
        out.truncate(limit as usize);
        let left = limit.saturating_sub(out.len() as u32);
        if left > 0 && !words.is_empty() {
            // with filters or a set of papers, the whole ranking is filtered before it is cut
            let keep = |id: &str| allowed(id) && !out.iter().any(|h| h.paper.id == id);
            let filtered = !filters.is_empty() || only.is_some();
            let hits = g.index.search_where(&words.join(" "), limit, filtered.then_some(&keep as &dyn Fn(&str) -> bool))?;
            for (id, snippet, score) in hits {
                if out.len() >= limit as usize {
                    break;
                }
                if g.state.papers.contains_key(&id) && allowed(&id) && !out.iter().any(|h| h.paper.id == id) {
                    out.push(SearchHit { paper: paper_of(&g, &id), snippet, score });
                }
            }
        }
        Ok(out)
    }
}

#[uniffi::export]
impl Library {
    /// Damaged records in the library's change logs, found when they were last read: skipped
    /// (what they recorded is missing from the library), left as they are in the files. Empty
    /// when all is well. A last line still being written or synced is not a problem.
    pub fn log_problems(&self) -> Vec<LogProblem> {
        let g = self.inner.lock().unwrap();
        g.store.problems.iter().map(|(log, line)| LogProblem { log: log.clone(), line: *line }).collect()
    }

    /// BibTeX for the papers, with their citation keys (which this fixes, if they weren't yet).
    /// A paper's software versions come right after it (see `software`).
    pub fn export_bibtex(&self, ids: Vec<String>) -> String {
        let ids = {
            let mut g = self.inner.lock().unwrap();
            let _ = g.fix_keys(&software::paper_ids(&ids));
            software::with_software(&g, ids)
        };
        let papers = self.collect(ids);
        let (options, own) = {
            let g = self.inner.lock().unwrap();
            let own = papers.iter().filter_map(|p| g.state.bib_fields.get(&p.id).map(|f| (p.id.clone(), f.clone()))).collect();
            (g.state.bibtex_options.unwrap_or_default(), own)
        };
        export::bibtex_with(&papers, options, &own)
    }

    /// How BibTeX outputs shorten long author lists (the library's setting, else more than 15
    /// authors: the first 10 and "and others").
    pub fn bibtex_options(&self) -> export::BibtexOptions {
        self.inner.lock().unwrap().state.bibtex_options.unwrap_or_default()
    }

    /// Sets how BibTeX outputs shorten long author lists, for the whole library (synced, so every
    /// device's .bib files agree). `max_authors` 0: never shorten.
    pub fn set_bibtex_options(&self, options: export::BibtexOptions) -> Result<()> {
        let o = options.checked();
        if self.bibtex_options() == o {
            return Ok(());
        }
        self.op(OpKind::SetBibtexOptions { max_authors: o.max_authors, shown_authors: o.shown_authors })
    }

    /// The BibTeX fields of the paper's own, from an imported .bib (see `OpKind::SetBibFields`).
    pub fn bib_fields(&self, id: String) -> Vec<BibField> {
        let g = self.inner.lock().unwrap();
        g.state.bib_fields.get(&id).map(|f| f.iter().map(|(name, value)| BibField { name: name.clone(), value: value.clone() }).collect()).unwrap_or_default()
    }

    /// Replaces the paper's own BibTeX fields (empty: none; Lunta's fields are written again).
    pub fn set_bib_fields(&self, id: String, fields: Vec<BibField>) -> Result<()> {
        let fields: Vec<(String, String)> =
            fields.into_iter().filter(|f| !f.name.trim().is_empty()).map(|f| (f.name.trim().to_lowercase(), f.value)).collect();
        let same = self.inner.lock().unwrap().state.bib_fields.get(&id).cloned().unwrap_or_default() == fields;
        if same {
            return Ok(());
        }
        self.op(OpKind::SetBibFields { paper: id, fields })
    }

    /// The papers' citation keys, in order (unknown ids are left out). Fixes them, as they are
    /// about to be used.
    pub fn cite_keys(&self, ids: Vec<String>) -> Vec<String> {
        let mut g = self.inner.lock().unwrap();
        let _ = g.fix_keys(&software::paper_ids(&ids));
        let entries = if ids.iter().any(|id| software::split_id(id).is_some()) { software::keys(&g.state) } else { Default::default() };
        ids.iter().filter_map(|id| g.state.cite_keys.get(id).or_else(|| entries.get(id)).cloned()).collect()
    }

    /// `\cite{key1,key2}` for the papers, to paste into a LaTeX document ("" if none is known).
    pub fn latex_cite(&self, ids: Vec<String>) -> String {
        let keys = self.cite_keys(ids);
        if keys.is_empty() { String::new() } else { export::latex_cite(&keys) }
    }

    /// Changes a paper's citation key. It must be unique in the library (ignoring case) and use
    /// only ASCII letters, digits and `- _ : . + /`. Returns the key as stored (trimmed).
    pub fn set_cite_key(&self, id: String, key: String) -> Result<String> {
        let key = export::check_cite_key(&key)?;
        let mut g = self.inner.lock().unwrap();
        if !g.state.papers.contains_key(&id) {
            return Err(CoreError::NotFound(id));
        }
        if g.state.cite_keys.get(&id) == Some(&key) && g.state.fixed_keys.contains(&id) {
            return Ok(key);
        }
        let lower = key.to_lowercase();
        if g.state.cite_keys.iter().any(|(other, k)| *other != id && k.to_lowercase() == lower) {
            return Err(CoreError::Invalid(format!("Another paper already has the key {key}.")));
        }
        g.write(OpKind::SetCiteKey { paper: id, key: key.clone() })?;
        Ok(key)
    }

    pub fn export_ris(&self, ids: Vec<String>) -> String {
        let ids = software::with_software(&self.inner.lock().unwrap(), ids);
        export::ris(&self.collect(ids))
    }

    pub fn citation(&self, id: String, style: CitationStyle) -> Option<String> {
        self.paper(id).map(|p| export::citation(&p, style))
    }

    /// Copy with Citation: a passage of the paper in curly quotes with an author–year citation, and
    /// on a second line the paper's link in the apps (`lunta://open?id=…`, with `&highlight=…` for
    /// a saved highlight, which the Mac opens at it):
    ///
    ///     “Cells were washed twice.” (Smith et al., 2021)
    ///     lunta://open?id=…&highlight=…
    ///
    /// `annotation`: the highlight's id, or "" for a selection. None for a paper not in the library.
    pub fn quote_with_citation(&self, paper: String, quote: String, annotation: String) -> Option<String> {
        let p = self.paper(paper)?;
        Some(export::quote_with_citation(&p, &quote, &annotation))
    }

    /// Citations (each a list of paper ids, in document order) and the reference list in a journal
    /// style from the CSL catalogue (`style_id` as `csl_search` gives it). Styles are fetched once
    /// into `cache_dir` (blocking: call off the main thread the first time a style is used).
    pub fn cite_csl(&self, cache_dir: String, style_id: String, citations: Vec<Vec<String>>) -> Result<csl::CslRendered> {
        self.cite_csl_with(cache_dir, style_id, citations, vec![])
    }

    /// `cite_csl`, with papers that aren't in the library given by the document (`extra`: the
    /// details a Word or Google document keeps of the papers it cites). Ids in neither are left out.
    pub fn cite_csl_with(
        &self,
        cache_dir: String,
        style_id: String,
        citations: Vec<Vec<String>>,
        extra: Vec<CitedPaper>,
    ) -> Result<csl::CslRendered> {
        let mut ids: Vec<String> = Vec::new();
        for id in citations.iter().flatten() {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        let papers: Vec<Paper> = ids
            .into_iter()
            .filter_map(|id| {
                self.paper(id.clone())
                    .or_else(|| extra.iter().find(|e| e.id == id).map(|e| cited_paper(&e.id, e.meta.clone())))
            })
            .collect();
        csl::render(&cache_dir, &style_id, &papers, &citations)
    }

    /// The library's copy of a paper a document cites under an id the library doesn't have (it
    /// was merged into another, or the document was written with another library): same DOI, or
    /// else the same title.
    pub fn find_cited(&self, doi: String, title: String) -> Option<Paper> {
        self.find_by_doi(doi.clone()).or_else(|| self.find_by_title(&PaperMeta { title, doi, ..Default::default() }))
    }

    // ---- discovering new papers ----

    /// Searches beyond the library (OpenAlex) and marks hits that are already in it (blocking).
    pub fn discover(&self, query: String, limit: u32) -> Result<Vec<metadata::DiscoverHit>> {
        let mut hits = metadata::discover(&query, limit)?;
        for h in hits.iter_mut() {
            h.in_library = self.find_by_doi(h.meta.doi.clone()).or_else(|| self.find_by_title(&h.meta)).map(|p| p.id);
        }
        Ok(hits)
    }

    /// An author and their papers on OpenAlex (blocking), papers already in the library marked: see
    /// `metadata::author_works`. `doi`: the paper the name was read in, or "".
    pub fn author_works(&self, name: String, doi: String, limit: u32) -> Result<metadata::AuthorWorks> {
        let mut a = metadata::author_works(&name, &doi, limit)?;
        for h in a.hits.iter_mut() {
            h.in_library = self.find_by_doi(h.meta.doi.clone()).or_else(|| self.find_by_title(&h.meta)).map(|p| p.id);
        }
        Ok(a)
    }

    /// New papers for a watch (author, topic, or citing a paper) published since `since` (YYYY-MM-DD).
    pub fn watch_new(&self, kind: metadata::WatchKind, value: String, since: String, limit: u32) -> Result<Vec<metadata::DiscoverHit>> {
        let mut hits = metadata::watch_new(kind, &value, &since, limit)?;
        for h in hits.iter_mut() {
            h.in_library = self.find_by_doi(h.meta.doi.clone()).or_else(|| self.find_by_title(&h.meta)).map(|p| p.id);
        }
        Ok(hits)
    }

    /// New for You's wide net in a few OpenAlex requests (searches, follows, papers cited; see
    /// foryou/gather.rs), papers already in the library marked (blocking). `since`: YYYY-MM-DD.
    pub fn foryou_gather(&self, jobs: Vec<foryou::gather::GatherJob>, since: String) -> foryou::gather::Gathered {
        let mut g = foryou::gather::gather_net(&jobs, &since);
        for j in g.jobs.iter_mut() {
            for h in j.hits.iter_mut() {
                h.in_library = self.find_by_doi(h.meta.doi.clone()).or_else(|| self.find_by_title(&h.meta)).map(|p| p.id);
            }
        }
        g
    }

    /// A researcher's own papers and co-authors, by their ORCID iD (OpenAlex; blocking). Papers
    /// already in the library are marked.
    pub fn orcid_profile(&self, orcid: String) -> Result<metadata::OrcidProfile> {
        let mut p = metadata::orcid_profile(&orcid)?;
        for h in p.works.iter_mut().chain(p.most_cited.iter_mut()) {
            h.in_library = self.find_by_doi(h.meta.doi.clone()).or_else(|| self.find_by_title(&h.meta)).map(|p| p.id);
        }
        Ok(p)
    }

    /// New papers citing the paper with this DOI, without the ones by `exclude_author` (an
    /// OpenAlex author id or ORCID iD; "" keeps all): papers citing your own work.
    pub fn citing_new(&self, doi: String, exclude_author: String, since: String, limit: u32) -> Result<Vec<metadata::DiscoverHit>> {
        let mut hits = metadata::citing_new(&doi, &exclude_author, &since, limit)?;
        for h in hits.iter_mut() {
            h.in_library = self.find_by_doi(h.meta.doi.clone()).or_else(|| self.find_by_title(&h.meta)).map(|p| p.id);
        }
        Ok(hits)
    }

    // ---- finding PDFs ----

    /// Searches open-access sources for the paper's PDF, downloads the best one and attaches it.
    /// Returns where it came from (e.g. "PubMed Central"), or None if no open copy was found.
    /// Errors if the paper already has a PDF, also one only in the cloud (iCloud, or the Google
    /// Drive folder of a library synced on demand): attaching would replace it.
    pub fn find_pdf(&self, id: String) -> Result<Option<String>> {
        let p = self.paper(id.clone()).ok_or(CoreError::NotFound(id.clone()))?;
        if p.no_lookups {
            return Err(no_lookups_error());
        }
        if self.file_status(id.clone(), FileKind::Pdf) != FileStatus::Missing {
            return Err(CoreError::Invalid("the paper already has a PDF (use Replace PDF to change it)".into()));
        }
        // the sources asked at once, the downloads raced (best version first): see `find_first_pdf`
        if let Some((c, data)) = metadata::find_pdf_for(&p.meta) {
            self.attach_file(id, FileKind::Pdf, data)?;
            return Ok(Some(c.label));
        }
        Ok(None)
    }

    // ---- reading ----

    /// Unpacks the paper's EPUB into the device cache and returns its chapters and contents.
    pub fn open_epub(&self, id: String) -> Result<epub::EpubBook> {
        let (path, cache) = {
            let g = self.inner.lock().unwrap();
            (g.store.local_file(&id, FileKind::Epub), g.cache.join("epub").join(&id))
        };
        let Some(path) = path.filter(|_| store::is_paper_id(&id)) else {
            return Err(CoreError::NotFound(format!("no reading view for {id}")));
        };
        epub::open(&path, &cache)
    }

    /// Whether the paper's reading view is read chapter by chapter (a book: too big to lay out as
    /// one page on a phone), and if so its parts, their files written next to the sections; see
    /// `epub::ReadingPart`. Call after `open_epub` (it unpacks the book).
    pub fn reading_parts(&self, id: String) -> Result<epub::ReadingParts> {
        let book = self.open_epub(id)?;
        epub::reading_parts(&book, false)
    }

    // ---- import ----

    /// Adds entries from another reference manager. Duplicates (same DOI, or same title when there
    /// is no DOI) are merged into the existing paper. PDFs referenced by the entries are copied in.
    pub fn import_entries(&self, entries: Vec<import::ImportEntry>) -> Result<import::ImportReport> {
        let mut rep = import::ImportReport::default();
        for e in entries {
            if e.meta.title.trim().is_empty() && e.meta.doi.is_empty() {
                rep.skipped += 1;
                continue;
            }
            // the same DOI or other id; else the same title, unless their ids differ (two works)
            let existing = self
                .doi_match(&e.meta.doi, true)
                .or_else(|| self.find_by_other_id(&e.meta, None).and_then(|id| self.paper(id)))
                .or_else(|| self.title_match(&e.meta, true));
            let pdf = e.files.iter().map(PathBuf::from).find(|p| p.exists()).and_then(|p| std::fs::read(p).ok());
            if pdf.is_some() {
                rep.pdfs_copied += 1;
            }
            let paper = match &existing {
                Some(p) => {
                    let mut m = p.meta.clone();
                    merge_meta(&mut m, &e.meta);
                    if m != p.meta {
                        self.update_meta(p.id.clone(), m)?;
                    }
                    if let Some(d) = pdf {
                        if !p.has_pdf {
                            self.attach_file(p.id.clone(), FileKind::Pdf, d)?;
                        }
                    }
                    rep.merged += 1;
                    p.clone()
                }
                // a paper kept away from AI or without online lookups: not added again as a plain copy
                None if self.would_copy_protected(&e.meta) => {
                    rep.kept_protected += 1;
                    continue;
                }
                None => {
                    rep.added += 1;
                    self.add_paper(e.meta.clone(), pdf, None, None)?
                }
            };
            // the date added in the reference manager it came from, when earlier (importing the
            // same export again leaves it)
            if e.added > 0 && e.added < paper.added {
                self.set_date_added(paper.id.clone(), e.added)?;
            }
            for t in &e.tags {
                let _ = self.set_tag(paper.id.clone(), t.clone(), true);
            }
            // the entry's note, as a note on the whole paper (an empty quote), once: importing the
            // file again finds it there
            let note = e.note.trim();
            if !note.is_empty() && !self.annotations(paper.id.clone()).iter().any(|a| a.quote.trim().is_empty() && a.note.trim() == note) {
                self.save_annotation(Annotation {
                    id: String::new(), paper_id: paper.id.clone(), kind: AnnotationKind::Note, color: "yellow".into(),
                    location: "paper".into(), position: String::new(), quote: String::new(), prefix: String::new(),
                    suffix: String::new(), note: note.to_string(), created: 0, modified: 0, spans: String::new(),
                })?;
            }
            rep.paper_ids.push(paper.id);
        }
        Ok(rep)
    }

    /// iCloud placeholders the app should ask the system to download.
    pub fn pending_downloads(&self) -> Vec<String> {
        self.inner.lock().unwrap().store.placeholders()
    }
}

impl Library {
    /// `find_by_doi`; `to_merge`: leaving out protected papers (`find_by_doi_to_add`).
    pub(crate) fn doi_match(&self, doi: &str, to_merge: bool) -> Option<Paper> {
        let want = metadata::normalize_doi(doi);
        if want.is_empty() {
            return None;
        }
        let g = self.inner.lock().unwrap();
        let id = g.state.papers.iter().find(|(_, p)| !(to_merge && p.protected()) && metadata::normalize_doi(&p.meta.doi) == want)?.0.clone();
        Some(paper_of(&g, &id))
    }

    /// `find_by_url`; `to_merge`: leaving out protected papers.
    pub(crate) fn url_match(&self, url: &str, to_merge: bool) -> Option<Paper> {
        let want = webmeta::url_key(url);
        if want.is_empty() {
            return None;
        }
        let g = self.inner.lock().unwrap();
        let id = g
            .state
            .papers
            .iter()
            .find(|(_, p)| {
                !(to_merge && p.protected()) && p.meta.doi.is_empty() && worktype::is_web(&p.meta.work_type) && webmeta::url_key(&p.meta.url) == want
            })?
            .0
            .clone();
        Some(paper_of(&g, &id))
    }

    /// The paper with `meta`'s title (letters and digits alike, case aside), unless the two
    /// have DOIs, PubMed IDs, PMCIDs or arXiv ids that differ: then they are two works (an
    /// erratum, a reply, a part 2), not one (`metadata::ids_conflict`).
    fn find_by_title(&self, meta: &PaperMeta) -> Option<Paper> {
        self.title_match(meta, false)
    }

    /// `find_by_title`; `to_merge`: leaving out protected papers (an import merging into it).
    /// A paper kept away from AI or added without online lookups that `meta` is (the same DOI,
    /// PubMed ID, PMCID, arXiv id or web address, or the same title without conflicting ids):
    /// adding `meta` again would make a plain copy of it, so it is skipped (`add_paper`, imports).
    pub(crate) fn protected_twin(&self, meta: &PaperMeta) -> bool {
        let low = |s: &str| s.trim().to_lowercase();
        let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let doi = metadata::normalize_doi(&meta.doi);
        let (pmid, pmcid, arxiv) = (low(&meta.pmid), low(&meta.pmcid), low(&meta.arxiv));
        let url = if meta.doi.is_empty() && !meta.url.is_empty() { webmeta::url_key(&meta.url) } else { String::new() };
        let title = norm(&meta.title);
        let g = self.inner.lock().unwrap();
        g.state.papers.values().any(|p| {
            p.protected()
                && ((!doi.is_empty() && metadata::normalize_doi(&p.meta.doi) == doi)
                    || (!pmid.is_empty() && low(&p.meta.pmid) == pmid)
                    || (!pmcid.is_empty() && low(&p.meta.pmcid) == pmcid)
                    || (!arxiv.is_empty() && low(&p.meta.arxiv) == arxiv)
                    || (!url.is_empty() && webmeta::url_key(&p.meta.url) == url)
                    || (title.len() >= 12 && norm(&p.meta.title) == title && !metadata::ids_conflict(&p.meta, meta)))
        })
    }

    /// Adding `meta` would make a plain copy of a protected paper: it is one (`protected_twin`) and
    /// no unprotected paper in the library is (that one would be filled in instead). Imports skip it.
    pub(crate) fn would_copy_protected(&self, meta: &PaperMeta) -> bool {
        self.protected_twin(meta)
            && self.doi_match(&meta.doi, true).is_none()
            && self.find_by_other_id(meta, None).is_none()
            && self.title_match(meta, true).is_none()
    }

    pub(crate) fn title_match(&self, meta: &PaperMeta, to_merge: bool) -> Option<Paper> {
        let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let want = norm(&meta.title);
        if want.len() < 12 {
            return None;
        }
        let g = self.inner.lock().unwrap();
        let id = g.state.papers.iter().find(|(_, p)| !(to_merge && p.protected()) && norm(&p.meta.title) == want && !metadata::ids_conflict(&p.meta, meta))?.0.clone();
        Some(paper_of(&g, &id))
    }

    /// `reindex` for one paper whose details, highlights or notes this device just changed: its
    /// row in the search index and whether its files are here, without going through every
    /// paper of the library (unless other devices' changes were read in meanwhile).
    fn reindex_paper(&self, id: &str) -> Result<()> {
        let mut g = self.inner.lock().unwrap();
        if g.store.synced {
            // other devices' changes came in with this one: all of them, as before
            drop(g);
            return self.reindex().map(|_| ());
        }
        if g.state.papers.contains_key(id) {
            g.index_paper(id)?;
            let files = g.store.files_of(id);
            g.files.insert(id.to_string(), files);
        } else {
            g.index.remove(id)?;
            g.files.remove(id);
        }
        Ok(())
    }

    fn op(&self, kind: OpKind) -> Result<()> {
        self.inner.lock().unwrap().write(kind)
    }

    /// A paper being added (`old`) that turned out to be in the library already (`other`): that
    /// one gets `m` where it lacks details, and the new one's Must Read, star, tags and folders;
    /// the new one goes. Returns `other`.
    pub(crate) fn join_into(&self, old: &Paper, other: String, m: &PaperMeta) -> Result<String> {
        let o = self.paper(other.clone()).ok_or_else(|| CoreError::NotFound(other.clone()))?;
        let mut merged = o.meta.clone();
        merge_meta(&mut merged, m);
        if merged != o.meta {
            self.op(OpKind::SetMeta { paper: other.clone(), meta: merged })?;
        }
        if old.must_read && !o.must_read {
            self.set_must_read(other.clone(), true)?;
        }
        if old.starred && !o.starred {
            self.set_starred(other.clone(), true)?;
        }
        for t in old.tags.iter().filter(|t| !o.tags.contains(t)) {
            self.set_tag(other.clone(), t.clone(), true)?;
        }
        for c in old.collections.iter().filter(|c| !o.collections.contains(c)) {
            self.set_membership(c.clone(), other.clone(), true)?;
        }
        // a paper being added, not one the user deletes: gone for good, not to Recently Deleted
        self.delete_for_good(&old.id)?;
        self.reindex()?;
        Ok(other)
    }

    /// Writes `DeletePaper` and removes the paper's folder (the old Delete, before Recently
    /// Deleted).
    pub(crate) fn delete_for_good(&self, id: &str) -> Result<()> {
        self.delete_for_good_from(id, None)
    }

    /// `delete_for_good`, of a paper in Recently Deleted from `trashed_at` (`OpKind::DeletePaper`):
    /// its folder is removed only if the delete held once every log was read.
    fn delete_for_good_from(&self, id: &str, trashed_at: Option<i64>) -> Result<()> {
        let mut g = self.inner.lock().unwrap();
        g.write(OpKind::DeletePaper { paper: id.to_string(), trashed_at })?;
        let held = g.state.deleted.contains(id);
        if held {
            g.remove_paper_files(id);
        }
        let back = g.state.papers.get(id).map(|p| p.meta.title.clone());
        let title = back.clone().or_else(|| g.state.trashed.get(id).map(|t| t.paper.meta.title.clone())).unwrap_or_default();
        drop(g);
        self.reindex_quick()?;
        if !held {
            let now = if back.is_some() { " It is in the library again." } else { "" };
            return Err(CoreError::Invalid(format!("“{title}” was put back from Recently Deleted on another device meanwhile, so it wasn't deleted.{now}")));
        }
        Ok(())
    }

    /// Claims a paper's add for this process (`finish_add`): false when it is going on already.
    #[cfg_attr(not(feature = "convert"), allow(dead_code))]
    pub(crate) fn claim_add(&self, id: &str) -> bool {
        self.finishing.lock().unwrap().insert(id.to_string())
    }

    /// This device's id (the logs' `device`).
    #[cfg_attr(not(feature = "convert"), allow(dead_code))]
    pub(crate) fn device(&self) -> String {
        self.inner.lock().unwrap().store.device.clone()
    }

    #[cfg_attr(not(feature = "convert"), allow(dead_code))]
    pub(crate) fn release_add(&self, id: &str) {
        self.finishing.lock().unwrap().remove(id);
    }

    fn collect(&self, ids: Vec<String>) -> Vec<Paper> {
        ids.into_iter().filter_map(|i| self.paper(i)).collect()
    }
}

impl Inner {
    /// `Library::reindex_quick` for these papers: their rows and file flags, or their removal.
    fn quick_index_some(&mut self, ids: &BTreeSet<String>) -> Result<u32> {
        let mut n = 0;
        for id in ids {
            if self.state.papers.contains_key(id) {
                if self.quick_index_paper(id)? {
                    n += 1;
                }
                let files = self.store.files_of(id);
                self.files.insert(id.clone(), files);
            } else {
                self.index.remove(id)?;
                self.files.remove(id);
            }
        }
        Ok(n)
    }

    /// The papers whose search row is missing or not current for their details and notes.
    fn papers_to_index(&self) -> Result<Vec<String>> {
        let mut v = vec![];
        for (id, p) in &self.state.papers {
            let base = index::signature(&p.meta, &notes_text(&self.state, id), 0);
            let have = self.index.signature_of(id)?;
            let prefix = base.split('-').next().unwrap_or("");
            if !(have.as_deref() == Some(format!("quick-{base}").as_str()) || have.as_deref().is_some_and(|h| h.starts_with(prefix))) {
                v.push(id.clone());
            }
        }
        Ok(v)
    }

    /// `Library::reindex_quick` for every paper, committed once.
    fn quick_index_all(&mut self) -> Result<u32> {
        let ids: Vec<String> = self.state.papers.keys().cloned().collect();
        let mut n = 0;
        self.index.begin_batch()?;
        let done = (|| {
            for id in &ids {
                if self.quick_index_paper(id)? {
                    n += 1;
                }
            }
            Ok::<(), CoreError>(())
        })();
        self.index.end_batch(done.is_ok())?;
        done?;
        let files = ids
            .iter()
            .map(|id| (id.clone(), self.store.files_of(id)))
            .collect();
        self.files = files;
        let keep: BTreeSet<String> = ids.into_iter().collect();
        self.index.remove_missing(&keep)?;
        Ok(n)
    }

    /// `index_paper` without reading the full text (`Library::reindex_quick`): metadata and notes
    /// under the quick signature, a row that has the full text for the same metadata kept. True
    /// if it changed.
    fn quick_index_paper(&mut self, id: &str) -> Result<bool> {
        let meta = self.state.papers[id].meta.clone();
        let notes = notes_text(&self.state, id);
        let base = index::signature(&meta, &notes, 0);
        let quick = format!("quick-{base}");
        let have = self.index.signature_of(id)?;
        // keep rows that already have full text for the same metadata
        let full_prefix = base.split('-').next().unwrap_or("");
        if have.as_deref() == Some(quick.as_str()) || have.as_deref().map_or(false, |h| h.starts_with(full_prefix)) {
            return Ok(false);
        }
        self.index.upsert(id, &meta, &notes, "", &quick)?;
        Ok(true)
    }

    /// Brings a paper's search-index row up to date (`Library::reindex`); true if it changed.
    fn index_paper(&mut self, id: &str) -> Result<bool> {
        let meta = self.state.papers[id].meta.clone();
        let notes = notes_text(&self.state, id);
        let ft_path = self.store.file_path(id, FileKind::Fulltext);
        let ft_len = std::fs::metadata(&ft_path).map(|m| m.len()).unwrap_or(0);
        let sig = index::signature(&meta, &notes, ft_len);
        if self.index.signature_of(id)?.as_deref() == Some(sig.as_str()) {
            return Ok(false);
        }
        match std::fs::read_to_string(&ft_path) {
            Ok(fulltext) => self.index.upsert(id, &meta, &notes, &fulltext, &sig)?,
            // unreadable (not downloaded yet, damaged): metadata and notes only, under the quick
            // signature, so `index_fulltext` reads the text again later
            Err(_) if ft_len > 0 => self.index.upsert(id, &meta, &notes, "", &format!("quick-{}", index::signature(&meta, &notes, 0)))?,
            Err(_) => self.index.upsert(id, &meta, &notes, "", &sig)?,
        }
        Ok(true)
    }

    /// Appends an op and applies it. A citation key that isn't fixed yet is worked out from the
    /// paper's details and its place among papers with the same base key, so an edit, a deletion
    /// or a changed key could change it: when this op does, the old key is written as the
    /// paper's own, and keys stay as they were. (Papers without an author or year are left to
    /// get a better key once they have one.)
    fn write(&mut self, kind: OpKind) -> Result<()> {
        self.write_as(kind, None)
    }

    /// `write`, the op written as `device`'s (an agent's, for a proposal the user approved:
    /// `Store::append_as`); None: this device's.
    fn write_as(&mut self, kind: OpKind, device: Option<&str>) -> Result<()> {
        let kind = self.with_abstract_kept(kind);
        let guard = matches!(kind, OpKind::SetMeta { .. } | OpKind::DeletePaper { .. } | OpKind::SetCiteKey { .. } | OpKind::SetTrashed { .. });
        let before: Vec<(String, String)> = if guard {
            let st = &self.state;
            st.cite_keys
                .iter()
                .filter(|(id, _)| !st.fixed_keys.contains(*id) && st.papers.get(*id).is_some_and(|p| !p.created_protected && has_key_details(&p.meta)))
                .map(|(id, k)| (id.clone(), k.clone()))
                .collect()
        } else {
            vec![]
        };
        let op = match device {
            Some(d) => self.store.append_as(kind, d)?,
            None => self.store.append(kind)?,
        };
        apply_local(self, &op);
        let mut wrote = None;
        for (id, old) in before {
            if self.state.papers.contains_key(&id) && !self.state.fixed_keys.contains(&id) && self.state.cite_keys.get(&id) != Some(&old) {
                wrote = Some(self.store.append(OpKind::SetCiteKey { paper: id, key: old })?);
            }
        }
        if let Some(op) = wrote {
            apply_local(self, &op);
        }
        Ok(())
    }

    /// A meta written with its abstract left out (`PaperMeta::abstract_left_out`: from a
    /// `Library::papers` list entry) and no abstract typed in keeps the abstract the paper has,
    /// so saving a list entry's details back never clears it on every device. The flag is
    /// never written to the logs.
    fn with_abstract_kept(&self, kind: OpKind) -> OpKind {
        let keep = |paper: &str, mut meta: PaperMeta| {
            if meta.abstract_left_out {
                if meta.abstract_text.is_empty() {
                    if let Some(p) = self.state.papers.get(paper) {
                        meta.abstract_text = p.meta.abstract_text.clone();
                    }
                }
                meta.abstract_left_out = false;
            }
            meta
        };
        match kind {
            OpKind::SetMeta { paper, meta } => OpKind::SetMeta { meta: keep(&paper, meta), paper },
            OpKind::AddPaper { paper, meta } => OpKind::AddPaper { meta: keep(&paper, meta), paper },
            OpKind::AddProtectedPaper { paper, meta, keep_from_ai, no_lookups } => {
                OpKind::AddProtectedPaper { meta: keep(&paper, meta), paper, keep_from_ai, no_lookups }
            }
            k => k,
        }
    }

    /// Removes a paper's folder (after its `DeletePaper`), and its files from the cloud-only set.
    /// Only papers/<id> itself: nothing for an id that isn't one, and a folder that is a link to
    /// somewhere else loses the link, not what it points to.
    fn remove_paper_files(&mut self, id: &str) {
        if !store::is_paper_id(id) {
            return;
        }
        let dir = self.store.root.join("papers").join(id);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.file_type().is_symlink() => {
                let _ = std::fs::remove_file(&dir);
            }
            Ok(_) => {
                let _ = std::fs::remove_dir_all(&dir);
            }
            Err(_) => {}
        }
        let prefix = format!("papers/{id}/");
        self.store.remote.retain(|p| !p.starts_with(&prefix));
    }

    /// Writes the current key of each of these papers whose key isn't fixed yet as its own (when
    /// a key is first used: exported, copied, written to a .bib file).
    fn fix_keys(&mut self, ids: &[String]) -> Result<()> {
        let mut wrote = None;
        for id in ids {
            // a paper added protected keeps the key from its id, not written (`assign_cite_keys`)
            if self.state.fixed_keys.contains(id) || self.state.papers.get(id).is_some_and(|p| p.created_protected) {
                continue;
            }
            if let Some(key) = self.state.cite_keys.get(id).cloned() {
                wrote = Some(self.store.append(OpKind::SetCiteKey { paper: id.clone(), key })?);
            }
        }
        if let Some(op) = wrote {
            apply_local(self, &op);
        }
        Ok(())
    }
}

/// Enough details for a lasting citation key: an author and a year.
fn has_key_details(m: &PaperMeta) -> bool {
    !m.authors.is_empty() && !m.year().trim().is_empty()
}

/// Brings the in-memory state up to date after a local write: the same code path as for synced
/// changes (`Store::catch_up`), which reads only what was written since (this op, and anything
/// synced meanwhile) and applies it, or replays every log when it must.
fn apply_local(g: &mut Inner, _op: &store::Op) {
    // the write itself is done; if reading it in fails, the next refresh reads it
    let Inner { store, state, .. } = g;
    if let Err(e) = store.catch_up(state) {
        eprintln!("lunta: reading the library's logs again after a change failed: {e}");
    }
}

fn notes_text(st: &State, id: &str) -> String {
    st.annotations
        .get(id)
        .map(|m| m.values().map(|a| format!("{} {}", a.quote, a.note)).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

fn id_label(q: &index::QueryId) -> &'static str {
    match q {
        index::QueryId::Doi(_) => "DOI",
        index::QueryId::Pmid(_) => "PMID",
        index::QueryId::Pmcid(_) => "PMCID",
        index::QueryId::Arxiv(_) => "arXiv",
    }
}

fn paper_of(g: &Inner, id: &str) -> Paper {
    let files = g.files.get(id).copied().unwrap_or((false, false, false));
    let annotation_count = g.state.annotations.get(id).map(|m| m.len() as u32).unwrap_or(0);
    paper_from(g, id, &g.state.papers[id], files, annotation_count)
}

/// A paper from its state; `files`: (has PDF, has reading view, has narration).
fn paper_from(g: &Inner, id: &str, p: &store::PaperState, files: (bool, bool, bool), annotation_count: u32) -> Paper {
    Paper {
        id: id.to_string(),
        meta: p.meta.clone(),
        added: p.date_added(),
        modified: p.modified,
        has_pdf: files.0,
        has_epub: files.1,
        has_audio: files.2,
        read: p.read,
        starred: p.starred,
        must_read: p.must_read,
        collections: p.collections.iter().cloned().collect(),
        tags: p.tags.iter().cloned().collect(),
        annotation_count,
        cite_key: g.state.cite_keys.get(id).cloned().unwrap_or_default(),
        keep_from_ai: p.keep_from_ai,
        no_lookups: p.no_lookups,
    }
}

fn merge_meta(m: &mut PaperMeta, o: &PaperMeta) {
    macro_rules! f { ($($x:ident),*) => { $( if m.$x.is_empty() { m.$x = o.$x.clone(); } )* } }
    f!(title, authors, date, journal, volume, issue, pages, publisher, doi, pmid, pmcid, arxiv, url, abstract_text, keywords, license, work_type, series, accessed);
}

/// A paper put in the library by `Library::start_add`, or the one that was there already.
#[derive(uniffi::Record, Clone, Debug)]
pub struct AddStart {
    pub paper: Paper,
    /// It was in the library already: open it, nothing to look up.
    pub existing: bool,
}

/// How long a paper stays in Recently Deleted before `Library::purge_trash` deletes it for good.
pub const TRASH_DAYS: i64 = 30;
/// `TRASH_DAYS` in milliseconds.
pub const TRASH_MS: i64 = TRASH_DAYS * 24 * 60 * 60 * 1000;

/// An add another device started and hasn't touched for this long (10 minutes) is taken up by
/// the next device that opens the library (`Library::adds_to_resume`).
pub const ADD_STALE_MS: i64 = 10 * 60 * 1000;

/// An add to go on with (`Library::adds_to_resume`): the paper, and what it was added by.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct AddToResume {
    pub paper_id: String,
    pub input: String,
}

/// A web page's title until it is read: its site and path ("example.com/blog/a-post").
pub(crate) fn web_placeholder_title(url: &str) -> String {
    let s = url.trim();
    let rest = s.split_once("://").map(|(_, r)| r).unwrap_or(s);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest).trim_end_matches('/');
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let host = rest.split('/').next().unwrap_or(rest);
    let host = host.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map(|(h, _)| h).unwrap_or(host);
    let path = rest.splitn(2, '/').nth(1).unwrap_or("");
    let path = metadata::percent_decoded(path);
    if path.is_empty() { host.to_string() } else { format!("{host}/{path}") }
}

/// What an input says about its paper without asking anyone (see `metadata::placeholder`).
#[uniffi::export]
pub fn placeholder_meta(input: String) -> Option<PaperMeta> {
    metadata::placeholder(&input)
}

// ---- free functions exported to Swift ----

/// Looks up metadata for a DOI, PMID, PMCID, arXiv ID or a link containing one (blocking; call off the main thread).
/// Journal styles in the CSL catalogue whose name has every word of `query` (blocking: the
/// catalogue is downloaded into `cache_dir` the first time and then monthly).
#[uniffi::export]
pub fn csl_search(cache_dir: String, query: String, limit: u32) -> Result<Vec<csl::CslStyleHit>> {
    csl::search(&cache_dir, &query, limit as usize)
}

/// A reference-list entry for a paper given by its details alone (not in the library), in one of
/// the built-in styles: Markdown *italic* and **bold**, as `Library::citation`.
#[uniffi::export]
pub fn format_citation(meta: PaperMeta, style: model::CitationStyle) -> String {
    export::citation(&cited_paper("", meta), style)
}

/// The family name in an author's name as the citation styles read it: "Ludwig van Beethoven" →
/// "van Beethoven", "Langseth, Christoffer M." → "Langseth", "Warren J. Leonard." → "Leonard".
#[uniffi::export]
pub fn family_name(name: String) -> String {
    let clean = worktype::clean_authors(std::slice::from_ref(&name)).pop().unwrap_or(name);
    export::split_name(&clean).0
}

/// Why no AI model is given a paper kept away from AI, in the words every app shows.
#[uniffi::export]
pub fn kept_from_ai_message() -> String {
    "Keep Away from AI is on for this paper, so Lunta gives it to no AI model, on this device or online. To use AI with it, turn Keep Away from AI off in the paper's menu.".into()
}

/// Why nothing is looked up online for a paper added without online lookups, in the words every
/// app shows.
#[uniffi::export]
pub fn no_lookups_message() -> String {
    "This paper was added without online lookups, so Lunta looks nothing up for it: no details, PDFs, connected papers, update checks or recommendations.".into()
}

pub(crate) fn no_lookups_error() -> CoreError {
    CoreError::Invalid(no_lookups_message())
}

pub(crate) fn kept_from_ai_error() -> CoreError {
    CoreError::Invalid(kept_from_ai_message())
}

/// What an agent is told when it adds a paper kept away from AI: no more than that.
fn already_in_library() -> CoreError {
    CoreError::Invalid("This paper is already in the library.".into())
}

/// Adding a paper that is in the library already, kept away from AI or added without online
/// lookups (`protected_twin`): it isn't added again, and the person is told.
fn already_protected() -> CoreError {
    CoreError::Invalid(
        "This paper is already in your library, kept away from AI or added without online lookups, so it wasn't added again: open it there.".into(),
    )
}

impl Library {
    /// In the agent's view (`open_for_agent`): a paper kept away from AI has one of these
    /// identifiers (DOI, PubMed ID, PMCID, arXiv id; a web page's address). Always false in the apps.
    pub fn kept_from_ai_has(&self, meta: &PaperMeta) -> bool {
        let g = self.inner.lock().unwrap();
        if g.state.hidden_from_ai.is_empty() {
            return false;
        }
        let low = |s: &str| s.trim().to_lowercase();
        let doi = metadata::normalize_doi(&meta.doi);
        let (pmid, pmcid, arxiv) = (low(&meta.pmid), low(&meta.pmcid), low(&meta.arxiv));
        let url = if meta.doi.is_empty() && !meta.url.is_empty() { webmeta::url_key(&meta.url) } else { String::new() };
        g.state.hidden_from_ai.values().any(|h| {
            (!doi.is_empty() && metadata::normalize_doi(&h.doi) == doi)
                || (!pmid.is_empty() && low(&h.pmid) == pmid)
                || (!pmcid.is_empty() && low(&h.pmcid) == pmcid)
                || (!arxiv.is_empty() && low(&h.arxiv) == arxiv)
                || (!url.is_empty() && webmeta::url_key(&h.url) == url)
        })
    }

    /// These ids without the papers kept away from AI (for what a model is given).
    pub(crate) fn without_kept_from_ai(&self, ids: Vec<String>) -> Vec<String> {
        let g = self.inner.lock().unwrap();
        ids.into_iter().filter(|id| !g.state.papers.get(id).is_some_and(|p| p.keep_from_ai)).collect()
    }

    /// The library as an agent sees it (lunta-mcp and its command line): the papers kept away from
    /// AI are left out of everything, as if they weren't there (`State::hide_kept_from_ai`).
    pub fn open_for_agent(root: String, cache_dir: String, device_id: String) -> Result<Arc<Self>> {
        Self::open_with(root, cache_dir, device_id, true)
    }

    /// In the agent's view: why the library can't be used right now, if it can't. A change log
    /// is not on this device yet (an iCloud placeholder), so a paper kept away from AI on
    /// another device may be missing its lock here; or a damaged record is a lock whose paper
    /// can't be read. Checked before every answer (lunta-mcp), which then says the library is
    /// unavailable rather than answer without the lock.
    pub fn agent_unavailable(&self) -> Option<String> {
        let g = self.inner.lock().unwrap();
        if !g.store.hide_from_ai {
            return None;
        }
        if g.store.unread_logs() {
            return Some("Lunta's library is still syncing (a change log from another device isn't downloaded yet), so it can't be used here right now. Open Lunta so it finishes syncing, then try again.".into());
        }
        if g.store.protection_unreadable {
            return Some("A damaged record in Lunta's change logs may be a paper's Keep Away from AI, so the library can't be used here until it is repaired. Open Lunta to see the damaged records.".into());
        }
        None
    }

    fn open_with(root: String, cache_dir: String, device_id: String, hide_from_ai: bool) -> Result<Arc<Self>> {
        let mut store = Store::open(&PathBuf::from(&root), &device_id)?;
        store.hide_from_ai = hide_from_ai;
        let state = store.replay()?;
        let index = index::Index::open(&PathBuf::from(&cache_dir).join("index.sqlite"))?;
        // what names and DOIs are on OpenAlex, kept on this device (New for You asks once)
        foryou::gather::use_cache_dir(&PathBuf::from(&cache_dir));
        let lib = Library { inner: Mutex::new(Inner { store, state, index, cache: PathBuf::from(&cache_dir), files: Default::default(), ft_failed: Default::default(), index_behind: false, index_done: 0, index_total: 0 }), finishing: Default::default(), map_abstracts: Default::default() };
        let behind = lib.open_index()?;
        let lib = Arc::new(lib);
        if behind {
            let weak = Arc::downgrade(&lib);
            std::thread::spawn(move || catch_up_index(weak));
        }
        Ok(lib)
    }
}

/// A paper that exists only as details (cited in a document, not in the library).
pub(crate) fn cited_paper(id: &str, meta: PaperMeta) -> Paper {
    Paper {
        id: id.to_string(),
        meta,
        added: 0,
        modified: 0,
        has_pdf: false,
        has_epub: false,
        has_audio: false,
        read: false,
        starred: false,
        must_read: false,
        collections: vec![],
        tags: vec![],
        annotation_count: 0,
        cite_key: String::new(),
        keep_from_ai: false,
        no_lookups: false,
    }
}

/// The citation styles, in menu order.
#[uniffi::export]
pub fn citation_styles() -> Vec<model::CitationStyleInfo> {
    model::CitationStyle::ALL
        .into_iter()
        .map(|s| model::CitationStyleInfo { style: s, key: s.key().into(), name: s.name().into(), numeric: s.numeric() })
        .collect()
}

/// The style for a key ("apa", "vancouver", …); APA for an unknown key.
#[uniffi::export]
pub fn citation_style(key: String) -> model::CitationStyle {
    model::CitationStyle::from_key(&key).unwrap_or(model::CitationStyle::Apa)
}

/// A preprint server by its own name, without the host OpenAlex or Crossref add ("bioRxiv (Cold
/// Spring Harbor Laboratory)" → "bioRxiv"); any other name as it is.
#[uniffi::export]
pub fn preprint_server_name(name: String) -> String {
    journal::server_name(&name)
}

/// A journal's name as OpenAlex has it, for following it in New for You (network).
#[uniffi::export]
pub fn journal_name(query: String) -> Result<Option<String>> {
    metadata::journal_name(&query)
}

/// The OpenAlex API key every request to OpenAlex carries from now on ("" for none): with one,
/// Lunta has its own daily allowance instead of the one shared by everyone on the network.
#[uniffi::export]
pub fn set_openalex_key(key: String) {
    metadata::set_openalex_key(&key)
}

/// Asks OpenAlex for a free API key for this email address (the user's own; blocking). OpenAlex
/// emails a link to confirm it; the key works once confirmed (until then requests go without it).
#[uniffi::export]
pub fn request_openalex_key(email: String) -> Result<String> {
    metadata::request_openalex_key(&email)
}

/// The API key is waiting to be confirmed (its email's link not clicked yet).
#[uniffi::export]
pub fn openalex_key_pending() -> bool {
    metadata::openalex_key_pending()
}

/// "0000-0002-1825-0097" from an ORCID iD as typed or pasted, or "" when it isn't a valid one
/// (format and check digit).
#[uniffi::export]
pub fn normalize_orcid(input: String) -> String {
    metadata::normalize_orcid(&input).unwrap_or_default()
}

#[uniffi::export]
pub fn resolve_metadata(input: String) -> Result<PaperMeta> {
    metadata::resolve(&input)
}

/// Whether the input has a DOI, PubMed ID, PMCID or arXiv id in it (or is a link with one): what
/// `resolve_metadata` can look up. A title, or a plain web page's address, has none.
#[uniffi::export]
pub fn input_has_identifier(input: String) -> bool {
    metadata::has_identifier(&input)
}

/// A link that is a plain web page (no DOI, PubMed ID, PMCID or arXiv id in it): added as a web
/// page or blog post (`fetch_web_page`), unless the page itself declares a DOI.
#[uniffi::export]
pub fn is_web_link(input: String) -> bool {
    webmeta::is_web_link(&input)
}

/// Fetches a web page (one request, blocking) and reads it: its details as a web page or blog
/// post (read today), a DOI it declares (then add it as a paper by that), its main text for
/// the reading view (images as `lunta-image:N`, see `web_article_with_images`).
#[uniffi::export]
pub fn fetch_web_page(url: String) -> Result<webmeta::WebPage> {
    let (final_url, html) = webmeta::fetch(&url)?;
    Ok(webmeta::read(&html, &final_url, ""))
}

/// What the browser extension read off an article page (its citation_* tags), fit to keep when
/// Lunta can't look the paper up: the date as ISO ("2022 Jan 12", "May 15, 2023", "15 May 2023",
/// "2021/01/01"; dropped when it can't be read), the title and abstract without markup (a page's
/// abstract tag with its HTML in it, escaped or not), names and the journal trimmed.
#[uniffi::export]
pub fn clean_page_meta(meta: PaperMeta) -> PaperMeta {
    let text = |s: &str| metadata::strip_tags(s).trim().to_string();
    PaperMeta {
        title: text(&meta.title),
        authors: meta.authors.iter().map(|a| text(a)).filter(|a| !a.is_empty()).collect(),
        journal: text(&meta.journal),
        date: webmeta::iso_date(&meta.date),
        abstract_text: text(&meta.abstract_text),
        doi: meta.doi.trim().to_string(),
        pmid: meta.pmid.trim().to_string(),
        pmcid: meta.pmcid.trim().to_string(),
        arxiv: meta.arxiv.trim().to_string(),
        url: meta.url.trim().to_string(),
        ..meta
    }
}

/// Reads a web page's HTML as the browser has it (no network): see `fetch_web_page`.
#[uniffi::export]
pub fn read_web_page(html: String, url: String) -> webmeta::WebPage {
    webmeta::read(&html, &url, "")
}

/// A web page's chapter HTML with its images in: `files[N]` the image file for `lunta-image:N`
/// (in the book's images folder), None for one that couldn't be fetched (left out).
#[uniffi::export]
pub fn web_article_with_images(html: String, files: Vec<Option<String>>) -> String {
    webarticle::with_images(&html, &files)
}

/// Open-access PDF locations for a paper, best first (blocking).
#[uniffi::export]
pub fn find_pdf_candidates(meta: PaperMeta) -> Vec<metadata::PdfCandidate> {
    metadata::pdf_candidates(&meta)
}

/// Extracts a normalised DOI from any text, or "" if there is none.
#[uniffi::export]
pub fn extract_doi(text: String) -> String {
    metadata::doi_in(&text).unwrap_or_default()
}

/// Parses a BibTeX or RIS export (format detected from the content).
#[uniffi::export]
pub fn parse_import(text: String) -> Vec<import::ImportEntry> {
    import::parse_any(&text)
}

/// The reference at a link's destination in a PDF (the PDF view's citation card): `lines` are the
/// page's lines (and the next page's, for an entry cut off there), `page` from 0, `x` / `y` from
/// the top left of the page. None when there is no text there.
#[uniffi::export]
pub fn pdf_reference_at(lines: Vec<refcite::TextLine>, page: u32, x: Option<f64>, y: f64) -> Option<String> {
    refcite::reference_at(&lines, page, x, y)
}

/// Whether a citation ("[12]", a superscript number, "(Smith et al., 2020)") is at `offset`
/// (UTF-16) in a line of a PDF.
#[uniffi::export]
pub fn pdf_is_citation_at(text: String, offset: u32) -> bool {
    refcite::is_citation_at(&text, offset as usize)
}

/// The reference-list entry for the citation at `offset` (UTF-16) in `text`, from the PDF's lines
/// (all pages, in reading order).
#[uniffi::export]
pub fn pdf_reference_for_citation(lines: Vec<refcite::TextLine>, text: String, offset: u32) -> Option<String> {
    refcite::reference_for_citation(&lines, &text, offset as usize)
}

/// A PDF's reference list, one entry each, from its lines (all pages, in reading order): for
/// checking a paper's references when it has no reading view.
#[uniffi::export]
pub fn pdf_reference_list(lines: Vec<refcite::TextLine>) -> Vec<String> {
    refcite::reference_list(&lines)
}

/// A reference's DOI or arXiv number: printed in it, else found by Crossref's bibliographic search
/// when the match is plainly the same work (blocking). None when not found.
#[uniffi::export]
pub fn resolve_reference(text: String) -> Result<Option<refcite::ReferenceIds>> {
    refcite::resolve_reference(&text)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod protected_tests;
#[cfg(test)]
mod speed_tests;
#[cfg(test)]
mod catch_up_tests;
#[cfg(test)]
mod index_tests;
