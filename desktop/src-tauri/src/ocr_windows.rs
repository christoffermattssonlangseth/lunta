//! Recognize Text on Windows: Windows.Media.Ocr, the text recognition that comes with Windows
//! (on this computer, nothing downloaded), in the languages of the user's profile that it has,
//! else the first it has.

use super::ocr::Line;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

pub struct Engine(OcrEngine);

const NO_LANGUAGE: &str = "Text recognition needs a Windows language with its optical character recognition: add one in \
    Settings › Time & language › Language & region (English or Swedish, say), then try again.";

fn err(e: windows::core::Error) -> String {
    format!("Text recognition failed: {}", e.message())
}

impl Engine {
    pub fn new() -> Result<Self, String> {
        if let Ok(e) = OcrEngine::TryCreateFromUserProfileLanguages() {
            return Ok(Engine(e));
        }
        let langs = OcrEngine::AvailableRecognizerLanguages().map_err(|_| NO_LANGUAGE.to_string())?;
        if langs.Size().unwrap_or(0) == 0 {
            return Err(NO_LANGUAGE.into());
        }
        let first = langs.GetAt(0).map_err(err)?;
        OcrEngine::TryCreateFromLanguage(&first).map(Engine).map_err(|_| NO_LANGUAGE.to_string())
    }

    /// The longest side of a picture it reads.
    pub fn max_side(&self) -> u32 {
        OcrEngine::MaxImageDimension().unwrap_or(4000).max(1000)
    }

    /// The lines in a page drawn in grey; each line's box is its words' together.
    pub fn read(&self, img: &image::GrayImage, _dpi: f64) -> Result<Vec<Line>, String> {
        // as BGRA (grey, opaque), which every SoftwareBitmap takes without padding its rows
        let mut bgra = Vec::with_capacity(img.as_raw().len() * 4);
        for &g in img.as_raw() {
            bgra.extend_from_slice(&[g, g, g, 255]);
        }
        let w = DataWriter::new().map_err(err)?;
        w.WriteBytes(&bgra).map_err(err)?;
        let buffer = w.DetachBuffer().map_err(err)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, img.width() as i32, img.height() as i32).map_err(err)?;
        let result = self.0.RecognizeAsync(&bitmap).map_err(err)?.join().map_err(err)?;
        let lines = result.Lines().map_err(err)?;
        let mut out = Vec::new();
        for i in 0..lines.Size().map_err(err)? {
            let line = lines.GetAt(i).map_err(err)?;
            let text = line.Text().map_err(err)?.to_string_lossy();
            let words = line.Words().map_err(err)?;
            let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            for k in 0..words.Size().map_err(err)? {
                let r = words.GetAt(k).map_err(err)?.BoundingRect().map_err(err)?;
                x0 = x0.min(r.X as f64);
                y0 = y0.min(r.Y as f64);
                x1 = x1.max((r.X + r.Width) as f64);
                y1 = y1.max((r.Y + r.Height) as f64);
            }
            if x1 > x0 && y1 > y0 {
                out.push(Line { text, x0, y0, x1, y1 });
            }
        }
        Ok(out)
    }
}
