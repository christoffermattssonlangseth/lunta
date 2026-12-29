//! A paper's files as one set: its PDF, its reading view (book.epub) and the reading view's text
//! (fulltext.txt). Highlights are made in the PDF and in the reading view, so adding a paper that
//! is in the library already only fills in the files it lacks (`fill_files`): a PDF or reading
//! view it has is never swapped for another without asking, and a reading view and text that came
//! with another PDF aren't put beside the one it keeps. Replace PDF is the explicit way to change
//! the PDF; `pdf_replace_impact` says first what that does to the highlights made in it.

use crate::model::*;
use crate::store::Store;
use crate::Library;

/// What adding files to a paper already in the library did (`add_missing_files`).
#[derive(uniffi::Record, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MissingFiles {
    /// The paper had no PDF and has this one now.
    pub pdf_added: bool,
    /// The paper had no reading view and has this one (and its text) now.
    pub reading_view_added: bool,
    /// The paper has a PDF that isn't this one (or one that couldn't be compared: only in the
    /// cloud): it kept its own, and the reading view and text that came with this one weren't
    /// used either. Replace PDF changes it, after asking.
    pub kept_other_pdf: bool,
    /// The paper's PDF is byte for byte this one: nothing changed for it.
    pub same_pdf: bool,
}

/// Writes a paper's files: all of them for a new paper (`existing` false), else only those it
/// lacks, keeping PDF, reading view and text a set (see the module's note). The text goes with
/// the reading view it was read from; without a reading view given, text fills in only for a
/// paper that has neither.
pub(crate) fn fill_files(store: &Store, id: &str, existing: bool, pdf: Option<&[u8]>, epub: Option<&[u8]>, fulltext: Option<&str>) -> Result<MissingFiles> {
    let mut out = MissingFiles::default();
    if !existing {
        if let Some(d) = pdf {
            store.write_file(id, FileKind::Pdf, d)?;
            out.pdf_added = true;
        }
        if let Some(d) = epub {
            store.write_file(id, FileKind::Epub, d)?;
            out.reading_view_added = true;
        }
        if let Some(t) = fulltext {
            store.write_file(id, FileKind::Fulltext, t.as_bytes())?;
        }
        return Ok(out);
    }
    if let Some(d) = pdf {
        if !store.has_file(id, FileKind::Pdf) {
            store.write_file(id, FileKind::Pdf, d)?;
            out.pdf_added = true;
        } else if store.same_file(id, FileKind::Pdf, d) {
            out.same_pdf = true;
        } else {
            // (the reading view and text given were made from, or came with, this other PDF)
            out.kept_other_pdf = true;
            return Ok(out);
        }
    }
    let had_epub = store.has_file(id, FileKind::Epub);
    if let Some(d) = epub.filter(|_| !had_epub) {
        store.write_file(id, FileKind::Epub, d)?;
        out.reading_view_added = true;
    }
    if let Some(t) = fulltext {
        if out.reading_view_added || (epub.is_none() && !had_epub && !store.has_file(id, FileKind::Fulltext)) {
            store.write_file(id, FileKind::Fulltext, t.as_bytes())?;
        }
    }
    Ok(out)
}

/// What replacing a paper's PDF with another file would change (`pdf_replace_impact`), for the
/// "Replace PDF?" question.
#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct PdfReplaceImpact {
    /// The new file is byte for byte the paper's PDF: replacing it changes nothing.
    pub same: bool,
    /// Highlights and notes made in the PDF (in Lunta, or imported from Zotero or another app).
    pub pdf_marks: u32,
    /// Pages of the PDF with Pencil drawings.
    pub drawn_pages: u32,
    /// The question's message: what happens to them (or, with none, that only the PDF changes).
    pub warning: String,
}

/// The highlights and notes anchored in a paper's PDF (not the reading view's, not paper notes,
/// summaries or explanations).
pub(crate) fn pdf_marks(anns: &[Annotation]) -> u32 {
    anns.iter()
        .filter(|a| matches!(a.kind, AnnotationKind::Highlight | AnnotationKind::Underline | AnnotationKind::Note))
        .filter(|a| a.location == "pdf" || a.location.starts_with("pdf:"))
        .filter(|a| !crate::summary::is_paper_summary(a))
        .count() as u32
}

