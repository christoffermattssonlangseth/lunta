//! Lunta for Windows and Linux (and macOS, for testing): a Tauri shell around the Rust core.
//!
//! The core (`../../core`, crate lunta-core) is called directly, not through UniFFI. The web
//! frontend (../src) talks to it through the commands below. Reading views are served by the
//! `lunta` URI scheme: `lunta://localhost/epub/<paper>/<file>` (http://lunta.localhost/… on
//! Windows) serves the unpacked EPUB, with the apps' reader scripts injected into the continuous
//! document, and `/reader/<file>` serves those scripts. The browser extension talks to the app
//! on 127.0.0.1:47480 (`extension`).

mod add;
mod agents;
mod ai;
mod backup;
mod bibfiles;
mod checks;
mod citeapi;
mod citecerts;
mod citeserver;
mod citesetup;
mod claims;
mod comments;
mod citationmap;
mod connected;
#[cfg(all(debug_assertions, target_os = "macos"))]
mod devsnap;
mod drivesync;
mod explain;
mod tokenvault;
mod pdfcite;
mod extension;
mod pairing;
mod foryou;
mod importer;
mod launch;
mod listen;
/// Recognize Text for scanned PDFs (ocr_windows on Windows, ocr_tesseract on Linux).
mod ocr;
mod ocr_tesseract;
#[cfg(windows)]
mod ocr_windows;
mod positions;
mod settings;
mod smart;
mod pdfmarks;
mod statcheck;
mod texresolve;
mod tidy;
mod updates;

use lunta_core::model::{Annotation, AnnotationKind, CitationStyle, FileKind, Paper, PaperFilter, PaperMeta, SortKey};
use lunta_core::Library;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::http::{header, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, State};

struct OpenLibrary {
    last_restore: Option<(String, lunta_core::backup::RestoreReport)>,
    lib: Arc<Library>,
    root: PathBuf,
}

pub struct AppState {
    config_dir: PathBuf,
    cache_root: PathBuf,
    settings: Mutex<settings::Settings>,
    open: Mutex<Option<OpenLibrary>>,
    /// paper id -> folder its EPUB was unpacked into (what the lunta:// scheme may serve)
    books: Mutex<HashMap<String, PathBuf>>,
    open_error: Mutex<Option<String>>,
}

impl AppState {
    fn lib(&self) -> Result<Arc<Library>, String> {
        self.open.lock().unwrap().as_ref().map(|o| o.lib.clone()).ok_or_else(|| "No library is open.".to_string())
    }
    fn root(&self) -> Result<PathBuf, String> {
        self.open.lock().unwrap().as_ref().map(|o| o.root.clone()).ok_or_else(|| "No library is open.".to_string())
    }
    fn device(&self) -> String {
        self.settings.lock().unwrap().device_id.clone()
    }

    /// Opens a library folder; the search index lives in this install's cache, one per library.
    fn open_library(&self, root: &Path) -> Result<(), String> {
        if !root.is_dir() {
            return Err(format!("{} is not a folder.", root.display()));
        }
        let mut h: u64 = 1469598103934665603; // FNV-1a of the path: a stable cache folder name
        for b in root.to_string_lossy().bytes() {
            h = (h ^ b as u64).wrapping_mul(1099511628211);
        }
        let cache = self.cache_root.join("libraries").join(format!("{h:016x}"));
        std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let lib = Library::open(root.to_string_lossy().to_string(), cache.to_string_lossy().to_string(), self.device()).map_err(|e| e.to_string())?;
        // full texts into the search index, in the background (files may still be syncing)
        let bg = lib.clone();
        std::thread::spawn(move || while matches!(bg.index_fulltext(20), Ok(n) if n > 0) {});
        *self.open.lock().unwrap() = Some(OpenLibrary { lib, root: root.to_path_buf(), last_restore: None });
        // tells lunta-mcp (the AI agent server shipped with the app) which library is open; on a Mac
        // the Mac app does this, and this app is only a development build there
        #[cfg(not(target_os = "macos"))]
        {
            lunta_core::agent_home::publish_library_root(root);
            lunta_core::agent_home::publish_remote_files(root, &[]);
        }
        self.books.lock().unwrap().clear();
        Ok(())
    }
}

type R<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// ---- what the frontend sees ----

#[derive(Serialize)]
struct PaperDto {
    id: String,
    meta: PaperMeta,
    year: String,
    added: i64,
    has_pdf: bool,
    has_epub: bool,
    read: bool,
    starred: bool,
    must_read: bool,
    collections: Vec<String>,
    tags: Vec<String>,
    annotation_count: u32,
    cite_key: String,
    has_audio: bool,
    keep_from_ai: bool,
    no_lookups: bool,
}

impl From<Paper> for PaperDto {
    fn from(p: Paper) -> Self {
        PaperDto {
            year: p.meta.year(),
            id: p.id,
            meta: p.meta,
            added: p.added,
            has_pdf: p.has_pdf,
            has_epub: p.has_epub,
            read: p.read,
            starred: p.starred,
            must_read: p.must_read,
            collections: p.collections,
            tags: p.tags,
            annotation_count: p.annotation_count,
            cite_key: p.cite_key,
            has_audio: p.has_audio,
            keep_from_ai: p.keep_from_ai,
            no_lookups: p.no_lookups,
        }
    }
}

#[derive(Serialize)]
struct Row {
    paper: PaperDto,
    snippet: String,
}

/// A paper in Recently Deleted: when it was deleted, and when it is deleted for good (Unix ms).
#[derive(Serialize)]
struct TrashedDto {
    paper: PaperDto,
    trashed_at: i64,
    purge_at: i64,
}

#[derive(Serialize)]
struct Info {
    library: Option<String>,
    opened: bool,
    error: Option<String>,
    device_id: String,
    device_label: String,
    /// "drive" (synced through the Drive API, drivesync.rs) or "folder"
    storage: String,
}

#[derive(Serialize)]
struct Folder {
    id: String,
    name: String,
    parent: Option<String>,
    paper_count: u32,
}

#[derive(Serialize)]
struct Sidebar {
    all: usize,
    starred: usize,
    must_read: usize,
    unread: usize,
    /// Papers in Recently Deleted.
    trashed: usize,
    remakes: HashMap<String, String>,
    folders: Vec<Folder>,
    tags: Vec<String>,
    smart: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct Source {
    kind: String,
    #[serde(default)]
    id: Option<String>,
}

fn sort_key(s: &str) -> SortKey {
    match s {
        "year" => SortKey::Year,
        "title" => SortKey::Title,
        "author" => SortKey::FirstAuthor,
        _ => SortKey::Added,
    }
}

// ---- library ----

#[tauri::command]
fn app_info(state: State<AppState>) -> Info {
    let s = state.settings.lock().unwrap().clone();
    let open = state.open.lock().unwrap().as_ref().map(|o| o.root.to_string_lossy().to_string());
    Info {
        storage: if s.in_drive() { "drive".into() } else { "folder".into() },
        library: if s.in_drive() { open } else { s.library },
        opened: state.open.lock().unwrap().is_some(),
        error: state.open_error.lock().unwrap().clone(),
        device_id: s.device_id,
        device_label: settings::device_label().into(),
    }
}

/// Uses a folder as the library (made if it doesn't exist) and remembers it.
#[tauri::command]
async fn choose_library(app: AppHandle, state: State<'_, AppState>, path: String) -> R<()> {
    let root = PathBuf::from(path.trim());
    if root.as_os_str().is_empty() {
        return Err("Choose a folder first.".into());
    }
    if !root.exists() {
        std::fs::create_dir_all(&root).map_err(err)?;
    }
    state.open_library(&root)?;
    let _ = app.emit("library-opened", ());
    *state.open_error.lock().unwrap() = None;
    {
        let mut s = state.settings.lock().unwrap();
        s.library = Some(root.to_string_lossy().to_string());
        // a folder chosen here is the library from now on, also after a library in Google Drive
        s.storage = Some("folder".into());
        settings::save(&state.config_dir, &s).map_err(err)?;
    }
    app.state::<drivesync::DriveSync>().attach(&app);
    Ok(())
}


/// Picks up changes synced from other devices. True if anything changed. (Recently Deleted isn't
/// emptied by itself: a device that hadn't synced yet could delete a paper put back on another.)
#[tauri::command]
async fn refresh(state: State<'_, AppState>) -> R<bool> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || -> R<bool> {
        lib.refresh().map_err(err)
    })
    .await
    .map_err(err)?
}

