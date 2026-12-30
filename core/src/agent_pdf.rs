//! An agent gives a paper a PDF from a file on this computer (lunta-mcp's attach_pdf), and the
//! user can undo it in Agent Changes.
//!
//! Files aren't in the change logs, so the attach is written as an op of its own in the agent's
//! log (`OpKind::PdfAttached`): the file's name, size and fingerprint, and, when the paper had a
//! PDF, the name it is kept under. The PDF it had is never deleted: as Recently Deleted and Merge
//! Duplicates keep a paper's files, it is copied whole to a name of its own in the paper's folder
//! ("paper-replaced-<ms>.pdf", a plain file there, so it syncs to the other devices like any
//! paper file) before the new one goes in. Undo (`agent_changes`) takes the attached PDF away
//! again, or puts the kept one back in its place, only while the PDF is still the one the agent
//! attached (same size and fingerprint) and nothing was made in it since (highlights or notes in
//! the PDF, Pencil drawings); otherwise it is "changed since" and left.
//!
//! Only to a paper the agent can see: never one kept away from AI (the agent's library doesn't
//! have it, and this refuses it too), nor one in Recently Deleted. The reading view isn't remade
//! from the new PDF: the agent is told so, and can ask for that separately.

use crate::model::*;
use crate::{Library, OpKind};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The largest PDF an agent may attach (as for the manuscript PDFs agents have read).
pub const MAX_PDF_BYTES: u64 = 200_000_000;

/// The PDF a paper had before an agent replaced it, kept in the paper's folder.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct KeptPdf {
    /// Its name in the paper's folder ("paper-replaced-1767000000000.pdf").
    pub file: String,
    pub size: u64,
    pub fingerprint: String,
}

/// What `agent_attach_pdf` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfAttach {
    /// The paper's PDF is byte for byte this one already: nothing was changed.
    pub same: bool,
    /// The PDF the paper had, and the name it is kept under now; None: it had none.
    pub kept: Option<String>,
    /// The paper has a reading view (made from the PDF it had, if any; not remade).
    pub has_reading_view: bool,
}

/// FNV-1a, 64 bits: the same on every device and build (no dependency the Apple build lacks).
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn add(&mut self, data: &[u8]) {
        for b in data {
            self.0 ^= *b as u64;
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn text(&self) -> String {
        format!("fnv1a64:{:016x}", self.0)
    }
}

/// A file's fingerprint as `PdfAttached` keeps it ("fnv1a64:<16 hex digits>"): to tell whether the
/// PDF is still the one an agent attached, not as a defence against someone forging a file.
pub fn fingerprint(data: &[u8]) -> String {
    let mut h = Fnv::new();
    h.add(data);
    h.text()
}

/// The size and fingerprint of the file at `p`, read in pieces.
pub fn fingerprint_file(p: &Path) -> std::io::Result<(u64, String)> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Fnv::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.add(&buf[..k]);
        n += k as u64;
    }
    Ok((n, h.text()))
}

/// Whether `d` is a whole PDF, as far as its first and last bytes tell: "%PDF-" in the first KB
/// (as PDF readers allow) and "%%EOF" in the last 4 KB (a download cut short, or a web page saved
/// with a .pdf name, has none).
pub fn looks_like_pdf(d: &[u8]) -> bool {
    let head = &d[..d.len().min(1024)];
    let tail = &d[d.len().saturating_sub(4096)..];
    head.windows(5).any(|w| w == b"%PDF-") && tail.windows(5).any(|w| w == b"%%EOF")
}

/// The bytes of the PDF at `p` (a path already made canonical, `agent_folders::check_own_file`):
/// a plain file, opened without following a link, at most `MAX_PDF_BYTES`, and a whole PDF.
pub fn read_pdf_file(p: &Path) -> std::result::Result<Vec<u8>, String> {
    let shown = p.display();
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK: a named pipe with a .pdf name doesn't hang the server
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: a link is opened as itself, and refused below
        opts.custom_flags(0x0020_0000);
    }
    let f = opts.open(p).map_err(|e| format!("can't read {shown}: {e}"))?;
    let m = f.metadata().map_err(|e| format!("can't read {shown}: {e}"))?;
    if !m.file_type().is_file() {
        return Err(format!("{shown} isn't a plain file"));
    }
    if m.len() > MAX_PDF_BYTES {
        return Err(format!("{shown} is larger than {} MB, the most Lunta attaches for an agent", MAX_PDF_BYTES / 1_000_000));
    }
    let mut d = Vec::with_capacity(m.len() as usize);
    f.take(MAX_PDF_BYTES + 1).read_to_end(&mut d).map_err(|e| format!("can't read {shown}: {e}"))?;
    if d.len() as u64 > MAX_PDF_BYTES {
        return Err(format!("{shown} is larger than {} MB, the most Lunta attaches for an agent", MAX_PDF_BYTES / 1_000_000));
    }
    if !looks_like_pdf(&d) {
        return Err(format!(
            "{shown} isn't a PDF, or not a whole one (it doesn't start and end as a PDF does: a web page saved as .pdf, or a download cut short?)"
        ));
    }
    Ok(d)
}