/// Pencil drawings kept beside the PDF: "ink-page-<n>.drawing", one per page.
fn drawn_pages(store: &Store, id: &str) -> u32 {
    store
        .paper_files(id)
        .keys()
        .filter(|n| n.strip_prefix("ink-page-").and_then(|s| s.strip_suffix(".drawing")).is_some_and(|k| k.parse::<u32>().is_ok()))
        .count() as u32
}

pub(crate) fn replace_warning(marks: u32, drawn: u32) -> String {
    if marks == 0 && drawn == 0 {
        return "The paper keeps its details, reading view, highlights and notes; only the PDF changes.".into();
    }
    let mut s = String::new();
    if marks > 0 {
        s.push_str(&if marks == 1 {
            "1 highlight or note was made in this PDF. In the new PDF Lunta finds it again by its words; if it can't, it stays in the paper's list of highlights.".to_string()
        } else {
            format!("{marks} highlights and notes were made in this PDF. In the new PDF Lunta finds them again by their words; any it can't find stay in the paper's list of highlights.")
        });
    }
    if drawn > 0 {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str(&if drawn == 1 {
            "The Pencil drawing on 1 page stays on that page number, wherever the text has moved.".to_string()
        } else {
            format!("Pencil drawings on {drawn} pages stay on their page numbers, wherever the text has moved.")
        });
    }
    s.push_str(" The details, reading view and its highlights stay as they are.");
    s
}

#[uniffi::export]
impl Library {
    /// Gives a paper already in the library the files it lacks, of these: a PDF only if it has
    /// none, a reading view (with its text) only if it has none, and nothing more when it keeps
    /// a PDF that isn't this one (`kept_other_pdf`; the reading view given may be of that other
    /// file). For adding a paper again (a PDF dropped in, an import); Replace PDF changes a PDF.
    pub fn add_missing_files(&self, id: String, pdf: Option<Vec<u8>>, epub: Option<Vec<u8>>, fulltext: Option<String>) -> Result<MissingFiles> {
        let out = {
            let g = self.inner.lock().unwrap();
            if !g.state.papers.contains_key(&id) {
                return Err(CoreError::NotFound(id));
            }
            fill_files(&g.store, &id, true, pdf.as_deref(), epub.as_deref(), fulltext.as_deref())?
        };
        if out.pdf_added || out.reading_view_added {
            self.reindex()?;
        }
        Ok(out)
    }