/// Damaged records in the library's change logs ({log, line}), as of the last refresh (core log_problems).
#[tauri::command]
async fn log_problems(state: State<'_, AppState>) -> R<Vec<lunta_core::model::LogProblem>> {
    Ok(state.lib()?.log_problems())
}

#[tauri::command]
async fn sidebar(state: State<'_, AppState>) -> R<Sidebar> {
    let lib = state.lib()?;
    let every = lib.papers(PaperFilter::default(), SortKey::Added);
    let folders = lib
        .collections()
        .into_iter()
        .map(|c| Folder { id: c.id, name: c.name, parent: c.parent, paper_count: c.paper_count })
        .collect();
    let smart = smart::load(&state.root()?).into_iter().map(|f| (f.id, f.name)).collect();
    Ok(Sidebar {
        all: every.len(),
        starred: every.iter().filter(|p| p.starred).count(),
        must_read: every.iter().filter(|p| p.must_read).count(),
        unread: every.iter().filter(|p| !p.read).count(),
        trashed: lib.trashed_papers().len(),
        remakes: lib.pending_reading_view_remakes(),
        folders,
        tags: lib.tags(),
        smart,
    })
}

#[derive(Serialize)]
struct SearchProgress {
    done: u32,
    total: u32,
}

#[tauri::command]
async fn search_progress(state: State<'_, AppState>) -> R<Option<SearchProgress>> {
    Ok(state.lib()?.search_progress().map(|p| SearchProgress { done: p.done, total: p.total }))
}

