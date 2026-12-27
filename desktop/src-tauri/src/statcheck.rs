//! Check Statistics (desktop/src/statcheck.ts): the p-values a paper reports, recomputed from its test
//! statistics (lunta_core::statcheck, as statcheck does). Offline.

use crate::{err, AppState, R};
use lunta_core::statcheck::StatResult;
use tauri::State;

#[tauri::command]
pub async fn check_statistics(state: State<'_, AppState>, id: String) -> R<Vec<StatResult>> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || lib.check_statistics(id)).await.map_err(err)
}
