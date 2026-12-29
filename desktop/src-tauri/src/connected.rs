//! Citations & Similar Papers (desktop/src/connected.ts): a paper's citing works, references and
//! similar papers on OpenAlex, and a folder's Find Missing Papers… (lunta_core::connected). Asked
//! of OpenAlex only when the dialog is opened.

use crate::{err, AppState, R};
use lunta_core::metadata::DiscoverHit;
use serde_json::{json, Value};
use tauri::State;

pub(crate) fn hit(h: &DiscoverHit) -> Value {
    json!({
        "title": h.meta.title, "authors": h.meta.authors, "year": h.meta.year(), "journal": h.meta.journal,
        "doi": h.meta.doi, "pmid": h.meta.pmid, "cited_by": h.cited_by, "open_access": h.open_access, "in_library": h.in_library,
    })
}

#[tauri::command]
pub async fn paper_connections(state: State<'_, AppState>, id: String, refresh: bool) -> R<Value> {
    let lib = state.lib()?;
    let c = tauri::async_runtime::spawn_blocking(move || lib.paper_connections(id, refresh).map_err(err)).await.map_err(err)??;
    Ok(json!({
        "openalex": c.openalex, "cited_by_count": c.cited_by_count, "references_count": c.references_count,
        "cited_by": c.cited_by.iter().map(hit).collect::<Vec<_>>(),
        "references": c.references.iter().map(hit).collect::<Vec<_>>(),
        "similar": c.similar.iter().map(hit).collect::<Vec<_>>(),
        "problem": c.problem,
    }))
}

#[tauri::command]
pub async fn collection_missing(state: State<'_, AppState>, folder: String) -> R<Value> {
    let lib = state.lib()?;
    let m = tauri::async_runtime::spawn_blocking(move || lib.collection_missing(folder).map_err(err)).await.map_err(err)??;
    Ok(json!({
        "papers": m.papers,
        "missing": m.missing.iter().map(|x| {
            let mut v = hit(&x.hit);
            v["cited_by_these"] = json!(x.cited_by_these);
            v["cites_these"] = json!(x.cites_these);
            v
        }).collect::<Vec<_>>(),
        "problem": m.problem,
    }))
}
