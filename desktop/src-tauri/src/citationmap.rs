//! Citation Map (desktop/src/citationmap.ts, issue #3): a paper's references and the works citing it as
//! a graph (lunta_core::citation_map), grown by exploring a paper on it. Missing abstracts are looked up on selection.
//!
//! The map goes to the UI as JSON and comes back whole for Explore (as the Mac app passes it back to the
//! core): no state is kept here, so a closed map leaves nothing behind. Each node carries its full
//! `meta` (PaperMeta is serde) beside the flat fields the UI shows, so the round trip loses nothing.

use crate::connected::hit;
use crate::{err, AppState, R};
use lunta_core::citation_map::{CitationMap, MapEdge, MapLink, MapNode};
use lunta_core::metadata::DiscoverHit;
use lunta_core::model::PaperMeta;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::State;

fn to_json(m: &CitationMap) -> Value {
    json!({
        "nodes": m.nodes.iter().map(|n| {
            let mut h = hit(&n.hit);
            h["meta"] = serde_json::to_value(&n.hit.meta).unwrap_or(Value::Null);
            json!({ "key": n.key, "hit": h, "abstract_checked": n.abstract_checked, "seed": n.seed, "explored": n.explored, "explorable": n.explorable, "only_similar": n.only_similar })
        }).collect::<Vec<_>>(),
        "edges": m.edges.iter().map(|e| json!({
            "from": e.from, "to": e.to, "link": match e.link { MapLink::Cites => "cites", MapLink::Similar => "similar" },
        })).collect::<Vec<_>>(),
        "notes": m.notes, "problems": m.problems,
    })
}

#[derive(Deserialize)]
pub struct HitIn {
    meta: PaperMeta,
    #[serde(default)]
    cited_by: u32,
    #[serde(default)]
    open_access: bool,
    #[serde(default)]
    in_library: Option<String>,
}

#[derive(Deserialize)]
pub struct NodeIn {
    key: String,
    hit: HitIn,
    #[serde(default)]
    abstract_checked: bool,
    #[serde(default)]
    seed: bool,
    #[serde(default)]
    explored: bool,
    #[serde(default)]
    explorable: bool,
    #[serde(default)]
    only_similar: bool,
}

#[derive(Deserialize)]
pub struct EdgeIn {
    from: String,
    to: String,
    link: String,
}

#[derive(Deserialize)]
pub struct MapIn {
    nodes: Vec<NodeIn>,
    edges: Vec<EdgeIn>,
    #[serde(default)]
    notes: Vec<String>,
    #[serde(default)]
    problems: Vec<String>,
}

fn from_json(m: MapIn) -> Result<CitationMap, String> {
    let nodes = m.nodes.into_iter().map(|n| MapNode {
        key: n.key,
        hit: DiscoverHit { meta: n.hit.meta, cited_by: n.hit.cited_by, open_access: n.hit.open_access, in_library: n.hit.in_library.filter(|s| !s.is_empty()) },
        abstract_checked: n.abstract_checked, seed: n.seed, explored: n.explored, explorable: n.explorable, only_similar: n.only_similar,
    }).collect();
    let edges = m.edges.into_iter().map(|e| {
        let link = match e.link.as_str() { "cites" => MapLink::Cites, "similar" => MapLink::Similar, x => return Err(format!("Unknown link on the map: {x}")) };
        Ok(MapEdge { from: e.from, to: e.to, link })
    }).collect::<Result<Vec<_>, String>>()?;
    Ok(CitationMap { nodes, edges, notes: m.notes, problems: m.problems })
}

#[tauri::command]
pub async fn citation_map(state: State<'_, AppState>, id: String, refresh: bool) -> R<Value> {
    let lib = state.lib()?;
    let m = tauri::async_runtime::spawn_blocking(move || lib.citation_map(id, refresh).map_err(err)).await.map_err(err)??;
    Ok(to_json(&m))
}

#[tauri::command]
pub async fn citation_map_explore(state: State<'_, AppState>, map: MapIn, key: String, refresh: bool) -> R<Value> {
    let lib = state.lib()?;
    let map = from_json(map)?;
    let m = tauri::async_runtime::spawn_blocking(move || lib.citation_map_explore(map, key, refresh).map_err(err)).await.map_err(err)??;
    Ok(to_json(&m))
}

#[tauri::command]
pub async fn map_abstract(state: State<'_, AppState>, meta: PaperMeta) -> R<String> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || lib.map_abstract(meta).map_err(err)).await.map_err(err)?
}