/// The paper list for a sidebar place, optionally narrowed by a full-text search.
#[tauri::command]
async fn list(state: State<'_, AppState>, source: Source, query: String, sort: String) -> R<Vec<Row>> {
    let lib = state.lib()?;
    let root = state.root()?;
    tauri::async_runtime::spawn_blocking(move || {
        let sort = sort_key(&sort);
        let mut filter = PaperFilter::default();
        let id = source.id.clone().unwrap_or_default();
        let base: Vec<Paper> = match source.kind.as_str() {
            "smart" => match smart::load(&root).into_iter().find(|f| f.id == id) {
                Some(f) => smart::papers(&f, &lib, sort),
                None => vec![],
            },
            kind => {
                match kind {
                    "starred" => filter.starred_only = true,
                    "must_read" => filter.must_read_only = true,
                    "unread" => filter.unread_only = true,
                    "folder" => filter.collection = Some(id),
                    "tag" => filter.tag = Some(id),
                    _ => {}
                }
                lib.papers(filter, sort)
            }
        };
        let q = query.trim();
        if q.is_empty() {
            return Ok(base.into_iter().map(|p| Row { paper: p.into(), snippet: String::new() }).collect());
        }
        // searched among this view's papers (the library's best 300, filtered after, missed
        // lower-ranked matches in a folder or tag)
        let hits = if source.kind == "all" {
            lib.search(q.to_string(), 300).map_err(err)?
        } else {
            lib.search_among(q.to_string(), 300, base.iter().map(|p| p.id.clone()).collect()).map_err(err)?
        };
        Ok(hits.into_iter().map(|h| Row { paper: h.paper.into(), snippet: h.snippet }).collect())
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn smart_folders(state: State<'_, AppState>) -> R<Vec<smart::SmartFolder>> {
    Ok(smart::load(&state.root()?))
}

#[tauri::command]
async fn save_smart_folder(state: State<'_, AppState>, folder: smart::SmartFolder) -> R<String> {
    let root = state.root()?;
    let mut folder = folder;
    if folder.id.is_empty() {
        folder.id = uuid::Uuid::new_v4().to_string().to_uppercase();
    }
    smart::save(&root, folder.clone())?;
    Ok(folder.id)
}

#[tauri::command]
async fn delete_smart_folder(state: State<'_, AppState>, id: String) -> R<()> {
    smart::delete(&state.root()?, &id)
}

/// How many papers a smart folder's rules match right now (the editor's live count).
#[tauri::command]
async fn smart_count(state: State<'_, AppState>, folder: smart::SmartFolder) -> R<usize> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || smart::papers(&folder, &lib, SortKey::Added).len()).await.map_err(err)
}

#[tauri::command]
async fn update_meta(state: State<'_, AppState>, id: String, meta: PaperMeta) -> R<()> {
    if meta.title.trim().is_empty() {
        return Err("A paper needs a title.".into());
    }
    state.lib()?.update_meta(id, meta).map_err(err)
}

/// Looks a DOI (or any identifier the adder takes) up online, for "Fill in from the DOI".
#[tauri::command]
async fn lookup_meta(input: String) -> R<PaperMeta> {
    tauri::async_runtime::spawn_blocking(move || lunta_core::resolve_metadata(input).map_err(err)).await.map_err(err)?
}

#[tauri::command]
async fn paper(state: State<'_, AppState>, id: String) -> R<Option<PaperDto>> {
    Ok(state.lib()?.paper(id).map(Into::into))
}

#[tauri::command]
async fn set_read(state: State<'_, AppState>, id: String, read: bool) -> R<()> {
    state.lib()?.set_read(id, read).map_err(err)
}

#[tauri::command]
async fn set_starred(state: State<'_, AppState>, id: String, starred: bool) -> R<()> {
    state.lib()?.set_starred(id, starred).map_err(err)
}

/// On (marking it unread) or off the Must Read list.
#[tauri::command]
async fn set_must_read(state: State<'_, AppState>, id: String, must_read: bool) -> R<()> {
    state.lib()?.set_must_read(id, must_read).map_err(err)
}

/// Keep Away from AI, on every device: agents (lunta-mcp) don't see the paper at all, and the
/// app's own on-device model isn't given it either (Ask and the Summary card refuse it).
#[tauri::command]
async fn set_keep_from_ai(state: State<'_, AppState>, id: String, keep: bool) -> R<()> {
    state.lib()?.set_keep_from_ai(id, keep).map_err(err)
}

/// Opening a paper marks it read but keeps it on the Must Read list.
#[tauri::command]
async fn mark_opened(state: State<'_, AppState>, id: String) -> R<()> {
    state.lib()?.mark_opened(id).map_err(err)
}

#[tauri::command]
async fn set_tag(state: State<'_, AppState>, id: String, tag: String, present: bool) -> R<()> {
    state.lib()?.set_tag(id, tag, present).map_err(err)
}

#[tauri::command]
async fn set_membership(state: State<'_, AppState>, folder: String, id: String, present: bool) -> R<()> {
    state.lib()?.set_membership(folder, id, present).map_err(err)
}

#[tauri::command]
async fn create_folder(state: State<'_, AppState>, name: String, parent: Option<String>) -> R<String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Give the folder a name.".into());
    }
    Ok(state.lib()?.create_collection(name, parent).map_err(err)?.id)
}

#[tauri::command]
async fn rename_folder(state: State<'_, AppState>, id: String, name: String) -> R<()> {
    state.lib()?.rename_collection(id, name.trim().to_string()).map_err(err)
}

#[tauri::command]
async fn move_folder(state: State<'_, AppState>, id: String, parent: Option<String>) -> R<()> {
    state.lib()?.move_collection(id, parent).map_err(err)
}

#[tauri::command]
async fn delete_folder(state: State<'_, AppState>, id: String) -> R<()> {
    state.lib()?.delete_collection(id).map_err(err)
}

/// Moves a paper to Recently Deleted (on every device), its files kept until it is deleted for good.
#[tauri::command]
async fn delete_paper(state: State<'_, AppState>, id: String) -> R<()> {
    state.books.lock().unwrap().remove(&id);
    state.lib()?.delete_paper(id).map_err(err)
}

/// Recently Deleted, the latest first.
#[tauri::command]
async fn trashed_papers(state: State<'_, AppState>) -> R<Vec<TrashedDto>> {
    Ok(state
        .lib()?
        .trashed_papers()
        .into_iter()
        .map(|t| TrashedDto { paper: t.paper.into(), trashed_at: t.trashed_at, purge_at: t.purge_at })
        .collect())
}

/// One change an AI agent made (Agent Changes; `lunta_core::agent_changes`).
#[derive(Serialize)]
struct AgentChangeDto {
    id: String,
    at: i64,
    paper_id: String,
    paper_title: String,
    kind: String,
    summary: String,
    before: String,
    after: String,
    /// "can_undo", "undone", "changed_since", "cant_undo"
    state: &'static str,
}

#[derive(Serialize)]
struct AgentRunDto {
    id: String,
    agent: String,
    start: i64,
    end: i64,
    summary: String,
    changes: Vec<AgentChangeDto>,
    can_undo: bool,
}

#[derive(Serialize)]
struct AgentUndoDto {
    undone: Vec<String>,
    /// (summary, reason) of each change left as it is
    skipped: Vec<(String, String)>,
}

impl From<lunta_core::agent_changes::AgentUndoResult> for AgentUndoDto {
    fn from(r: lunta_core::agent_changes::AgentUndoResult) -> Self {
        AgentUndoDto { undone: r.undone, skipped: r.skipped.into_iter().map(|s| (s.summary, s.reason)).collect() }
    }
}

/// What AI agents changed in the library, in runs, the newest first.
#[tauri::command]
async fn agent_changes(state: State<'_, AppState>) -> R<Vec<AgentRunDto>> {
    use lunta_core::agent_changes::AgentChangeState as S;
    let runs = state.lib()?.agent_changes(100).map_err(err)?;
    Ok(runs
        .into_iter()
        .map(|r| AgentRunDto {
            id: r.id,
            agent: r.agent,
            start: r.start,
            end: r.end,
            summary: r.summary,
            can_undo: r.can_undo,
            changes: r
                .changes
                .into_iter()
                .map(|c| AgentChangeDto {
                    id: c.id,
                    at: c.at,
                    paper_id: c.paper_id,
                    paper_title: c.paper_title,
                    kind: c.kind,
                    summary: c.summary,
                    before: c.before,
                    after: c.after,
                    state: match c.state {
                        S::CanUndo => "can_undo",
                        S::Undone => "undone",
                        S::ChangedSince => "changed_since",
                        S::CantUndo => "cant_undo",
                    },
                })
                .collect(),
        })
        .collect())
}

/// Undoes agent changes (one, or a run's), writing what was before as this device.
#[tauri::command]
async fn undo_agent_changes(state: State<'_, AppState>, ids: Vec<String>) -> R<AgentUndoDto> {
    state.lib()?.undo_agent_changes(ids).map(AgentUndoDto::from).map_err(err)
}

#[tauri::command]
async fn undo_agent_run(state: State<'_, AppState>, id: String) -> R<AgentUndoDto> {
    state.lib()?.undo_agent_run(id).map(AgentUndoDto::from).map_err(err)
}

/// Puts a paper back from Recently Deleted, as it was.
#[tauri::command]
async fn restore_paper(state: State<'_, AppState>, id: String) -> R<PaperDto> {
    state.lib()?.restore_paper(id).map(PaperDto::from).map_err(err)
}

/// Deletes a paper for good, its files too, on every device (Recently Deleted's Delete Now).
#[tauri::command]
async fn delete_paper_now(state: State<'_, AppState>, id: String) -> R<()> {
    state.books.lock().unwrap().remove(&id);
    state.lib()?.delete_paper_now(id).map_err(err)
}

/// Reference text in a citation style (CitationStyle keys: apa, harvard, …), or BibTeX / RIS, or
/// `\cite{key1,key2}` ("latex").
#[tauri::command]
async fn cite(state: State<'_, AppState>, ids: Vec<String>, style: String) -> R<String> {
    let lib = state.lib()?;
    let one = |s: CitationStyle| ids.iter().filter_map(|i| lib.citation(i.clone(), s)).collect::<Vec<_>>().join("\n\n");
    Ok(match style.as_str() {
        "bibtex" => lib.export_bibtex(ids),
        "latex" => lib.latex_cite(ids),
        "ris" => lib.export_ris(ids),
        other => one(CitationStyle::from_key(other).ok_or(format!("unknown style {other}"))?),
    })
}

/// Copy with Citation: “quote” (Smith et al., 2021), and the paper's lunta:// link on the next line
/// (with the highlight, when `annotation` is one's id; core quote_with_citation).
#[tauri::command]
async fn quote_with_citation(state: State<'_, AppState>, id: String, quote: String, annotation: String) -> R<String> {
    let lib = state.lib()?;
    lib.quote_with_citation(id, quote, annotation).ok_or_else(|| "That paper isn't in the library.".to_string())
}

/// The .bib files kept up to date on this device: "*" (all papers) or folder id -> path; CSL-JSON
/// files under "csl:" + the source (`bibfiles::CSL_PREFIX`).
#[tauri::command]
async fn bib_files(state: State<'_, AppState>) -> R<std::collections::BTreeMap<String, String>> {
    Ok(state.settings.lock().unwrap().bib_files.clone())
}

/// Keeps a .bib file for a folder ("*": all papers) up to date at `path`, or stops (no path);
/// with a path, writes it now.
#[tauri::command]
async fn set_bib_file(state: State<'_, AppState>, source: String, path: Option<String>) -> R<()> {
    {
        let mut s = state.settings.lock().unwrap();
        match &path {
            Some(p) => s.bib_files.insert(source.clone(), p.clone()),
            None => s.bib_files.remove(&source),
        };
        settings::save(&state.config_dir, &s).map_err(err)?;
    }
    if path.is_some() {
        update_bib_files(state).await?;
    }
    Ok(())
}

/// Rewrites the linked .bib files whose text changed; returns problems (source -> message).
#[tauri::command]
async fn update_bib_files(state: State<'_, AppState>) -> R<std::collections::BTreeMap<String, String>> {
    let links = state.settings.lock().unwrap().bib_files.clone();
    if links.is_empty() {
        return Ok(Default::default());
    }
    let lib = state.lib()?;
    Ok(bibfiles::update_all(&lib, &links))
}

/// The notes folder kept up to date on this device (Keep Notes Folder Updated…), if any.
#[tauri::command]
async fn notes_folder(state: State<'_, AppState>) -> R<Option<String>> {
    Ok(state.settings.lock().unwrap().notes_folder.clone())
}

/// Keeps a notes folder (one Markdown file per paper, core notesfolder.rs) at `path`, or stops
/// (no path); with a path, writes it now.
#[tauri::command]
async fn set_notes_folder(state: State<'_, AppState>, path: Option<String>) -> R<()> {
    {
        let mut s = state.settings.lock().unwrap();
        s.notes_folder = path.clone();
        settings::save(&state.config_dir, &s).map_err(err)?;
    }
    if path.is_some() {
        let r = update_notes_folder(state).await?;
        if !r.is_empty() {
            return Err(r);
        }
    }
    Ok(())
}

/// Rewrites the notes folder's files that changed (none when no folder is kept); returns the
/// problem, or "" when all went well.
#[tauri::command]
async fn update_notes_folder(state: State<'_, AppState>) -> R<String> {
    let Some(dir) = state.settings.lock().unwrap().notes_folder.clone() else { return Ok(String::new()) };
    let lib = state.lib()?;
    let r = tauri::async_runtime::spawn_blocking(move || lib.update_notes_folder(dir, None)).await.map_err(err)?;
    Ok(if !r.problem.is_empty() {
        r.problem
    } else if !r.skipped.is_empty() {
        format!("Not updated, because the “## My notes” line was taken out: {}", r.skipped.join(", "))
    } else {
        String::new()
    })
}

/// Settings › Browser Extension…: the browsers paired with the extension endpoint (extension.rs).
#[tauri::command]
fn extension_pairings(app: AppHandle) -> Vec<serde_json::Value> {
    extension::pairings(&app)
        .list()
        .into_iter()
        .map(|p| serde_json::json!({"id": p.id, "browser": p.browser, "added": p.added}))
        .collect()
}

/// Pair Browser Extension…: the code to type in the extension (the one shown, if still valid).
#[tauri::command]
fn extension_pair_begin(app: AppHandle) -> Result<pairing::Shown, String> {
    extension::pairings(&app).begin("", true).map_err(|e| e.message())
}

#[tauri::command]
fn extension_pair_cancel(app: AppHandle) {
    extension::pairings(&app).cancel()
}

/// Unpair: that browser's key no longer opens the library (it shows Pair with Lunta again).
#[tauri::command]
fn extension_unpair(app: AppHandle, id: String) -> bool {
    extension::pairings(&app).unpair(&id)
}

/// Changes a paper's citation key (checked: BibTeX-safe characters, unique); returns it as stored.
#[tauri::command]
async fn set_cite_key(state: State<'_, AppState>, id: String, key: String) -> R<String> {
    state.lib()?.set_cite_key(id, key).map_err(err)
}

// ---- adding papers and files ----

fn logger(app: &AppHandle) -> add::Logger {
    let app = app.clone();
    add::Logger(Arc::new(move |m: &str| {
        let _ = app.emit("status", m.to_string());
    }))
}

#[derive(Serialize)]
struct AddResult {
    paper: PaperDto,
    note: Option<String>,
    /// It was in the library already.
    existing: bool,
    /// Its details, PDF and reading view are on their way ("adding" events).
    adding: bool,
}

#[derive(Serialize)]
struct AddedPdf {
    paper: PaperDto,
    note: Option<String>,
    kept_other_pdf: bool,
}

/// A PDF opened or dropped on the library. As for a PDF from the browser extension,
/// a paper with the same DOI keeps any PDF it already has.
#[tauri::command]
async fn add_pdf(app: AppHandle, state: State<'_, AppState>, path: String) -> R<AddedPdf> {
    let lib = state.lib()?;
    let progress = Arc::new(add::Progress(logger(&app)));
    let added = tauri::async_runtime::spawn_blocking(move || lib.add_from_pdf(path, Some(progress))).await.map_err(err)?.map_err(err)?;
    state.books.lock().unwrap().remove(&added.paper.id);
    Ok(AddedPdf { paper: added.paper.into(), note: added.note, kept_other_pdf: added.kept_other_pdf })
}

/// Add PDF Without Online Lookups…: a new paper from a PDF, kept away from AI, nothing about it
/// looked up online, now or later (`Library::add_protected_from_pdf`).
#[tauri::command]
async fn add_protected_pdf(app: AppHandle, state: State<'_, AppState>, path: String) -> R<AddResult> {
    let lib = state.lib()?;
    let log = logger(&app);
    tauri::async_runtime::spawn_blocking(move || {
        log.say("Adding the PDF without online lookups…");
        lib.add_protected_from_pdf(path, true, None).map(|a| AddResult { paper: a.paper.into(), note: a.note, existing: false, adding: false }).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Add a Paper…: by an id, a link (to an article or a web page) or a title, in the library at
/// once (the rest in the background, `add::start`).
#[tauri::command]
async fn add_paper(app: AppHandle, state: State<'_, AppState>, input: String) -> R<AddResult> {
    let lib = state.lib()?;
    let log = logger(&app);
    tauri::async_runtime::spawn_blocking(move || {
        if let Some((paper, existing)) = add::start(&app, &lib, &input, None)? {
            return Ok(AddResult { paper: paper.into(), note: None, existing, adding: !existing });
        }
        add::add(&lib, &input, &log).map(|a| AddResult { paper: a.paper.into(), note: a.note, existing: false, adding: false })
    })
    .await
    .map_err(err)?
}

/// Retry on a paper whose details couldn't be found when it was added: by what it was added by
/// (kept in the library), else `input`.
#[tauri::command]
async fn retry_add(app: AppHandle, state: State<'_, AppState>, id: String, input: String) -> R<()> {
    let lib = state.lib()?;
    let input = lib.pending_add(id.clone()).map(|a| a.input).filter(|i| !i.is_empty()).unwrap_or(input);
    add::finish(app, lib, id, input);
    Ok(())
}

#[derive(Serialize)]
struct PendingAdds {
    /// Adds cut short when the app was closed, going on now ("adding" events follow).
    resumed: Vec<String>,
    /// Papers whose details couldn't be found when they were added, and why (Retry).
    problems: HashMap<String, String>,
}

/// At start (and when another library is opened): adds the app was closed in the middle of go
/// on (`Library::adds_to_resume`), and the papers whose details weren't found keep their Retry.
#[tauri::command]
fn resume_adds(app: AppHandle, state: State<'_, AppState>) -> R<PendingAdds> {
    let lib = state.lib()?;
    let mut resumed = vec![];
    for a in lib.adds_to_resume() {
        resumed.push(a.paper_id.clone());
        add::finish(app.clone(), lib.clone(), a.paper_id, a.input);
    }
    Ok(PendingAdds { resumed, problems: lib.add_problems() })
}

#[derive(Serialize)]
struct CiteResult {
    /// the paper in the library (found or just added)
    id: Option<String>,
    /// what the citation card's button says now
    label: String,
}

/// The paper with this DOI or arXiv number, if it is in the library (no network).
fn paper_in_library(lib: &Library, doi: &str, arxiv: &str) -> Option<String> {
    let key = if doi.is_empty() { format!("10.48550/arXiv.{arxiv}") } else { doi.to_string() };
    if !doi.is_empty() || !arxiv.is_empty() {
        if let Some(p) = lib.find_by_doi(key) {
            return Some(p.id);
        }
    }
    if !arxiv.is_empty() {
        return lib.papers(PaperFilter::default(), SortKey::Added).into_iter().find(|p| p.meta.arxiv.starts_with(arxiv)).map(|p| p.id);
    }
    None
}

/// The citation card's "Add to Lunta" (lunta://cite?doi=…|arxiv=…, or ?ref=<the reference's
/// text> when it has neither: its DOI is looked up by Crossref's bibliographic search): the paper
/// if it is already in the library, else it is added like "Add a Paper…" does: in the library at
/// once, its details, PDF and reading view in the background (`add::start`, "adding" events), so
/// the card answers at once and the add goes on when the card or the reader is closed
/// (LibraryModel.paperForCitation in apple/Shared/ExternalLinks.swift).
#[tauri::command]
async fn cite_paper(app: AppHandle, state: State<'_, AppState>, doi: String, arxiv: String, reference: Option<String>) -> R<CiteResult> {
    let lib = state.lib()?;
    let log = logger(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let (mut doi, mut arxiv) = (doi.trim().to_string(), arxiv.trim().to_string());
        let done = |id: Option<String>, label: &str| CiteResult { id, label: label.to_string() };
        let reference = reference.unwrap_or_default();
        if doi.is_empty() && arxiv.is_empty() && !reference.trim().is_empty() {
            match lunta_core::refcite::resolve_reference(&reference) {
                Ok(Some(ids)) => (doi, arxiv) = (ids.doi, ids.arxiv),
                _ => return done(None, "Couldn\u{2019}t find its DOI"),
            }
        }
        if doi.is_empty() && arxiv.is_empty() {
            return done(None, "Nothing to add");
        }
        if let Some(id) = paper_in_library(&lib, &doi, &arxiv) {
            return done(Some(id), "In your library");
        }
        let input = if doi.is_empty() { format!("arXiv:{arxiv}") } else { doi };
        match add::start(&app, &lib, &input, None) {
            Ok(Some((paper, true))) => done(Some(paper.id), "In your library"),
            Ok(Some((paper, false))) => done(Some(paper.id), "Added to your library"),
            // (not a paper's id after all: looked up first)
            Ok(None) => match add::add(&lib, &input, &log) {
                Ok(a) => done(Some(a.paper.id), "Added to your library"),
                Err(_) => done(None, "Couldn\u{2019}t add it"),
            },
            Err(_) => done(None, "Couldn\u{2019}t add it"),
        }
    })
    .await
    .map_err(err)
}

#[tauri::command]
async fn attach_pdf(app: AppHandle, state: State<'_, AppState>, id: String, path: String) -> R<Option<String>> {
    let lib = state.lib()?;
    let log = logger(&app);
    state.books.lock().unwrap().remove(&id);
    tauri::async_runtime::spawn_blocking(move || add::attach_pdf(&lib, &id, Path::new(&path), &log)).await.map_err(err)?
}

/// What replacing the paper's PDF with the file at `path` would do to the highlights and
/// drawings made in it: the "Replace PDF?" question's message (the core's `pdf_replace_impact`).
#[tauri::command]
async fn pdf_replace_warning(state: State<'_, AppState>, id: String, path: String) -> R<String> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || lib.pdf_replace_impact(id, std::fs::read(&path).ok()).warning).await.map_err(err)
}

#[tauri::command]
async fn make_reading_view(app: AppHandle, state: State<'_, AppState>, id: String, request: Option<String>) -> R<()> {
    let lib = state.lib()?;
    let log = logger(&app);
    state.books.lock().unwrap().remove(&id);
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(token) = &request {
            if lib.pending_reading_view_remakes().get(&id) != Some(token) {
                return Err("This reading view request is no longer pending.".into());
            }
        }
        // made from the PDF when nothing better is found: a PDF only in Google Drive comes down first
        drivesync::ensure_local(&app, &id, &[FileKind::Pdf])?;
        if let Some(token) = request {
            return lib.make_requested_reading_view(id, token).map_err(err);
        }
        add::make_reading_view(&lib, &id, &log)
    })
    .await
    .map_err(err)?
}

/// The paper's PDF is a scanned image with no text layer (or almost none): Recognize Text is
/// offered for it. False when the PDF is only in Google Drive (it is checked once it is here).
#[tauri::command]
async fn pdf_is_scanned(state: State<'_, AppState>, id: String) -> R<bool> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || lib.pdf_needs_text_recognition(id)).await.map_err(err)
}

/// Recognize Text: the scanned PDF's pages read on this computer, then its reading view made
/// from their text (ocr.rs). Progress comes as "status" events.
#[tauri::command]
async fn recognize_text(app: AppHandle, state: State<'_, AppState>, id: String) -> R<()> {
    let lib = state.lib()?;
    let log = logger(&app);
    state.books.lock().unwrap().remove(&id);
    tauri::async_runtime::spawn_blocking(move || {
        drivesync::ensure_local(&app, &id, &[FileKind::Pdf])?;
        ocr::recognize_text(&lib, &id, &log)
    })
    .await
    .map_err(err)?
}

/// Looks for an open-access PDF and attaches it. Returns where it came from, if found.
#[tauri::command]
async fn find_pdf(state: State<'_, AppState>, id: String) -> R<Option<String>> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || lib.find_pdf(id).map_err(err)).await.map_err(err)?
}

/// Find PDF on the paper's page: where the PDF came from, or else where the paper is free to
/// read when its site doesn't let apps download the PDF (PubMed Central).
#[tauri::command]
async fn find_pdf_or_page(state: State<'_, AppState>, id: String) -> R<serde_json::Value> {
    let lib = state.lib()?;
    let o = tauri::async_runtime::spawn_blocking(move || lib.find_pdf_or_page(id).map_err(err)).await.map_err(err)??;
    Ok(serde_json::json!({
        "source": o.source,
        "readable_at": o.readable_at.map(|r| serde_json::json!({"url": r.url, "label": r.label, "note": r.note})),
    }))
}

/// The PDF's bytes, for PDF.js.
#[tauri::command]
async fn pdf_bytes(app: AppHandle, state: State<'_, AppState>, id: String) -> R<tauri::ipc::Response> {
    let lib = state.lib()?;
    let data = tauri::async_runtime::spawn_blocking(move || {
        drivesync::ensure_local(&app, &id, &[FileKind::Pdf])?;
        let path = lib.file_path(id, FileKind::Pdf).ok_or("This paper has no PDF on this computer.")?;
        std::fs::read(path).map_err(err)
    })
    .await
    .map_err(err)??;
    Ok(tauri::ipc::Response::new(data))
}

// ---- reading ----

#[derive(Serialize)]
struct TocItem {
    title: String,
    level: u32,
    anchor: String,
}

#[derive(Serialize)]
struct Book {
    /// path under the lunta:// scheme of the continuous document
    path: String,
    toc: Vec<TocItem>,
}

/// Unpacks the paper's EPUB and returns where its continuous document is served, plus contents.
#[tauri::command]
async fn open_book(app: AppHandle, state: State<'_, AppState>, id: String) -> R<Book> {
    let lib = state.lib()?;
    let pid = id.clone();
    let book = tauri::async_runtime::spawn_blocking(move || {
        drivesync::ensure_local(&app, &pid, &[FileKind::Epub])?;
        lib.open_epub(pid).map_err(err)
    })
    .await
    .map_err(err)??;
    let dir = PathBuf::from(&book.dir);
    let combined = PathBuf::from(&book.combined);
    let rel = combined.strip_prefix(&dir).map_err(err)?;
    let rel: Vec<String> = rel.components().map(|c| enc(&c.as_os_str().to_string_lossy())).collect();
    // contents entries point at "section.xhtml#id" or a whole section; in the continuous
    // document these are "#id" and "#section-<n>" (as in ReaderWindow.anchor)
    let toc = book
        .toc
        .iter()
        .map(|t| {
            let anchor = match t.target.split_once('#') {
                Some((_, frag)) => frag.to_string(),
                None => format!("section-{}", book.chapters.iter().position(|c| c.path == t.target).unwrap_or(0)),
            };
            TocItem { title: t.title.clone(), level: t.level, anchor }
        })
        .collect();
    state.books.lock().unwrap().insert(id.clone(), dir);
    Ok(Book { path: format!("epub/{}/{}", enc(&id), rel.join("/")), toc })
}

fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

#[tauri::command]
async fn annotations(state: State<'_, AppState>, id: String) -> R<Vec<Annotation>> {
    Ok(state.lib()?.annotations(id))
}

#[derive(Deserialize)]
struct Selection {
    quote: String,
    prefix: String,
    suffix: String,
    start: i64,
}

/// A new highlight from a selection in the reading view (LibraryModel.addHighlight).
#[tauri::command]
async fn add_highlight(state: State<'_, AppState>, id: String, selection: Selection, color: String, note: String) -> R<Annotation> {
    let a = Annotation {
        id: String::new(),
        paper_id: id,
        kind: if note.trim().is_empty() { AnnotationKind::Highlight } else { AnnotationKind::Note },
        color,
        location: "epub".into(),
        position: selection.start.to_string(),
        quote: selection.quote,
        prefix: selection.prefix,
        suffix: selection.suffix,
        note,
        created: 0,
        modified: 0,
        spans: String::new(),
    };
    state.lib()?.save_annotation(a).map_err(err)
}

/// Saves an edited highlight (colour, note); a note makes it a Note.
#[tauri::command]
async fn save_annotation(state: State<'_, AppState>, mut annotation: Annotation) -> R<Annotation> {
    annotation.kind = if annotation.note.trim().is_empty() { AnnotationKind::Highlight } else { AnnotationKind::Note };
    state.lib()?.save_annotation(annotation).map_err(err)
}

#[tauri::command]
async fn delete_annotation(state: State<'_, AppState>, paper: String, id: String) -> R<()> {
    state.lib()?.delete_annotation(paper, id).map_err(err)
}

#[tauri::command]
async fn position_latest(state: State<'_, AppState>, id: String) -> R<Option<positions::Latest>> {
    Ok(positions::latest(&state.root()?, &state.device(), settings::device_label(), &id))
}

#[tauri::command]
async fn position_page_latest(state: State<'_, AppState>, id: String) -> R<Option<positions::LatestPage>> {
    Ok(positions::latest_page(&state.root()?, &state.device(), settings::device_label(), &id))
}

#[tauri::command]
async fn position_page_save(state: State<'_, AppState>, id: String, page: i64, y: Option<f64>) -> R<()> {
    positions::save_page(&state.root()?, &state.device(), settings::device_label(), &id, page, y).map_err(err)
}

#[tauri::command]
async fn position_save(state: State<'_, AppState>, id: String, offset: i64) -> R<()> {
    positions::save(&state.root()?, &state.device(), settings::device_label(), &id, offset).map_err(err)
}

// ---- the lunta:// scheme ----

const BRIDGE: &str = include_str!("../../src/reader/bridge.js");
const READER: [(&str, &str); 10] = [
    ("style.js", include_str!("../../src/reader/generated/style.js")),
    ("tracking.js", include_str!("../../src/reader/generated/tracking.js")),
    ("narration.js", include_str!("../../src/reader/generated/narration.js")),
    ("annotation.js", include_str!("../../src/reader/generated/annotation.js")),
    ("position.js", include_str!("../../src/reader/generated/position.js")),
    ("paged.js", include_str!("../../src/reader/generated/paged.js")),
    ("find.js", include_str!("../../src/reader/generated/find.js")),
    // the Summary card (SummaryCard.swift; src/ai.ts writes it)
    ("summary.js", include_str!("../../src/reader/generated/summary.js")),
    // the title page with the library's current details (TitlePage.swift; src/titlepage.ts gives them)
    ("titlepage.js", include_str!("../../src/reader/generated/titlepage.js")),
    ("reader.css", include_str!("../../src/reader/generated/reader.css")),
];

/// Script tags added at the end of the continuous document, in the order the apps add their
/// user scripts (all at document end): the bridge first, so `window.webkit.messageHandlers` exists.
/// Each carries the page's nonce: the only scripts that run there (`reader_csp`).
fn injected(nonce: &str) -> String {
    let mut s = format!("<script nonce=\"{nonce}\" src=\"/reader/bridge.js\"></script>\n");
    for (name, _) in READER.iter().filter(|(n, _)| n.ends_with(".js")) {
        s += &format!("<script nonce=\"{nonce}\" src=\"/reader/{name}\"></script>\n");
    }
    s
}

/// The reading view's Content Security Policy: only Lunta's reader scripts run (they carry the
/// nonce; the bridge's eval runs what the app sends), never a script, event attribute or
/// javascript: link that came with the paper (an imported EPUB's, markup a converter let
/// through), so the paper can't post to the app or change its settings. Nothing from the web
/// (images, media, fonts, style sheets: the core's `epub::NO_REMOTE`, also in the page), no frames,
/// plugins, workers, forms or <base> (which would move the reader's own script tags elsewhere).
pub(crate) fn reader_csp(nonce: &str) -> String {
    format!(
        "script-src 'nonce-{nonce}' 'unsafe-eval'; {}; worker-src 'none'; base-uri 'none'; form-action 'none'",
        lunta_core::epub::NO_REMOTE
    )
}

/// The policy as a <meta> at the very start of the document's <head> too (before anything of the
/// paper's), for web views that don't read it from a custom scheme's headers.
pub(crate) fn with_csp_meta(text: &str, nonce: &str) -> String {
    let meta = format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{}\"/>", reader_csp(nonce));
    // the <head> tag (not a <header>)
    let lower = text.to_ascii_lowercase();
    let b = lower.as_bytes();
    let Some(h) = lower.match_indices("<head").map(|(i, _)| i).find(|&i| matches!(b.get(i + 5), Some(b'>' | b'/') | Some(b' ' | b'\t' | b'\n' | b'\r')))
    else {
        return text.to_string();
    };
    let Some(end) = lower[h..].find('>').map(|i| h + i + 1) else { return text.to_string() };
    if lower[h..end].ends_with("/>") {
        return format!("{}<head>{meta}</head>{}", &text[..h], &text[end..]);
    }
    format!("{}{meta}{}", &text[..end], &text[end..])
}

fn mime(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "xhtml" | "xht" => "application/xhtml+xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "mml" => "application/mathml+xml",
        _ => "application/octet-stream",
    }
}

