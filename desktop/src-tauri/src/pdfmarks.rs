//! Import Highlights from PDF (desktop/src/pdfmarks.ts): highlights and notes made in another app
//! that are in a paper's PDF, read with PDFium (lunta_core::pdfmarks_read) and offered for review;
//! the chosen ones become the paper's highlights (lunta_core::pdfmarks). On this computer only.

use crate::{drivesync, err, AppState, R};
use lunta_core::model::FileKind;
use lunta_core::pdfmarks::{PdfMark, PdfMarkImport};
use serde::Serialize;
use tauri::{AppHandle, State};

#[derive(Serialize)]
pub struct Found {
    /// All the PDF's marks (replies too): given back to `import_pdf_marks`.
    marks: Vec<PdfMark>,
    /// What those not imported yet would become.
    offered: Vec<PdfMarkImport>,
}

#[tauri::command]
pub async fn pdf_marks_to_import(app: AppHandle, state: State<'_, AppState>, id: String) -> R<Found> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || {
        drivesync::ensure_local(&app, &id, &[FileKind::Pdf])?;
        let path = lib.file_path(id.clone(), FileKind::Pdf).ok_or("This paper has no PDF on this computer.")?;
        let marks = lunta_core::pdfmarks_read::read_pdf_marks(path).map_err(err)?;
        let offered = lib.pdf_marks_to_import(id, marks.clone());
        Ok(Found { marks, offered })
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn import_pdf_marks(state: State<'_, AppState>, id: String, marks: Vec<PdfMark>, chosen: Vec<String>) -> R<usize> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || lib.import_pdf_marks(id, marks, chosen).map(|v| v.len()).map_err(err))
        .await
        .map_err(err)?
}

/// How many highlights and notes from another app the paper's PDF has that aren't in Lunta yet
/// (after a PDF is added: offered, never imported unasked). 0 when it can't be read.
#[tauri::command]
pub async fn pdf_marks_count(state: State<'_, AppState>, id: String) -> R<usize> {
    let lib = state.lib()?;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = lib.file_path(id.clone(), FileKind::Pdf) else { return 0 };
        lunta_core::pdfmarks_read::read_pdf_marks(path).map(|m| lib.pdf_marks_to_import(id, m).len()).unwrap_or(0)
    })
    .await
    .map_err(err)
}
