//! New for You (the core's `foryou`): the daily feed of new papers for your research, as in the
//! Mac app (apple/Shared/Watches.swift, DiscoverViews.swift). Its state is the library's
//! foryou.json and watches.json, shared with the Mac, iPhone and Android; what only this computer
//! keeps (when the feed was last opened) is in the app's local data folder, one per library.
//!
//! The frontend (src/foryou.ts) asks every ten minutes (`foryou_tick`); the day's papers are
//! picked at the morning time (or as soon as Lunta runs after it), in the background. With the
//! on-device model downloaded (Settings ▾ › On-Device AI…) it writes the searches, reads the best
//! abstracts and summarizes, as Apple's model does on the Mac; without it the ranking is trusted
//! and rows show the abstract's first sentences.
//!
//! Events: `foryou` {running, stage, finished, found, error}.

use lunta_core::foryou::across::{AcrossScience, AcrossView, FieldChoice};
use lunta_core::foryou::feeds::{FeedPreview, FollowedSiteView, SiteFeeds, SiteFeedsView};
use lunta_core::foryou::fromlib::{FromLibraryView, FromYourLibrary};
use lunta_core::foryou::journals::{HighlightsView, JournalChoice, JournalHighlights};
use lunta_core::foryou::run::{NetFinder, Writer};
use lunta_core::foryou::view::{FeedView, SettingsView};
use lunta_core::foryou::ForYou;
use lunta_core::model::PaperMeta;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{AppState, R};

