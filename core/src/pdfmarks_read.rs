//! Reads other apps' highlights and notes out of a PDF with PDFium, for Import Highlights from PDF
//! on Windows, Linux and Android (the Mac, iPhone and iPad read them with PDFKit,
//! apple/Shared/PDFMarks.swift). See `pdfmarks`. Feature "pdf".

use crate::model::*;
use crate::pdfmarks::{mark_key, marked_text, PdfMark};
use pdfium_render::prelude::*;

/// The highlights, underlines, strike-throughs, sticky notes and text boxes in the PDF at `path`,
/// with the words under each (see `pdfmarks::marked_text`). Replies aren't told apart from other
/// notes here (PDFium's bindings don't give a note's /IRT): each is a note of its own.
#[uniffi::export]
pub fn read_pdf_marks(path: String) -> Result<Vec<PdfMark>> {
    let data = std::fs::read(&path)?;
    pdf_marks_in(&data)
}

/// `read_pdf_marks` of a PDF's bytes.
pub fn pdf_marks_in(data: &[u8]) -> Result<Vec<PdfMark>> {
    let p = crate::convert::pdf::pdfium().map_err(|e| CoreError::Invalid(e.to_string()))?;
    let doc = p.load_pdf_from_byte_slice(data, None).map_err(|_| CoreError::Invalid("The PDF couldn't be opened.".into()))?;
    let mut out = Vec::new();
    let mut before = 0i64;
    for (pno, page) in doc.pages().iter().enumerate() {
        let pno = pno as u32;
        let chars: Vec<(char, Option<(f64, f64)>)> = match page.text() {
            Ok(t) => t
                .chars()
                .iter()
                .map(|c| {
                    let ch = c.unicode_char().unwrap_or(' ');
                    let centre = c
                        .tight_bounds()
                        .ok()
                        .filter(|r| r.width().value > 0.0 && !ch.is_whitespace())
                        .map(|r| (((r.left().value + r.right().value) / 2.0) as f64, ((r.top().value + r.bottom().value) / 2.0) as f64));
                    (ch, centre)
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        let page_text: Vec<char> = chars.iter().map(|c| c.0).collect();
        for a in page.annotations().iter() {
            let kind = match a.annotation_type() {
                PdfPageAnnotationType::Highlight => "highlight",
                PdfPageAnnotationType::Underline => "underline",
                PdfPageAnnotationType::Strikeout => "strikeout",
                PdfPageAnnotationType::Squiggly => "squiggly",
                PdfPageAnnotationType::Text => "note",
                PdfPageAnnotationType::FreeText => "text",
                _ => continue,
            };
            let Ok(r) = a.bounds() else { continue };
            let (x0, y0, x1, y1) = (r.left().value as f64, r.bottom().value as f64, r.right().value as f64, r.top().value as f64);
            let mut m = PdfMark {
                key: mark_key(pno, kind.into(), a.name().unwrap_or_default(), x0, y0, x1, y1),
                page: pno,
                kind: kind.into(),
                note: a.contents().unwrap_or_default().trim().to_string(),
                color: a.stroke_color().map(|c| format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())).unwrap_or_default(),
                author: a.creator().unwrap_or_default().trim().to_string(),
                date: a.modification_date().or_else(|| a.creation_date()).unwrap_or_default(),
                ..Default::default()
            };
            if matches!(kind, "note" | "text") {
                m.start = before;
            } else {
                let pts = a.attachment_points();
                let mut quads: Vec<(f64, f64, f64, f64)> = pts
                    .as_range()
                    .filter_map(|i| pts.get(i).ok())
                    .map(|q| (q.left().value as f64, q.bottom().value as f64, q.right().value as f64, q.top().value as f64))
                    .collect();
                if quads.is_empty() {
                    quads.push((x0, y0, x1, y1));
                }
                if let Some((s, e, quote)) = marked_text(&chars, &quads) {
                    m.quote = quote;
                    let squash = |v: &[char]| v.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
                    m.prefix = squash(&page_text[s.saturating_sub(60)..s]);
                    m.suffix = squash(&page_text[e..(e + 60).min(page_text.len())]);
                    m.start = before + s as i64;
                }
            }
            out.push(m);
        }
        before += chars.len() as i64;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF with two lines of text and these annotation dictionaries.
    fn pdf_with(annots: &[&str]) -> Vec<u8> {
        let content = "BT /F1 11 Tf 72 700 Td (The cells were counted by two blinded observers.) Tj ET\nBT /F1 11 Tf 72 680 Td (Sections were cut at forty microns.) Tj ET\n";
        let first_annot = 6;
        let mut objs = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [4 0 R] /Count 1 >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".to_string(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R /Annots [{}] >>",
                (0..annots.len()).map(|i| format!("{} 0 R", first_annot + i)).collect::<Vec<_>>().join(" ")
            ),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        objs.extend(annots.iter().map(|a| a.to_string()));
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offs {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    /// Needs PDFium: `PDFIUM_PATH=/path/to/libpdfium.dylib cargo test pdfmarks_read -- --ignored`.
    #[test]
    #[ignore]
    fn pdfium_reads_highlights_and_notes() {
        let data = pdf_with(&[
            // the first line highlighted in yellow, with a comment, by Ann (as Acrobat writes it)
            "<< /Type /Annot /Subtype /Highlight /Rect [70 696 400 712] /QuadPoints [70 712 400 712 70 696 400 696] /C [1 0.9 0] \
             /Contents (Which marker?) /T (Ann) /M (D:20210305143000Z) /NM (hl-1) >>",
            // the second line underlined in green, no name
            "<< /Type /Annot /Subtype /Underline /Rect [70 676 400 692] /QuadPoints [70 692 400 692 70 676 400 676] /C [0 0.8 0.2] >>",
            // a sticky note in the margin
            "<< /Type /Annot /Subtype /Text /Rect [20 600 40 620] /Contents (Check the scale bar) /T (Bo) /NM (n-1) >>",
            // a link: not a mark
            "<< /Type /Annot /Subtype /Link /Rect [72 650 200 660] >>",
        ]);
        let marks = pdf_marks_in(&data).unwrap();
        let got: Vec<(&str, &str, &str, &str, &str)> =
            marks.iter().map(|m| (m.key.as_str(), m.kind.as_str(), m.quote.as_str(), m.note.as_str(), m.author.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("p0/nm:hl-1", "highlight", "The cells were counted by two blinded observers.", "Which marker?", "Ann"),
                ("p0/underline/70,676,400,692", "underline", "Sections were cut at forty microns.", "", ""),
                ("p0/nm:n-1", "note", "", "Check the scale bar", "Bo"),
            ],
            "{marks:#?}"
        );
        assert_eq!(crate::pdfmarks::nearest_color(&marks[0].color), "yellow");
        assert_eq!(crate::pdfmarks::nearest_color(&marks[1].color), "green");
        assert_eq!(crate::pdfmarks::pdf_date_ms(&marks[0].date), Some(1_614_954_600_000));
        assert!(marks[1].prefix.ends_with("blinded observers."), "{:?}", marks[1].prefix);
    }
}