fn respond(status: StatusCode, ctype: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, ctype)
        .header(header::CACHE_CONTROL, "no-store")
        .body(body)
        .unwrap()
}

fn serve(app: &AppHandle, path: &str) -> Response<Vec<u8>> {
    let not_found = || respond(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec());
    let parts: Vec<String> = path
        .trim_start_matches('/')
        .split('/')
        .map(|p| percent_encoding::percent_decode_str(p).decode_utf8_lossy().to_string())
        .collect();
    match parts.first().map(String::as_str) {
        Some("reader") if parts.len() == 2 => {
            if parts[1] == "bridge.js" {
                return respond(StatusCode::OK, "text/javascript", BRIDGE.as_bytes().to_vec());
            }
            match READER.iter().find(|(n, _)| *n == parts[1]) {
                Some((n, body)) => respond(StatusCode::OK, mime(n), body.as_bytes().to_vec()),
                None => not_found(),
            }
        }
        Some("epub") if parts.len() >= 3 => {
            // only files inside a book the app opened, never anything above it
            if parts[2..].iter().any(|p| p.is_empty() || p == ".." || p == "." || p.contains('\\')) {
                return not_found();
            }
            let Some(dir) = app.state::<AppState>().books.lock().unwrap().get(&parts[1]).cloned() else { return not_found() };
            let file = parts[2..].iter().fold(dir, |acc, p| acc.join(p));
            let Ok(mut data) = std::fs::read(&file) else { return not_found() };
            let name = parts.last().unwrap();
            let ctype = mime(name);
            // every page of the book (another chapter a link leads to as well): no scripts of its own
            let nonce = uuid::Uuid::new_v4().simple().to_string();
            if ctype == "application/xhtml+xml" || ctype == "text/html" {
                let mut text = with_csp_meta(&String::from_utf8_lossy(&data), &nonce);
                if name == "all.xhtml" {
                    if let Some(i) = text.rfind("</body>") {
                        text = format!("{}{}{}", &text[..i], injected(&nonce), &text[i..]);
                    }
                }
                data = text.into_bytes();
            }
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, ctype)
                .header(header::CACHE_CONTROL, "no-store")
                .header("Content-Security-Policy", reader_csp(&nonce))
                .body(data)
                .unwrap()
        }
        _ => not_found(),
    }
}