/// "1.2 MB", "340 KB"
pub fn size_text(n: u64) -> String {
    if n < 1_000_000 {
        format!("{} KB", n.div_ceil(1000).max(1))
    } else {
        format!("{:.1} MB", n as f64 / 1_000_000.0)
    }
}

/// The name a source file is shown by: its last part, without control characters, at most 120
/// characters; "PDF" when there's nothing left.
pub fn shown_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars().filter(|c| !c.is_control()).take(120).collect();
    let clean = clean.trim().to_string();
    if clean.is_empty() {
        "PDF".into()
    } else {
        clean
    }
}

/// Whether `name` is one `agent_attach_pdf` keeps a replaced PDF under.
pub fn is_kept_name(name: &str) -> bool {
    crate::store::is_plain_name(name) && name.starts_with("paper-replaced-") && name.ends_with(".pdf")
}

/// A name in `dir` for the PDF being replaced, not taken yet.
fn kept_name(dir: &Path, at: i64) -> String {
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("paper-replaced-{at}.pdf") } else { format!("paper-replaced-{at}-{n}.pdf") };
        if std::fs::symlink_metadata(dir.join(&name)).is_err() && std::fs::symlink_metadata(dir.join(format!(".{name}.icloud"))).is_err() {
            return name;
        }
        n += 1;
    }
}

/// Copies `from` to `dir/name` whole: into a hidden temporary file first (no sync takes it),
/// then renamed to its name. Returns what was written, as size and fingerprint.
fn copy_whole(from: &Path, dir: &Path, name: &str, device: &str) -> Result<(u64, String)> {
    let tmp: PathBuf = dir.join(format!(".{name}.tmp-{device}"));
    let done = std::fs::copy(from, &tmp).and_then(|_| fingerprint_file(&tmp)).and_then(|f| std::fs::rename(&tmp, dir.join(name)).map(|_| f));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(done?)
}