#[derive(Default)]
pub struct Feed {
    /// the library it is for, and the handle
    open: Mutex<Option<(PathBuf, Arc<ForYou>)>>,
    /// the digest key summaries were last tried for (once per feed and session: a paper the
    /// model can't summarize isn't asked again every ten minutes)
    summarized: Mutex<Option<String>>,
    /// journal highlights for the open library
    journals: Mutex<Option<(PathBuf, Arc<JournalHighlights>)>>,
    /// the highlights digest last tried (once per set of papers and session)
    digested: Mutex<Option<String>>,
    /// Across science for the open library
    across: Mutex<Option<(PathBuf, Arc<AcrossScience>)>>,
    /// its digest last tried (once per set of papers and session)
    across_digested: Mutex<Option<String>>,
    /// From your library for the open library
    fromlib: Mutex<Option<(PathBuf, Arc<FromYourLibrary>)>>,
    /// its weekly run is going on (in the background)
    fromlib_running: AtomicBool,
    /// the sites you follow (news sites and blogs, by their feeds) for the open library
    sites: Mutex<Option<(PathBuf, Arc<SiteFeeds>)>>,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The handle for the open library (made when the library changes).
fn handle(app: &AppHandle) -> R<Arc<ForYou>> {
    let state = app.state::<AppState>();
    let (lib, root) = (state.lib()?, state.root()?);
    let feed = app.state::<Feed>();
    let mut open = feed.open.lock().unwrap();
    if let Some((r, f)) = open.as_ref() {
        if *r == root {
            return Ok(f.clone());
        }
    }
    let local = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("foryou").join(folder_name(&root));
    let f = Arc::new(ForYou::new(lib, root.clone(), local));
    *open = Some((root, f.clone()));
    Ok(f)
}

/// Journal highlights for the open library (made when the library changes).
fn highlights(app: &AppHandle) -> R<Arc<JournalHighlights>> {
    let state = app.state::<AppState>();
    let (lib, root) = (state.lib()?, state.root()?);
    let feed = app.state::<Feed>();
    let mut open = feed.journals.lock().unwrap();
    if let Some((r, j)) = open.as_ref() {
        if *r == root {
            return Ok(j.clone());
        }
    }
    let local = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("foryou").join(folder_name(&root));
    let j = JournalHighlights::new(lib, root.to_string_lossy().into(), local.to_string_lossy().into());
    *open = Some((root, j.clone()));
    Ok(j)
}

/// Across science for the open library (made when the library changes).
fn across(app: &AppHandle) -> R<Arc<AcrossScience>> {
    let state = app.state::<AppState>();
    let (lib, root) = (state.lib()?, state.root()?);
    let feed = app.state::<Feed>();
    let mut open = feed.across.lock().unwrap();
    if let Some((r, a)) = open.as_ref() {
        if *r == root {
            return Ok(a.clone());
        }
    }
    let local = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("foryou").join(folder_name(&root));
    let a = AcrossScience::new(lib, root.to_string_lossy().into(), local.to_string_lossy().into());
    *open = Some((root, a.clone()));
    Ok(a)
}

/// From your library for the open library (made when the library changes).
fn fromlib(app: &AppHandle) -> R<Arc<FromYourLibrary>> {
    let state = app.state::<AppState>();
    let (lib, root) = (state.lib()?, state.root()?);
    let feed = app.state::<Feed>();
    let mut open = feed.fromlib.lock().unwrap();
    if let Some((r, f)) = open.as_ref() {
        if *r == root {
            return Ok(f.clone());
        }
    }
    let local = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("foryou").join(folder_name(&root));
    let f = FromYourLibrary::new(lib, root.to_string_lossy().into(), local.to_string_lossy().into());
    *open = Some((root, f.clone()));
    Ok(f)
}

/// The sites you follow for the open library (made when the library changes).
fn sites(app: &AppHandle) -> R<Arc<SiteFeeds>> {
    let state = app.state::<AppState>();
    let (lib, root) = (state.lib()?, state.root()?);
    let feed = app.state::<Feed>();
    let mut open = feed.sites.lock().unwrap();
    if let Some((r, x)) = open.as_ref() {
        if *r == root {
            return Ok(x.clone());
        }
    }
    let local = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("foryou").join(folder_name(&root));
    let x = SiteFeeds::new(lib, root.to_string_lossy().into(), local.to_string_lossy().into());
    *open = Some((root, x.clone()));
    Ok(x)
}

/// A stable folder name for a library path (FNV-1a, as the search index's cache folder).
fn folder_name(root: &Path) -> String {
    let mut h: u64 = 1469598103934665603;
    for b in root.to_string_lossy().bytes() {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    format!("{h:016x}")
}

#[derive(Serialize, Clone)]
struct Event {
    running: bool,
    stage: Option<String>,
    finished: bool,
    found: u32,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Feedish {
    #[serde(flatten)]
    feed: FeedView,
    running: bool,
    stage: Option<String>,
    /// the on-device model is downloaded (summaries, screening, drafting)
    ai: bool,
}

#[tauri::command]
pub async fn foryou_feed(app: AppHandle, tz: i32) -> R<Feedish> {
    let f = handle(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (running, stage) = f.running();
        Feedish { feed: f.feed(now(), tz), running, stage, ai: crate::ai::model_installed(&app) }
    })
    .await
    .map_err(|e| e.to_string())
}

/// The badge alone (cheap: two small files).
#[tauri::command]
pub async fn foryou_count(app: AppHandle) -> R<u32> {
    Ok(handle(&app)?.new_count())
}

#[derive(Serialize)]
pub struct Settingsish {
    #[serde(flatten)]
    settings: SettingsView,
    ai: bool,
}

#[tauri::command]
pub async fn foryou_settings(app: AppHandle) -> R<Settingsish> {
    let f = handle(&app)?;
    Ok(Settingsish { settings: f.settings(), ai: crate::ai::model_installed(&app) })
}

/// Saves the settings; a changed paragraph starts a run.
#[tauri::command]
pub async fn foryou_save_settings(app: AppHandle, interests: String, per_day: u32, morning: u32, preprints: String, tz: i32) -> R<()> {
    let f = handle(&app)?;
    if f.set_settings(&interests, per_day, morning, &preprints).map_err(|e| e.to_string())? {
        start_run(&app, tz);
    }
    Ok(())
}

/// Follows a journal (its name as OpenAlex has it), author, paper (a DOI) or topic.
#[tauri::command]
pub async fn foryou_add_watch(app: AppHandle, kind: String, value: String, tz: i32) -> R<()> {
    let f = handle(&app)?;
    let v = value.trim().to_string();
    let added = tauri::async_runtime::spawn_blocking(move || -> R<bool> {
        let label = if kind == "journal" {
            match lunta_core::journal_name(v.clone()).map_err(|e| e.to_string())? {
                Some(name) => name,
                None => return Err(format!("No journal called “{v}” found.")),
            }
        } else if kind == "citing" {
            // the paper's title when it is in the library or can be looked up
            let doi = lunta_core::extract_doi(v.clone());
            let doi = if doi.is_empty() { v.clone() } else { doi };
            lunta_core::resolve_metadata(doi.clone()).map(|m| m.title.chars().take(70).collect()).unwrap_or(doi)
        } else {
            v.clone()
        };
        let value = if kind == "journal" { label.clone() } else { v.clone() };
        f.add_watch(&kind, &value, &label, now()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    if added {
        start_run(&app, tz);
    }
    Ok(())
}

#[tauri::command]
pub async fn foryou_remove_watch(app: AppHandle, id: String) -> R<()> {
    handle(&app)?.remove_watch(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn foryou_follow(app: AppHandle, author: String, tz: i32) -> R<()> {
    if handle(&app)?.follow(&author, now()).map_err(|e| e.to_string())? {
        start_run(&app, tz);
    }
    Ok(())
}

/// Looks you up on OpenAlex by your ORCID iD; the problem to show, if any.
#[tauri::command]
pub async fn foryou_connect_orcid(app: AppHandle, orcid: String) -> R<()> {
    let f = handle(&app)?;
    tauri::async_runtime::spawn_blocking(move || f.connect_orcid(&NetFinder, &orcid, now())).await.map_err(|e| e.to_string())?
}

/// Your OpenAlex API key ("" for none), kept with New for You's settings; every request to
/// OpenAlex carries it from now on.
#[tauri::command]
pub async fn foryou_set_openalex_key(app: AppHandle, key: String) -> R<()> {
    handle(&app)?.set_openalex_key(&key).map_err(|e| e.to_string())
}

/// "Get a Free Key…": asks OpenAlex for a key for the user's email (only on Send) and keeps it.
#[tauri::command]
pub async fn foryou_request_openalex_key(app: AppHandle, email: String) -> R<String> {
    let key = tauri::async_runtime::spawn_blocking(move || lunta_core::metadata::request_openalex_key(&email))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    handle(&app)?.set_openalex_key(&key).map_err(|e| e.to_string())?;
    Ok(key)
}

/// The key waits for its email's link to be clicked (requests go without it meanwhile).
#[tauri::command]
pub async fn foryou_openalex_key_pending() -> R<bool> {
    Ok(lunta_core::metadata::openalex_key_pending())
}

#[tauri::command]
pub async fn foryou_disconnect_orcid(app: AppHandle) -> R<()> {
    handle(&app)?.disconnect_orcid().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn foryou_dismiss(app: AppHandle, key: String) -> R<()> {
    handle(&app)?.dismiss(&key).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn foryou_boost(app: AppHandle, key: String) -> R<bool> {
    handle(&app)?.boost(&key).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn foryou_mark_opened(app: AppHandle) -> R<()> {
    handle(&app)?.mark_opened(now()).map_err(|e| e.to_string())
}

/// Adds a paper from the feed: by its DOI (metadata and reading view as Add Paper does), else
/// with the details the feed has; then it counts as a paper you wanted. The library's id.
#[tauri::command]
pub async fn foryou_add(app: AppHandle, state: State<'_, AppState>, key: String, must_read: bool) -> R<String> {
    let f = handle(&app)?;
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || -> R<String> {
        let meta: PaperMeta = f.find_meta(&key).ok_or("That paper is no longer in New for You.")?;
        let existing = (!meta.doi.is_empty()).then(|| lib.find_by_doi_to_add(meta.doi.clone())).flatten();
        let id = match existing {
            Some(p) => p.id,
            None => {
                // in the library at once with the feed's details; its own, its PDF and reading view after
                let by_doi = if meta.doi.is_empty() { None } else { crate::add::start(&app, &lib, &meta.doi, Some(meta.clone())).ok().flatten().map(|(p, _)| p.id) };
                match by_doi {
                    Some(id) => id,
                    None => lib.add_paper(meta, None, None, None).map_err(|e| e.to_string())?.id,
                }
            }
        };
        if must_read {
            lib.set_must_read(id.clone(), true).map_err(|e| e.to_string())?;
        }
        f.added(&key, &id).map_err(|e| e.to_string())?;
        Ok(id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Drafts the paragraph from your papers and library with the on-device model (seconds).
#[tauri::command]
pub async fn foryou_draft(app: AppHandle) -> R<Option<String>> {
    let f = handle(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> R<Option<String>> {
        let Some(e) = crate::ai::engine(&app)? else { return Err("Download the on-device model first (Settings ▾ › On-Device AI…).".into()) };
        Ok(f.draft_interests(e.as_ref()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Looks for new papers now.
#[tauri::command]
pub async fn foryou_run(app: AppHandle, tz: i32) -> R<()> {
    handle(&app)?;
    start_run(&app, tz);
    Ok(())
}

#[tauri::command]
pub async fn foryou_stop(app: AppHandle) -> R<()> {
    handle(&app)?.stop();
    Ok(())
}

// ---- journal highlights ("From the journals you follow") ----

#[tauri::command]
pub async fn foryou_highlights(app: AppHandle, tz: i32) -> R<HighlightsView> {
    let j = highlights(&app)?;
    tauri::async_runtime::spawn_blocking(move || j.view(now(), tz)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn foryou_highlight_choices(app: AppHandle) -> R<Vec<JournalChoice>> {
    Ok(highlights(&app)?.choices())
}

/// A journal in the highlights or out (its ISSN from Crossref when it isn't a known one); the
/// papers are looked for again.
#[tauri::command]
pub async fn foryou_set_highlight_journal(app: AppHandle, name: String, on: bool, tz: i32) -> R<()> {
    let j = highlights(&app)?;
    tauri::async_runtime::spawn_blocking(move || j.set_journal(name, on)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    start_highlights(&app, tz);
    Ok(())
}

/// Nature, Science and Cell.
#[tauri::command]
pub async fn foryou_highlights_defaults(app: AppHandle, tz: i32) -> R<()> {
    let j = highlights(&app)?;
    tauri::async_runtime::spawn_blocking(move || j.turn_on_defaults()).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    start_highlights(&app, tz);
    Ok(())
}

/// "weekly" or "daily".
#[tauri::command]
pub async fn foryou_set_highlight_cadence(app: AppHandle, cadence: String, tz: i32) -> R<()> {
    highlights(&app)?.set_cadence(cadence).map_err(|e| e.to_string())?;
    start_highlights(&app, tz);
    Ok(())
}

/// Looks for the period's papers now (Retry).
#[tauri::command]
pub async fn foryou_highlights_run(app: AppHandle, tz: i32) -> R<()> {
    highlights(&app)?;
    start_highlights(&app, tz);
    Ok(())
}

#[tauri::command]
pub async fn foryou_highlight_dismiss(app: AppHandle, key: String) -> R<()> {
    highlights(&app)?.dismiss(key).map_err(|e| e.to_string())
}

/// Adds a paper from the highlights (as foryou_add does). The library's id.
#[tauri::command]
pub async fn foryou_highlight_add(app: AppHandle, state: State<'_, AppState>, key: String, must_read: bool) -> R<String> {
    let j = highlights(&app)?;
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || -> R<String> {
        let meta: PaperMeta = j.find_meta(key.clone()).ok_or("That paper is no longer in the highlights.")?;
        let existing = (!meta.doi.is_empty()).then(|| lib.find_by_doi_to_add(meta.doi.clone())).flatten();
        let id = match existing {
            Some(p) => p.id,
            None => {
                // in the library at once with the feed's details; its own, its PDF and reading view after
                let by_doi = if meta.doi.is_empty() { None } else { crate::add::start(&app, &lib, &meta.doi, Some(meta.clone())).ok().flatten().map(|(p, _)| p.id) };
                match by_doi {
                    Some(id) => id,
                    None => lib.add_paper(meta, None, None, None).map_err(|e| e.to_string())?.id,
                }
            }
        };
        if must_read {
            lib.set_must_read(id.clone(), true).map_err(|e| e.to_string())?;
        }
        j.added(key, id.clone()).map_err(|e| e.to_string())?;
        Ok(id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The period's papers in the background, then the digest when the model is downloaded.
fn start_highlights(app: &AppHandle, tz: i32) {
    let Ok(j) = highlights(app) else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        let r = j.run(now(), tz);
        let error = match &r {
            Ok(r) if r.failed => r.problem.clone(),
            Err(e) => Some(e.to_string()),
            _ => None,
        };
        let _ = app.emit("foryou", Event { running: false, stage: None, finished: true, found: 0, error });
        digest_highlights(&app, &j);
    });
}

/// The highlights' digest by the on-device model, once per set of papers and session.
fn digest_highlights(app: &AppHandle, j: &Arc<JournalHighlights>) {
    if !crate::ai::model_installed(app) {
        return;
    }
    let Some(req) = j.digest_request() else { return };
    {
        let feed = app.state::<Feed>();
        let mut last = feed.digested.lock().unwrap();
        if last.as_deref() == Some(req.key.as_str()) {
            return;
        }
        *last = Some(req.key.clone());
    }
    if let Ok(Some(e)) = crate::ai::engine(app) {
        if lunta_core::foryou::journals::write_digest(j.files(), e.as_ref()) > 0 {
            let _ = app.emit("foryou", Event { running: false, stage: None, finished: true, found: 0, error: None });
        }
    }
}

// ---- the sites you follow ("From the sites you follow": news sites and blogs, by their feeds) ----

#[tauri::command]
pub async fn foryou_sites(app: AppHandle, tz: i32) -> R<SiteFeedsView> {
    let x = sites(&app)?;
    tauri::async_runtime::spawn_blocking(move || x.view(now(), tz)).await.map_err(|e| e.to_string())
}

/// The sites you follow (for the settings).
#[tauri::command]
pub async fn foryou_sites_followed(app: AppHandle) -> R<Vec<FollowedSiteView>> {
    Ok(sites(&app)?.followed_feeds())
}

/// The feed at a site's or a feed's address, to show before following it (network, a few seconds).
#[tauri::command]
pub async fn foryou_site_find(app: AppHandle, address: String) -> R<FeedPreview> {
    let x = sites(&app)?;
    tauri::async_runtime::spawn_blocking(move || x.find_feed(address)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

/// Follows the feed at a site's or a feed's address; its latest posts are in the list at once.
#[tauri::command]
pub async fn foryou_site_follow(app: AppHandle, address: String) -> R<FeedPreview> {
    let x = sites(&app)?;
    tauri::async_runtime::spawn_blocking(move || x.follow_feed(address, now())).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn foryou_site_unfollow(app: AppHandle, id: String) -> R<()> {
    sites(&app)?.unfollow_feed(id).map_err(|e| e.to_string())
}

/// Looks at every site now (↻ and Retry), in the background.
#[tauri::command]
pub async fn foryou_sites_run(app: AppHandle) -> R<()> {
    sites(&app)?;
    start_sites(&app);
    Ok(())
}

#[tauri::command]
pub async fn foryou_site_dismiss(app: AppHandle, key: String) -> R<()> {
    sites(&app)?.dismiss(key).map_err(|e| e.to_string())
}

/// A post was added to the library some other way (its library id).
#[tauri::command]
pub async fn foryou_site_added(app: AppHandle, key: String, id: String) -> R<()> {
    sites(&app)?.added(key, id).map_err(|e| e.to_string())
}

/// A post with a DOI as a paper's details; None for one without.
#[tauri::command]
pub async fn foryou_site_meta(app: AppHandle, key: String) -> R<Option<PaperMeta>> {
    Ok(sites(&app)?.item_meta(key))
}

/// Adds a post: one with a DOI as that paper (as foryou_add does, the post's details to fall back
/// on), else its link as a web page. The library's id.
#[tauri::command]
pub async fn foryou_site_add(app: AppHandle, state: State<'_, AppState>, key: String, must_read: bool) -> R<String> {
    let x = sites(&app)?;
    let lib = state.lib()?;
    let log = crate::logger(&app);
    tauri::async_runtime::spawn_blocking(move || -> R<String> {
        let id = match x.item_meta(key.clone()) {
            Some(meta) => match lib.find_by_doi_to_add(meta.doi.clone()) {
                Some(p) => p.id,
                None => {
                    // in the library at once with the post's details; its own, its PDF and reading view after
                    match crate::add::start(&app, &lib, &meta.doi, Some(meta.clone())).ok().flatten().map(|(p, _)| p.id) {
                        Some(id) => id,
                        None => lib.add_paper(meta, None, None, None).map_err(|e| e.to_string())?.id,
                    }
                }
            },
            None => {
                let link = x.state().items.into_iter().find(|r| r.key == key).map(|r| r.link).ok_or("That post is no longer in the list.")?;
                if link.is_empty() {
                    return Err("That post has no address to add.".into());
                }
                crate::add::add_web_page(&lib, &link, None, &log)?.paper.id
            }
        };
        if must_read {
            lib.set_must_read(id.clone(), true).map_err(|e| e.to_string())?;
        }
        x.added(key, id.clone()).map_err(|e| e.to_string())?;
        Ok(id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Every site's latest posts in the background (one look at a time: the core skips a second).
fn start_sites(app: &AppHandle) {
    let Ok(x) = sites(app) else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        let r = x.run(now());
        let (found, error) = match &r {
            Ok(r) if !r.ran => return, // another look is going on
            Ok(r) => (r.found, if r.failed { r.problem.clone() } else { None }),
            Err(e) => (0, Some(e.to_string())),
        };
        let _ = app.emit("foryou", Event { running: false, stage: None, finished: true, found, error });
    });
}

// ---- Across science ----

#[tauri::command]
pub async fn foryou_across(app: AppHandle, tz: i32) -> R<AcrossView> {
    let a = across(&app)?;
    tauri::async_runtime::spawn_blocking(move || a.view(now(), tz)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn foryou_across_fields(app: AppHandle) -> R<Vec<FieldChoice>> {
    Ok(across(&app)?.fields())
}

/// On (today's papers are looked for) or off.
#[tauri::command]
pub async fn foryou_across_set_on(app: AppHandle, on: bool, tz: i32) -> R<()> {
    across(&app)?.set_on(on).map_err(|e| e.to_string())?;
    if on {
        start_across(&app, tz);
    }
    Ok(())
}

/// A field on or off; picked again from today's answer.
#[tauri::command]
pub async fn foryou_across_set_field(app: AppHandle, id: String, on: bool, tz: i32) -> R<()> {
    across(&app)?.set_field(id, on).map_err(|e| e.to_string())?;
    start_across(&app, tz);
    Ok(())
}

/// 1 or 2 papers a field; picked again from today's answer.
#[tauri::command]
pub async fn foryou_across_set_per_field(app: AppHandle, n: u32, tz: i32) -> R<()> {
    across(&app)?.set_per_field(n).map_err(|e| e.to_string())?;
    start_across(&app, tz);
    Ok(())
}

/// Looks for today's papers now (Retry), or picks again from today's.
#[tauri::command]
pub async fn foryou_across_run(app: AppHandle, tz: i32) -> R<()> {
    across(&app)?;
    start_across(&app, tz);
    Ok(())
}

#[tauri::command]
pub async fn foryou_across_dismiss(app: AppHandle, key: String) -> R<()> {
    across(&app)?.dismiss(key).map_err(|e| e.to_string())
}

/// Adds a paper from Across science (as foryou_add does). The library's id.
#[tauri::command]
pub async fn foryou_across_add(app: AppHandle, state: State<'_, AppState>, key: String, must_read: bool) -> R<String> {
    let a = across(&app)?;
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || -> R<String> {
        let meta: PaperMeta = a.find_meta(key.clone()).ok_or("That paper is no longer in Across science.")?;
        let existing = (!meta.doi.is_empty()).then(|| lib.find_by_doi_to_add(meta.doi.clone())).flatten();
        let id = match existing {
            Some(p) => p.id,
            None => {
                // in the library at once with the feed's details; its own, its PDF and reading view after
                let by_doi = if meta.doi.is_empty() { None } else { crate::add::start(&app, &lib, &meta.doi, Some(meta.clone())).ok().flatten().map(|(p, _)| p.id) };
                match by_doi {
                    Some(id) => id,
                    None => lib.add_paper(meta, None, None, None).map_err(|e| e.to_string())?.id,
                }
            }
        };
        if must_read {
            lib.set_must_read(id.clone(), true).map_err(|e| e.to_string())?;
        }
        a.added(key, id.clone()).map_err(|e| e.to_string())?;
        Ok(id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Today's papers in the background, then the digest when the model is downloaded.
fn start_across(app: &AppHandle, tz: i32) {
    let Ok(a) = across(app) else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        let r = a.run(now(), tz);
        let error = match &r {
            // (OpenAlex's daily limit isn't an error to flash: the feed says it quietly)
            Ok(r) if r.failed && !r.problem.as_deref().unwrap_or("").contains(lunta_core::metadata::OPENALEX_ALLOWANCE) => r.problem.clone(),
            Err(e) => Some(e.to_string()),
            _ => None,
        };
        let _ = app.emit("foryou", Event { running: false, stage: None, finished: true, found: 0, error });
        digest_across(&app, &a);
    });
}

/// Across science's digest by the on-device model, once per set of papers and session.
fn digest_across(app: &AppHandle, a: &Arc<AcrossScience>) {
    if !crate::ai::model_installed(app) {
        return;
    }
    let Some(req) = a.digest_request() else { return };
    {
        let feed = app.state::<Feed>();
        let mut last = feed.across_digested.lock().unwrap();
        if last.as_deref() == Some(req.key.as_str()) {
            return;
        }
        *last = Some(req.key.clone());
    }
    if let Ok(Some(e)) = crate::ai::engine(app) {
        if lunta_core::foryou::across::write_digest(a.files(), e.as_ref()) > 0 {
            let _ = app.emit("foryou", Event { running: false, stage: None, finished: true, found: 0, error: None });
        }
    }
}

// ---- From your library ----

#[derive(Serialize)]
pub struct FromLibraryish {
    #[serde(flatten)]
    view: FromLibraryView,
    /// the week's run is going on
    running: bool,
}

#[tauri::command]
pub async fn foryou_fromlib(app: AppHandle, tz: i32) -> R<FromLibraryish> {
    let f = fromlib(&app)?;
    let view = tauri::async_runtime::spawn_blocking(move || f.view(now(), tz)).await.map_err(|e| e.to_string())?;
    Ok(FromLibraryish { view, running: app.state::<Feed>().fromlib_running.load(Ordering::SeqCst) })
}

/// On (the week's papers are looked for at once) or off.
#[tauri::command]
pub async fn foryou_fromlib_set_on(app: AppHandle, on: bool) -> R<()> {
    fromlib(&app)?.set_on(on).map_err(|e| e.to_string())?;
    if on {
        start_fromlib(&app);
    }
    Ok(())
}

/// Looks through the library again now (↻, Retry).
#[tauri::command]
pub async fn foryou_fromlib_run(app: AppHandle) -> R<()> {
    fromlib(&app)?;
    start_fromlib(&app);
    Ok(())
}

#[tauri::command]
pub async fn foryou_fromlib_dismiss(app: AppHandle, key: String) -> R<()> {
    fromlib(&app)?.dismiss(key).map_err(|e| e.to_string())
}

/// A paper of the list was added to the library some other way.
#[tauri::command]
pub async fn foryou_fromlib_added(app: AppHandle, key: String, id: String) -> R<()> {
    fromlib(&app)?.added(key, id).map_err(|e| e.to_string())
}

/// Adds a paper from From your library (as foryou_across_add does). The library's id.
#[tauri::command]
pub async fn foryou_fromlib_add(app: AppHandle, state: State<'_, AppState>, key: String, must_read: bool) -> R<String> {
    let f = fromlib(&app)?;
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || -> R<String> {
        let meta: PaperMeta = f.find_meta(key.clone()).ok_or("That paper is no longer in From your library.")?;
        let existing = (!meta.doi.is_empty()).then(|| lib.find_by_doi_to_add(meta.doi.clone())).flatten();
        let id = match existing {
            Some(p) => p.id,
            None => {
                // in the library at once with the list's details; its own, its PDF and reading view after
                let by_doi = if meta.doi.is_empty() { None } else { crate::add::start(&app, &lib, &meta.doi, Some(meta.clone())).ok().flatten().map(|(p, _)| p.id) };
                match by_doi {
                    Some(id) => id,
                    None => lib.add_paper(meta, None, None, None).map_err(|e| e.to_string())?.id,
                }
            }
        };
        if must_read {
            lib.set_must_read(id.clone(), true).map_err(|e| e.to_string())?;
        }
        f.added(key, id.clone()).map_err(|e| e.to_string())?;
        Ok(id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The week's papers in the background (some OpenAlex requests, seconds), one run at a time.
fn start_fromlib(app: &AppHandle) {
    let Ok(f) = fromlib(app) else { return };
    if app.state::<Feed>().fromlib_running.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let r = f.run(now());
        app.state::<Feed>().fromlib_running.store(false, Ordering::SeqCst);
        let error = match &r {
            // (OpenAlex's daily limit isn't an error to flash: the section says it)
            Ok(r) if r.failed && !r.problem.as_deref().unwrap_or("").contains(lunta_core::metadata::OPENALEX_ALLOWANCE) => r.problem.clone(),
            Err(e) => Some(e.to_string()),
            _ => None,
        };
        let _ = app.emit("foryou", Event { running: false, stage: None, finished: true, found: 0, error });
    });
}

/// Every ten minutes and at start: the day's run when it is due; otherwise summaries for a feed
/// another device made without them (once per feed). The notice for a new feed, once (the
/// frontend shows it in the status bar: there is no system notification here).
#[tauri::command]
pub async fn foryou_tick(app: AppHandle, tz: i32) -> R<Option<(String, String)>> {
    let f = handle(&app)?;
    if let Ok(l) = fromlib(&app) {
        if l.is_due(now(), false) {
            start_fromlib(&app);
        }
    }
    if let Ok(a) = across(&app) {
        if a.is_due(now(), tz, false) {
            start_across(&app, tz);
        } else if a.digest_request().is_some() {
            let app2 = app.clone();
            std::thread::spawn(move || digest_across(&app2, &a));
        }
    }
    if let Ok(x) = sites(&app) {
        if x.is_due(now(), tz, false) {
            start_sites(&app);
        }
    }
    if let Ok(j) = highlights(&app) {
        if j.is_due(now(), tz, false) {
            start_highlights(&app, tz);
        } else if j.digest_request().is_some() {
            let app2 = app.clone();
            std::thread::spawn(move || digest_highlights(&app2, &j));
        }
    }
    if f.running().0 {
        return Ok(None);
    }
    if f.is_due(now(), tz, false) {
        start_run(&app, tz);
        return Ok(None);
    }
    let notice = f.morning_notice(now(), tz);
    if notice.is_some() {
        f.mark_notified().map_err(|e| e.to_string())?;
    }
    if crate::ai::model_installed(&app) && f.needs_summaries(tz) {
        let key = f.state().digest_key(tz);
        let feed = app.state::<Feed>();
        let mut last = feed.summarized.lock().unwrap();
        if last.as_deref() != Some(key.as_str()) {
            *last = Some(key);
            let app2 = app.clone();
            std::thread::spawn(move || {
                if let Ok(Some(e)) = crate::ai::engine(&app2) {
                    if f.summarize(e.as_ref(), tz) > 0 {
                        let _ = app2.emit("foryou", Event { running: false, stage: None, finished: true, found: 0, error: None });
                    }
                }
            });
        }
    }
    Ok(notice)
}

/// Runs in the background (one at a time), telling the frontend what it is doing.
fn start_run(app: &AppHandle, tz: i32) {
    let Ok(f) = handle(app) else { return };
    if f.running().0 {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let say = |stage: &str| {
            let _ = app.emit("foryou", Event { running: true, stage: Some(stage.to_string()), finished: false, found: 0, error: None });
        };
        say("Looking for new papers…");
        // the model, if it is downloaded (loading it takes a few seconds)
        let engine = if crate::ai::model_installed(&app) { crate::ai::engine(&app).ok().flatten() } else { None };
        let writer: Option<&dyn Writer> = engine.as_deref().map(|e| e as &dyn Writer);
        let r = f.run(&NetFinder, writer, now(), tz, &say);
        if writer.is_some() {
            *app.state::<Feed>().summarized.lock().unwrap() = Some(f.state().digest_key(tz));
        }
        let (found, error) = match r {
            // (OpenAlex's daily limit isn't an error to flash: the feed says it quietly)
            Ok(Some(r)) => (r.found, (r.failed && !r.allowance).then_some(r.problem).flatten()),
            Ok(None) => return, // another run is going on
            Err(e) => (0, Some(e.to_string())),
        };
        let _ = app.emit("foryou", Event { running: false, stage: None, finished: true, found, error });
    });
}
