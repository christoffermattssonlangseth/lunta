//! Export Comments… (desktop/src/comments.ts): the paper's highlights and notes as a document for
//! co-reviewers or a supervisor, Markdown or PDF, with each passage's page and line in the PDF
//! (lunta_core::comments; the PDF's lines read with PDFium, shared with the citation card's cache).
//! Offline.

use crate::{err, pdfcite, AppState, R};
use lunta_core::comments::{CommentsExport, CommentsOptions};
use lunta_core::Library;
use serde::{Deserialize, Serialize};
use tauri::State;

#[derive(Deserialize)]
pub struct Options {
    leave_out_title: bool,
    include_bare: bool,
    group_by_colour: bool,
    letter: bool,
    #[serde(default = "yes")]
    include_explanations: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize)]
pub struct Preview {
    markdown: String,
    file_name: String,
    comments: u32,
    not_located: u32,
}

/// Blocking: call from spawn_blocking.
fn make(lib: &Library, id: &str, o: Options) -> R<CommentsExport> {
    // no PDF on this computer (or one PDFium can't read): sections only
    let lines = pdfcite::lines(lib, id).map(|l| l.0.clone()).unwrap_or_default();
    let opts = CommentsOptions { leave_out_title: o.leave_out_title, include_bare: o.include_bare, group_by_colour: o.group_by_colour, letter: o.letter, include_explanations: o.include_explanations };
    lib.export_comments(id.to_string(), opts, lines).map_err(err)
}

#[tauri::command]
pub async fn comments_preview(state: State<'_, AppState>, id: String, options: Options) -> R<Preview> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || {
        let e = make(&lib, &id, options)?;
        Ok(Preview { markdown: e.markdown, file_name: e.file_name, comments: e.comments, not_located: e.not_located })
    })
    .await
    .map_err(err)?
}

/// Writes the document to `path`: the PDF when `pdf`, else the Markdown.
#[tauri::command]
pub async fn comments_save(state: State<'_, AppState>, id: String, options: Options, path: String, pdf: bool) -> R<()> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || {
        let e = make(&lib, &id, options)?;
        std::fs::write(&path, if pdf { e.pdf } else { e.markdown.into_bytes() }).map_err(err)
    })
    .await
    .map_err(err)?
}