impl Library {
    /// Gives the paper `data` as its PDF, for an agent, written in the agent's log so Agent
    /// Changes lists it and Undo takes it back (see the module's note). `name`: the file it came
    /// from, for showing. A paper with a PDF keeps it unless `replace`; then the PDF it had is
    /// kept beside it (`PdfAttach::kept`). Refused for a paper kept away from AI, one in Recently
    /// Deleted, data that isn't a whole PDF, and a PDF that is only in the cloud (not on this
    /// device: it can't be kept). The reading view isn't remade.
    pub fn agent_attach_pdf(&self, id: String, data: Vec<u8>, name: String, replace: bool) -> Result<PdfAttach> {
        if data.len() as u64 > MAX_PDF_BYTES {
            return Err(CoreError::Invalid(format!("the PDF is larger than {} MB", MAX_PDF_BYTES / 1_000_000)));
        }
        if !looks_like_pdf(&data) {
            return Err(CoreError::Invalid("that isn't a PDF, or not a whole one".into()));
        }
        let name = shown_name(&name);
        let kept = {
            let mut g = self.inner.lock().unwrap();
            let Some(p) = g.state.papers.get(&id) else {
                return Err(CoreError::NotFound(id));
            };
            if p.keep_from_ai || g.state.hidden_from_ai.contains_key(&id) {
                return Err(CoreError::Invalid("the paper is kept away from AI: an agent can't change its PDF".into()));
            }
            let title = p.meta.title.clone();
            let dir = g.store.checked_dir(&id)?;
            let kept = if g.store.has_file(&id, FileKind::Pdf) {
                let Some(cur) = g.store.local_file(&id, FileKind::Pdf) else {
                    return Err(CoreError::Invalid(format!(
                        "the PDF of “{title}” isn't on this device yet (it is in the cloud), so it can't be kept: open the paper in Lunta so it is downloaded, then try again. Nothing was changed."
                    )));
                };
                if g.store.same_file(&id, FileKind::Pdf, &data) {
                    return Ok(PdfAttach { same: true, kept: None, has_reading_view: g.store.has_file(&id, FileKind::Epub) });
                }
                if !replace {
                    return Err(CoreError::Invalid(format!(
                        "“{title}” has a PDF already. Pass replace: true to replace it (the PDF it has is kept, and Undo in Agent Changes puts it back). Nothing was changed."
                    )));
                }
                let file = kept_name(&dir, now_ms());
                let device = g.store.device.clone();
                let (size, fingerprint) = copy_whole(&cur, &dir, &file, &device)?;
                Some(KeptPdf { file, size, fingerprint })
            } else {
                None
            };
            g.store.write_file(&id, FileKind::Pdf, &data)?;
            g.write(OpKind::PdfAttached { paper: id.clone(), name, size: data.len() as u64, fingerprint: fingerprint(&data), replaced: kept.clone() })?;
            kept
        };
        self.reindex()?;
        let has_reading_view = self.inner.lock().unwrap().store.has_file(&id, FileKind::Epub);
        Ok(PdfAttach { same: false, kept: kept.map(|k| k.file), has_reading_view })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf(text: &str) -> Vec<u8> {
        format!("%PDF-1.4\n% {text}\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF\n").into_bytes()
    }

    #[test]
    fn a_pdf_is_known_by_its_first_and_last_bytes() {
        assert!(looks_like_pdf(&pdf("x")));
        // a little junk before the header and after %%EOF, as PDF readers allow
        let mut d = b"\xef\xbb\xbf".to_vec();
        d.extend(pdf("x"));
        d.extend(b"\n\n");
        assert!(looks_like_pdf(&d));
        assert!(!looks_like_pdf(b"<html><body>Sign in</body></html>"));
        assert!(!looks_like_pdf(b"%PDF-1.7\n1 0 obj << >> endobj\n"), "cut short: no %%EOF");
        assert!(!looks_like_pdf(b""));
    }

    #[test]
    fn fingerprints_are_the_same_for_the_same_bytes_only() {
        assert_eq!(fingerprint(b""), "fnv1a64:cbf29ce484222325");
        assert_eq!(fingerprint(b"a"), "fnv1a64:af63dc4c8601ec8c");
        assert_ne!(fingerprint(&pdf("one")), fingerprint(&pdf("two")));
        let d = std::env::temp_dir().join(format!("lunta-agent-pdf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        // larger than one read, so the pieces are joined right
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(d.join("f"), &big).unwrap();
        assert_eq!(fingerprint_file(&d.join("f")).unwrap(), (big.len() as u64, fingerprint(&big)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_and_sizes_as_shown() {
        assert_eq!(shown_name("/Users/me/Downloads/smith2020.pdf"), "smith2020.pdf");
        assert_eq!(shown_name("C:\\Users\\me\\smith.pdf"), "smith.pdf");
        assert_eq!(shown_name("odd\u{7}name.pdf"), "oddname.pdf");
        assert_eq!(shown_name("/"), "PDF");
        assert_eq!(size_text(30), "1 KB");
        assert_eq!(size_text(340_000), "340 KB");
        assert_eq!(size_text(1_234_567), "1.2 MB");
        assert!(is_kept_name("paper-replaced-1767000000000.pdf"));
        assert!(is_kept_name("paper-replaced-1767000000000-2.pdf"));
        assert!(!is_kept_name("paper.pdf") && !is_kept_name("../paper-replaced-1.pdf") && !is_kept_name(".paper-replaced-1.pdf"));
    }

    #[test]
    fn reads_only_a_plain_whole_pdf() {
        let d = std::env::temp_dir().join(format!("lunta-agent-pdf-read-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("ok.pdf"), pdf("ok")).unwrap();
        std::fs::write(d.join("page.pdf"), "<html>Sign in</html>").unwrap();
        assert_eq!(read_pdf_file(&d.join("ok.pdf")).unwrap(), pdf("ok"));
        assert!(read_pdf_file(&d.join("page.pdf")).unwrap_err().contains("isn't a PDF"));
        assert!(read_pdf_file(&d.join("none.pdf")).unwrap_err().starts_with("can't read"));
        assert!(read_pdf_file(&d).is_err(), "a folder");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.join("ok.pdf"), d.join("link.pdf")).unwrap();
            assert!(read_pdf_file(&d.join("link.pdf")).is_err(), "a link isn't followed");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