/// Debug builds only: with LUNTA_DEV_EVAL_DIR set, every `*.js` file put in that folder is run
/// in the main window (then deleted), and `dev_log` appends to `log.txt` there. Lets the app be
/// driven by scripts in development; compiled out of release builds.
#[cfg(debug_assertions)]
fn dev_hook(app: &AppHandle) {
    let Ok(dir) = std::env::var("LUNTA_DEV_EVAL_DIR") else { return };
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().map_or(false, |x| x == "js")).collect();
        files.sort();
        for f in files {
            if let Ok(code) = std::fs::read_to_string(&f) {
                let _ = std::fs::remove_file(&f);
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.eval(&code);
                }
            }
        }
    });
}

#[tauri::command]
fn dev_log(msg: String) {
    #[cfg(debug_assertions)]
    if let Ok(dir) = std::env::var("LUNTA_DEV_EVAL_DIR") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(Path::new(&dir).join("log.txt")) {
            let _ = writeln!(f, "{msg}");
        }
    }
    let _ = msg;
}

#[tauri::command]
fn dev_snapshot(app: AppHandle, path: String) -> R<()> {
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if std::env::var("LUNTA_DEV_EVAL_DIR").is_ok() {
        return devsnap::snapshot(&app, path);
    }
    let _ = (app, path);
    Err("snapshots are for debug builds on macOS".into())
}