    /// What replacing the paper's PDF with `data` would do to what was made in it: the
    /// highlights and notes anchored in the PDF and the pages with Pencil drawings, and the
    /// message for "Replace PDF?". `data` None: not compared (`same` false).
    pub fn pdf_replace_impact(&self, id: String, data: Option<Vec<u8>>) -> PdfReplaceImpact {
        let g = self.inner.lock().unwrap();
        let same = data.as_deref().is_some_and(|d| g.store.same_file(&id, FileKind::Pdf, d));
        let anns: Vec<Annotation> = g.state.annotations.get(&id).map(|m| m.values().cloned().collect()).unwrap_or_default();
        let (marks, drawn) = (pdf_marks(&anns), drawn_pages(&g.store, &id));
        let warning = if same { "This is the PDF the paper has already: nothing changes.".into() } else { replace_warning(marks, drawn) };
        PdfReplaceImpact { same, pdf_marks: marks, drawn_pages: drawn, warning }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn library(dir: &std::path::Path) -> Arc<Library> {
        Library::open(dir.join("lib").to_string_lossy().into(), dir.join("cache").to_string_lossy().into(), "test-1".into()).unwrap()
    }

    fn meta() -> PaperMeta {
        PaperMeta { title: "Attachment integrity".into(), authors: vec!["Ada Byte".into()], date: "2024".into(), doi: "10.1000/attach.1".into(), ..Default::default() }
    }

    fn read(lib: &Library, id: &str, kind: FileKind) -> Option<Vec<u8>> {
        lib.file_path(id.into(), kind).and_then(|p| std::fs::read(p).ok())
    }

    fn highlight(lib: &Library, id: &str, location: &str, quote: &str) {
        lib.save_annotation(Annotation {
            id: String::new(),
            paper_id: id.into(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: location.into(),
            position: "0".into(),
            quote: quote.into(),
            prefix: String::new(),
            suffix: String::new(),
            note: String::new(),
            created: 0,
            modified: 0,
            spans: String::new(),
        })
        .unwrap();
    }

    #[test]
    fn adding_again_keeps_the_pdf_reading_view_and_text() {
        let t = tempfile::tempdir().unwrap();
        let lib = library(t.path());
        let p = lib.add_paper(meta(), Some(b"%PDF-1.7 first".to_vec()), Some(b"epub one".to_vec()), Some("text one".into())).unwrap();
        // the same paper again, another PDF with its own reading view
        let again = lib.add_paper(meta(), Some(b"%PDF-1.7 second".to_vec()), Some(b"epub two".to_vec()), Some("text two".into())).unwrap();
        assert_eq!(again.id, p.id);
        assert_eq!(read(&lib, &p.id, FileKind::Pdf).unwrap(), b"%PDF-1.7 first");
        assert_eq!(read(&lib, &p.id, FileKind::Epub).unwrap(), b"epub one", "a reading view (and its highlights) is never replaced by adding again");
        assert_eq!(read(&lib, &p.id, FileKind::Fulltext).unwrap(), b"text one");
        // a reading view alone (a web page's, the publisher's XML): the one there stays too
        lib.add_paper(meta(), None, Some(b"epub three".to_vec()), Some("text three".into())).unwrap();
        assert_eq!(read(&lib, &p.id, FileKind::Epub).unwrap(), b"epub one");
        assert_eq!(read(&lib, &p.id, FileKind::Fulltext).unwrap(), b"text one");
    }

    #[test]
    fn only_missing_files_are_filled_in_as_a_set() {
        let t = tempfile::tempdir().unwrap();
        let lib = library(t.path());
        // a paper with a PDF and no reading view: another PDF's reading view isn't put beside it
        let p = lib.add_paper(meta(), Some(b"%PDF-1.7 mine".to_vec()), None, None).unwrap();
        let f = lib.add_missing_files(p.id.clone(), Some(b"%PDF-1.7 theirs".to_vec()), Some(b"their epub".to_vec()), Some("their text".into())).unwrap();
        assert_eq!(f, MissingFiles { kept_other_pdf: true, ..Default::default() });
        assert!(read(&lib, &p.id, FileKind::Epub).is_none() && read(&lib, &p.id, FileKind::Fulltext).is_none());
        assert_eq!(read(&lib, &p.id, FileKind::Pdf).unwrap(), b"%PDF-1.7 mine");
        // the same PDF again, with a reading view made from it: that fills in
        let f = lib.add_missing_files(p.id.clone(), Some(b"%PDF-1.7 mine".to_vec()), Some(b"my epub".to_vec()), Some("my text".into())).unwrap();
        assert_eq!(f, MissingFiles { same_pdf: true, reading_view_added: true, ..Default::default() });
        assert_eq!(read(&lib, &p.id, FileKind::Epub).unwrap(), b"my epub");
        assert_eq!(read(&lib, &p.id, FileKind::Fulltext).unwrap(), b"my text");
        assert!(lib.paper(p.id.clone()).unwrap().has_epub);

        // a paper with only a reading view gets a PDF; its reading view stays
        let q = lib.add_paper(PaperMeta { doi: "10.1000/attach.2".into(), ..meta() }, None, Some(b"publisher epub".to_vec()), Some("publisher text".into())).unwrap();
        let f = lib.add_missing_files(q.id.clone(), Some(b"%PDF-1.7 q".to_vec()), Some(b"pdf epub".to_vec()), Some("pdf text".into())).unwrap();
        assert_eq!(f, MissingFiles { pdf_added: true, ..Default::default() });
        assert_eq!(read(&lib, &q.id, FileKind::Epub).unwrap(), b"publisher epub");
        assert_eq!(read(&lib, &q.id, FileKind::Fulltext).unwrap(), b"publisher text", "the text stays with its reading view");
        assert!(lib.paper(q.id.clone()).unwrap().has_pdf);

        // text alone fills in only for a paper with neither a reading view nor text
        let r = lib.add_paper(PaperMeta { doi: "10.1000/attach.3".into(), ..meta() }, None, None, None).unwrap();
        lib.add_missing_files(r.id.clone(), None, None, Some("plain text".into())).unwrap();
        assert_eq!(read(&lib, &r.id, FileKind::Fulltext).unwrap(), b"plain text");
        lib.add_missing_files(r.id.clone(), None, None, Some("other text".into())).unwrap();
        assert_eq!(read(&lib, &r.id, FileKind::Fulltext).unwrap(), b"plain text");
        assert!(matches!(lib.add_missing_files("no-such".into(), None, None, None), Err(CoreError::NotFound(_))));
    }

    #[test]
    fn a_pdf_only_in_the_cloud_is_kept_and_not_taken_for_the_same() {
        let t = tempfile::tempdir().unwrap();
        let lib = library(t.path());
        let p = lib.add_paper(meta(), None, None, None).unwrap();
        // an iCloud placeholder: there, but not on this device to compare
        let dir = t.path().join("lib").join("papers").join(&p.id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".paper.pdf.icloud"), b"").unwrap();
        let f = lib.add_missing_files(p.id.clone(), Some(b"%PDF-1.7 x".to_vec()), Some(b"epub".to_vec()), None).unwrap();
        assert_eq!(f, MissingFiles { kept_other_pdf: true, ..Default::default() });
        assert!(!dir.join("paper.pdf").exists() && !dir.join("book.epub").exists());
        assert!(!lib.pdf_replace_impact(p.id.clone(), Some(b"%PDF-1.7 x".to_vec())).same);
    }

    #[test]
    fn replace_pdf_says_what_it_does_to_the_highlights() {
        let t = tempfile::tempdir().unwrap();
        let lib = library(t.path());
        let p = lib.add_paper(meta(), Some(b"%PDF-1.7 v1".to_vec()), Some(b"epub".to_vec()), Some("text".into())).unwrap();
        let none = lib.pdf_replace_impact(p.id.clone(), Some(b"%PDF-1.7 v2".to_vec()));
        assert_eq!((none.same, none.pdf_marks, none.drawn_pages), (false, 0, 0));
        assert!(none.warning.contains("only the PDF changes"), "{}", none.warning);
        assert!(lib.pdf_replace_impact(p.id.clone(), Some(b"%PDF-1.7 v1".to_vec())).same);

        highlight(&lib, &p.id, "pdf", "a highlight in the PDF");
        highlight(&lib, &p.id, "pdf:3", "another on page four");
        highlight(&lib, &p.id, "epub:ch1.xhtml", "one in the reading view");
        let dir = t.path().join("lib").join("papers").join(&p.id);
        std::fs::write(dir.join("ink-page-2.drawing"), b"ink").unwrap();
        std::fs::write(dir.join(".ink-page-5.drawing.icloud"), b"").unwrap();
        std::fs::write(dir.join("ink-page-x.drawing"), b"not a page").unwrap();
        let i = lib.pdf_replace_impact(p.id.clone(), Some(b"%PDF-1.7 v2".to_vec()));
        assert_eq!((i.same, i.pdf_marks, i.drawn_pages), (false, 2, 2), "{i:?}");
        assert!(i.warning.starts_with("2 highlights and notes were made in this PDF."), "{}", i.warning);
        assert!(i.warning.contains("Pencil drawings on 2 pages"), "{}", i.warning);
        assert_eq!(replace_warning(1, 1).matches("1 ").count(), 2);
        assert!(replace_warning(1, 0).starts_with("1 highlight or note was made"));
    }
}
