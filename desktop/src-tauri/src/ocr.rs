//! Recognize Text for scanned PDFs (pages that are pictures, no text layer) on Windows and Linux,
//! as the Mac, iPhone and iPad do it (apple/Shared/TextRecognition.swift): the pages without text
//! of their own are drawn with PDFium and read on this computer, with Windows.Media.Ocr on
//! Windows (`ocr_windows`) and the Tesseract program on Linux when it is installed
//! (`ocr_tesseract`), then the reading view is made from their lines as usual (the core's
//! `make_reading_view_from_recognized_text`), so reading view, search and Listen work for it.
//! Nothing is uploaded or downloaded and the PDF is not changed.

use crate::add::{Logger, Progress};
use lunta_core::convert::pdf::recognized::{self, RecognizedLine, ScannedPage};
use lunta_core::model::FileKind;
use lunta_core::Library;
use std::sync::Arc;

/// A line the engine read, in pixels of the picture it read it in.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// How sharp the pages are drawn for reading (dots an inch), as the Apple apps do.
const DPI: f64 = 300.0;

/// Reads the text of the paper's scanned PDF on this computer, page by page ("Recognizing text:
/// page 3 of 12…" to `log`), then makes its reading view from it.
pub fn recognize_text(lib: &Library, id: &str, log: &Logger) -> Result<(), String> {
    let pdf = lib.file_path(id.to_string(), FileKind::Pdf).ok_or("This paper has no PDF on this computer.")?;
    let data = std::fs::read(&pdf).map_err(|e| e.to_string())?;
    let engine = Engine::new()?;
    let pages = recognized::pages_without_text(&data).map_err(|e| e.to_string())?;
    if pages.is_empty() {
        return Err("Every page of this PDF has text of its own; use Make Reading View.".into());
    }
    let n = pages.len();
    let mut scanned = Vec::with_capacity(n);
    let mut done = 0;
    recognized::page_images(&data, &pages, DPI, engine.max_side(), &mut |index, img, scale| {
        done += 1;
        log.say(&format!("Recognizing text: page {done} of {n}…"));
        let (w, h) = (img.width() as f64 / scale, img.height() as f64 / scale);
        let lines = engine.read(&img, scale * 72.0)?;
        scanned.push(page(index, w, h, lines, scale));
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    log.say("Making the reading view…");
    lib.make_reading_view_from_recognized_text(id.to_string(), scanned, Some(Arc::new(Progress(log.clone()))))
        .map_err(|e| e.to_string())
}

/// A page's lines in points from its top left (`scale`: pixels a point).
fn page(index: usize, width: f64, height: f64, lines: Vec<Line>, scale: f64) -> ScannedPage {
    let lines = lines
        .into_iter()
        .filter(|l| !l.text.trim().is_empty())
        .map(|l| RecognizedLine { text: l.text, x0: l.x0 / scale, y0: l.y0 / scale, x1: l.x1 / scale, y1: l.y1 / scale })
        .collect();
    ScannedPage { index: index as u32, width, height, lines }
}

/// The text recognizer of this system.
#[cfg(windows)]
use crate::ocr_windows::Engine;
#[cfg(target_os = "linux")]
use crate::ocr_tesseract::Engine;

/// Elsewhere (the desktop app built on a Mac, for development) there is none: the Mac app
/// recognizes text itself.
#[cfg(not(any(windows, target_os = "linux")))]
struct Engine;

#[cfg(not(any(windows, target_os = "linux")))]
impl Engine {
    fn new() -> Result<Self, String> {
        Err("Recognize Text isn't available in this build.".into())
    }
    fn max_side(&self) -> u32 {
        0
    }
    fn read(&self, _img: &image::GrayImage, _dpi: f64) -> Result<Vec<Line>, String> {
        Ok(vec![])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_go_from_pixels_to_points() {
        let l = Line { text: "Hej världen".into(), x0: 300.0, y0: 600.0, x1: 900.0, y1: 650.0 };
        let blank = Line { text: "  ".into(), ..l.clone() };
        let p = page(3, 612.0, 792.0, vec![l, blank], 300.0 / 72.0);
        assert_eq!(p.index, 3);
        assert_eq!(p.lines.len(), 1);
        assert_eq!(p.lines[0].text, "Hej världen");
        assert!((p.lines[0].x0 - 72.0).abs() < 1e-9 && (p.lines[0].y0 - 144.0).abs() < 1e-9 && (p.lines[0].y1 - 156.0).abs() < 1e-9);
    }
}