pub fn run() {
    // First, before a second copy can start syncing or bind the extension and Word ports.
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(launch::forward))
        .manage(launch::Pending::new());
    #[cfg(any(windows, target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_deep_link::init());
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Pending::default())
        .manage(ai::Ai::default())
        .manage(foryou::Feed::default())
        .manage(listen::Listen::new())
        .register_asynchronous_uri_scheme_protocol("lunta", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            std::thread::spawn(move || responder.respond(serve(&app, &path)));
        })
        .setup(|app| {
            #[cfg(any(windows, target_os = "linux"))]
            launch::listen(app.handle());
            // PDFium (the PDF's own text, reading views from PDFs) comes with the Windows and Linux
            // installers, beside the app's resources (tauri.windows/linux.conf.json)
            #[cfg(not(target_os = "macos"))]
            if std::env::var_os("PDFIUM_PATH").is_none() {
                if let Ok(dir) = app.path().resource_dir() {
                    std::env::set_var("PDFIUM_PATH", dir);
                }
            }
            let config_dir = app.path().app_config_dir()?;
            let cache_root = app.path().app_cache_dir()?;
            let s = settings::load(&config_dir);
            let drive = drivesync::DriveSync::new(app.path().app_local_data_dir()?);
            let state = AppState {
                config_dir,
                cache_root,
                settings: Mutex::new(s.clone()),
                open: Mutex::new(None),
                books: Mutex::new(HashMap::new()),
                open_error: Mutex::new(None),
            };
            if s.in_drive() {
                // the library kept in Google Drive (Library Storage, drivesync.rs)
                let root = drive.root();
                let opened = std::fs::create_dir_all(&root).map_err(err).and_then(|_| state.open_library(&root));
                if let Err(e) = opened {
                    *state.open_error.lock().unwrap() = Some(e);
                }
            } else if let Some(lib) = &s.library {
                if let Err(e) = state.open_library(Path::new(lib)) {
                    *state.open_error.lock().unwrap() = Some(e);
                }
            }
            app.manage(state);
            app.manage(drive);
            // Google Drive sync through the API: at start, every 5 minutes, after changes here
            app.state::<drivesync::DriveSync>().attach(app.handle());
            drivesync::start(app.handle().clone());
            // the browser extension's endpoint (127.0.0.1:47480), as Lunta for Mac has it
            extension::start(app.handle().clone());
            // Word's citation add-in (https://localhost:47481), as Lunta for Mac has it
            citeserver::start(app.handle().clone());
            // Check Citations: the open model and "open at this passage" for the panels (claims.rs)
            claims::start(app.handle().clone());
            // the weekly check for retractions and published versions (checks.rs)
            checks::start(app.handle().clone());
            // the window starts hidden (no white flash while the page loads); scripted debug
            // runs keep it hidden so they don't pop up over other work (LUNTA_DEV_SHOW=1 shows it)
            let scripted = cfg!(debug_assertions) && std::env::var("LUNTA_DEV_EVAL_DIR").is_ok() && std::env::var("LUNTA_DEV_SHOW").is_err();
            if !scripted {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                }
            }
            #[cfg(debug_assertions)]
            dev_hook(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            launch::take_launches,
            agents::agents_status,
            extension_pairings,
            extension_pair_begin,
            extension_pair_cancel,
            extension_unpair,
            agents::agents_set,
            agents::agents_install_cli,
            agents::agents_folders,
            agents::agents_add_folder,
            agents::agents_remove_folder,
            set_cite_key,
            bib_files,
            set_bib_file,
            update_bib_files,
            notes_folder,
            set_notes_folder,
            update_notes_folder,
            app_info,
            choose_library,
            backup::library_snapshots,
            backup::make_snapshot,
            backup::restore_preview,
            backup::restore_from,
            backup::last_restore,
            backup::undo_restore,
            backup::export_library,
            backup::cancel_export,
            drivesync::drive_status,
            drivesync::drive_sign_in,
            drivesync::drive_cancel_sign_in,
            drivesync::drive_sign_out,
            drivesync::drive_sync_now,
            drivesync::drive_sync_soon,
            drivesync::drive_set_download_on_open,
            drivesync::drive_remote_only,
            drivesync::drive_download,
            drivesync::drive_remove_download,
            drivesync::storage_move,
            drivesync::storage_use_drive,
            refresh,
            sidebar,
            log_problems,
            search_progress,
            list,
            paper,
            smart_folders,
            save_smart_folder,
            delete_smart_folder,
            smart_count,
            update_meta,
            lookup_meta,
            set_read,
            set_starred,
            set_must_read,
            set_keep_from_ai,
            mark_opened,
            set_tag,
            set_membership,
            create_folder,
            rename_folder,
            move_folder,
            delete_folder,
            delete_paper,
            trashed_papers,
            agent_changes,
            undo_agent_changes,
            undo_agent_run,
            restore_paper,
            delete_paper_now,
            cite,
            quote_with_citation,
            add_paper,
            retry_add,
            resume_adds,
            cite_paper,
            attach_pdf,
            add_pdf,
            add_protected_pdf,
            pdf_replace_warning,
            make_reading_view,
            pdf_is_scanned,
            recognize_text,
            importer::import_open,
            importer::import_discard,
            importer::import_library,
            importer::import_pdf_folder,
            importer::make_reading_views,
            importer::zotero_locate,
            importer::zotero_is_data_dir,
            importer::import_zotero,
            citesetup::citations_status,
            citesetup::citations_trust,
            citesetup::citations_install_word,
            citesetup::citations_save_manifest,
            citesetup::citations_save_certificate,
            citesetup::citations_google_files,
            citesetup::citations_remove,
            texresolve::tex_open,
            texresolve::tex_suggest,
            texresolve::tex_write,
            claims::tex_claims,
            claims::check_claim,
            claims::claims_model,
            find_pdf,
            find_pdf_or_page,
            pdf_bytes,
            comments::comments_preview,
            comments::comments_save,
            statcheck::check_statistics,
            connected::paper_connections,
            connected::collection_missing,
            citationmap::citation_map,
            citationmap::citation_map_explore,
            citationmap::map_abstract,
            pdfmarks::pdf_marks_to_import,
            pdfmarks::import_pdf_marks,
            pdfmarks::pdf_marks_count,
            pdfcite::pdf_prepare_citations,
            pdfcite::pdf_reference_at,
            pdfcite::pdf_reference_for_citation,
            pdfcite::lookup_reference,
            checks::check_references,
            checks::check_references_file,
            checks::check_folder_references,
            checks::check_paper_references,
            checks::paper_updates_all,
            checks::updates_headline,
            checks::check_updates,
            checks::update_checks_setting,
            checks::set_update_checks,
            checks::use_published_version,
            checks::undo_published_version,
            checks::link_published_version,
            checks::keep_preprint,
            checks::save_report,
            tidy::tidy_report,
            tidy::tidy_dismiss,
            tidy::tidy_reset_dismissed,
            tidy::tidy_merge,
            tidy::tidy_find_dois,
            tidy::tidy_apply_dois,
            tidy::tidy_model_ready,
            tidy::tidy_topics_ai,
            tidy::tidy_create_groups,
            tidy::tidy_apply_tags,
            tidy::tidy_undo,
            tidy::outline_make,
            tidy::summary_make,
            open_book,
            annotations,
            explain::explanation_settings,
            explain::save_explanation_settings,
            explain::explanation_status,
            explain::set_explanation_consent,
            explain::explain_passage,
            add_highlight,
            save_annotation,
            delete_annotation,
            position_latest,
            position_save,
            position_page_latest,
            position_page_save,
            updates::update_check,
            updates::update_install,
            updates::update_auto,
            updates::set_update_auto,
            dev_log,
            dev_snapshot,
            ai::ai_status,
            ai::ai_download,
            ai::ai_cancel_download,
            ai::ai_delete_model,
            ai::ai_set_summaries,
            ai::ai_summary,
            ai::ai_stop_summary,
            ai::ai_ask,
            ai::ai_stop_ask,
            listen::listen_voices,
            listen::listen_status,
            listen::listen_download,
            listen::listen_cancel_download,
            listen::listen_remove,
            listen::listen_prepare_text,
            listen::listen_generation,
            listen::listen_warm_up,
            listen::listen_clip,
            listen::listen_paper_timings,
            listen::listen_paper_audio,
            foryou::foryou_feed,
            foryou::foryou_count,
            foryou::foryou_settings,
            foryou::foryou_save_settings,
            foryou::foryou_add_watch,
            foryou::foryou_remove_watch,
            foryou::foryou_follow,
            foryou::foryou_connect_orcid,
            foryou::foryou_disconnect_orcid,
            foryou::foryou_set_openalex_key,
            foryou::foryou_request_openalex_key,
            foryou::foryou_openalex_key_pending,
            foryou::foryou_dismiss,
            foryou::foryou_boost,
            foryou::foryou_mark_opened,
            foryou::foryou_add,
            foryou::foryou_draft,
            foryou::foryou_run,
            foryou::foryou_stop,
            foryou::foryou_tick,
            foryou::foryou_highlights,
            foryou::foryou_highlight_choices,
            foryou::foryou_set_highlight_journal,
            foryou::foryou_highlights_defaults,
            foryou::foryou_set_highlight_cadence,
            foryou::foryou_highlights_run,
            foryou::foryou_highlight_dismiss,
            foryou::foryou_highlight_add,
            foryou::foryou_sites,
            foryou::foryou_sites_followed,
            foryou::foryou_site_find,
            foryou::foryou_site_follow,
            foryou::foryou_site_unfollow,
            foryou::foryou_sites_run,
            foryou::foryou_site_dismiss,
            foryou::foryou_site_added,
            foryou::foryou_site_meta,
            foryou::foryou_site_add,
            foryou::foryou_across,
            foryou::foryou_across_fields,
            foryou::foryou_across_set_on,
            foryou::foryou_across_set_field,
            foryou::foryou_across_set_per_field,
            foryou::foryou_across_run,
            foryou::foryou_across_dismiss,
            foryou::foryou_across_add,
            foryou::foryou_fromlib,
            foryou::foryou_fromlib_set_on,
            foryou::foryou_fromlib_run,
            foryou::foryou_fromlib_dismiss,
            foryou::foryou_fromlib_added,
            foryou::foryou_fromlib_add,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Lunta");
}
