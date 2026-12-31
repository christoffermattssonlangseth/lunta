//! Back Up & Restore. Keep the report (including paths Undo removes) in the open library,
//! never supplied by the webview. All the file work runs off the UI thread.

use crate::{err, AppState, R};
use lunta_core::backup::{self, RestorePreview, RestoreReason, SnapshotReason};
use lunta_core::library_export::ExportListener;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{async_runtime::spawn_blocking, ipc::Channel, AppHandle, Manager, State};

fn directory(app: &AppHandle) -> R<String> {
    Ok(app.path().app_data_dir().map_err(err)?.join("Snapshots").to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn library_snapshots(app: AppHandle) -> R<Vec<Value>> {
    let dir = directory(&app)?;
    spawn_blocking(move || {
        backup::library_snapshots(dir)
            .into_iter()
            .map(|s| {
                json!({
                    "path": s.path, "created": s.created, "papers": s.papers, "highlights": s.highlights
                })
            })
            .collect()
    })
    .await
    .map_err(err)
}

/// Serialize the hourly check and Make Snapshot Now, which share a folder.
#[tauri::command]
pub async fn make_snapshot(app: AppHandle, state: State<'_, AppState>, daily: bool) -> R<bool> {
    static WRITER: Mutex<()> = Mutex::new(());
    let lib = state.lib()?;
    let dir = directory(&app)?;
    spawn_blocking(move || {
        let _guard = WRITER.lock().unwrap();
        let result = if daily { lib.daily_snapshot(dir) } else { lib.make_snapshot(dir) }.map_err(err)?;
        Ok(result.reason == SnapshotReason::Unchanged)
    })
    .await
    .map_err(err)?
}

fn preview(p: &RestorePreview) -> Value {
    let papers: Vec<_> = p
        .papers
        .iter()
        .map(|paper| {
            let reason = match paper.reason {
                RestoreReason::DeletedForGood => "deletedForGood",
                RestoreReason::RecentlyDeleted => "recentlyDeleted",
                RestoreReason::Missing => "missing",
            };
            json!({"title": paper.title, "reason": reason, "highlights": paper.highlights})
        })
        .collect();
    json!({"papers": papers, "highlights": p.highlights, "folders": p.folders, "tags": p.tags, "files": p.files})
}

#[tauri::command]
pub async fn restore_preview(state: State<'_, AppState>, source: String) -> R<Value> {
    let lib = state.lib()?;
    spawn_blocking(move || lib.restore_preview(source).map(|p| preview(&p)).map_err(err)).await.map_err(err)?
}

#[tauri::command]
pub async fn restore_from(state: State<'_, AppState>, source: String, name: String) -> R<()> {
    let lib = state.lib()?;
    let worker = lib.clone();
    let report = spawn_blocking(move || worker.restore_from(source)).await.map_err(err)?.map_err(err)?;
    if let Some(open) = state.open.lock().unwrap().as_mut().filter(|o| Arc::ptr_eq(&o.lib, &lib)) {
        open.last_restore = Some((name, report));
    }
    Ok(())
}

#[tauri::command]
pub async fn last_restore(state: State<'_, AppState>) -> R<Option<Value>> {
    let open = state.open.lock().unwrap();
    Ok(open
        .as_ref()
        .and_then(|o| o.last_restore.as_ref())
        .map(|(name, report)| json!({"name": name, "preview": preview(&report.preview), "failed": report.failed})))
}

#[tauri::command]
pub async fn undo_restore(state: State<'_, AppState>) -> R<()> {
    let (lib, report) = {
        let mut open = state.open.lock().unwrap();
        let open = open.as_mut().ok_or("No library is open.")?;
        let (_, report) = open.last_restore.take().ok_or("Nothing to undo.")?;
        (open.lib.clone(), report)
    };
    spawn_blocking(move || lib.undo_restore(report)).await.map_err(err)?.map_err(err)
}

struct Progress {
    updates: Channel<Value>,
    cancelled: AtomicBool,
}

impl ExportListener for Progress {
    fn on_progress(&self, done: u64, total: u64, step: String) {
        let _ = self.updates.send(json!({"done": done, "total": total, "step": step}));
    }
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

static EXPORT: Mutex<Option<Arc<Progress>>> = Mutex::new(None);

#[tauri::command]
pub fn cancel_export() {
    if let Some(progress) = EXPORT.lock().unwrap().as_ref() {
        progress.cancelled.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
pub async fn export_library(state: State<'_, AppState>, into: String, updates: Channel<Value>) -> R<Value> {
    let lib = state.lib()?;
    let progress = Arc::new(Progress { updates, cancelled: AtomicBool::new(false) });
    {
        let mut current = EXPORT.lock().unwrap();
        if current.is_some() {
            return Err("An export is already running.".into());
        }
        *current = Some(progress.clone());
    }
    let result = spawn_blocking(move || lib.export_library(into, Some(progress))).await;
    *EXPORT.lock().unwrap() = None;
    let r = result.map_err(err)?.map_err(err)?;
    Ok(json!({"folder": r.folder, "papers": r.papers, "notHere": r.not_here.len(), "failed": r.failed.len(), "cancelled": r.cancelled}))
}
