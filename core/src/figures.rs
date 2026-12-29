//! Find a paper by its figure: the figures and tables of every reading view, with their labels
//! and captions, in this device's search index (`index.rs`, the `figures` table), so a caption
//! can be searched across the library or a folder, and a folder's figures shown as a grid.
//!
//! Derived from the reading views (each paper's `book.epub`), read straight from the EPUB without
//! unpacking it, so nothing goes through the change log: every device builds its own, again when
//! a reading view changes (its file's size and date). A figure is what the reader's figure script
//! (FigureViewer.swift, `luntaFigures`) takes as one: the outermost `<figure>` or `.fig`, its
//! caption the `<figcaption>` or `.caption` in it, else a `.caption` just after it starting
//! "Fig"; one with a table and no image, LaTeXML's `ltx_table` or a caption starting "Table" is
//! a table, as are the converter's `.table-wrap` and a `<table>` with a `<caption>`. A figure's
//! image is its first `<img>`, kept by its path in the EPUB (`figure_image_path` finds the file
//! in the reading view unpacked on this device).

use crate::convert::html;
use crate::convert::xml::Node;
use crate::model::*;
use crate::Library;
use regex::Regex;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FigureKind {
    Figure,
    Table,
}

impl FigureKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FigureKind::Figure => "figure",
            FigureKind::Table => "table",
        }
    }
    pub fn parse(s: &str) -> FigureKind {
        if s == "table" {
            FigureKind::Table
        } else {
            FigureKind::Figure
        }
    }
}

/// A figure or table of a paper's reading view.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct PaperFigure {
    pub paper_id: String,
    pub kind: FigureKind,
    /// Its place among the reading view's figures and tables (from 0, in reading order).
    pub order: u32,
    /// "Figure 3", "Extended Data Fig. 2", "Table 1"; "Figure" (or "Graphical abstract") for one
    /// without a label.
    pub label: String,
    /// The caption after the label (title and legend), reference numbers left out.
    pub caption: String,
    /// The image's path inside the EPUB ("EPUB/images/fig3.png"); "" for a table without one.
    pub image: String,
}

/// A figure whose label or caption matches a search.
#[derive(uniffi::Record, Clone, Debug)]
pub struct FigureHit {
    pub figure: PaperFigure,
    /// The paper's title and first author's family name with the year ("Kukanja 2024"), for the list.
    pub title: String,
    pub byline: String,
    /// The caption around the match, the matched words in [brackets].
    pub snippet: String,
    pub score: f64,
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn label_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*((?:Extended\s+Data\s+|Supplementa(?:ry|l)\s+|Suppl?\.\s*)?(?:Figure|Fig|Table)s?\.?\s*(?:S?\d+(?:[.\-–]\d+)*|[A-Z](?:[.\-–]\d+)+)[A-Za-z]?)").unwrap()
    })
}

/// The label at the start of a caption ("Figure 3", "Fig. 2b", "Table S1") and the rest after
/// it and its separator (". ", " | ", ": "); no label: ("", the caption).
pub fn split_label(caption: &str) -> (String, String) {
    let c = norm(caption);
    if let Some(m) = label_re().find(&c) {
        let after = &c[m.end()..];
        // a label ends at a word's end ("Figure 3" but not "Figures 3D-rendered", "Table 1a" not "Table 1ab")
        let mut chars = after.chars();
        let ok = match chars.next() {
            None => true,
            Some(ch) => !ch.is_alphanumeric() && !(ch == '.' && chars.next().is_some_and(|d| d.is_ascii_digit())),
        };
        if ok {
            let label = m.as_str().trim().trim_end_matches(['.', ':', '|', '—', '–', '-']).trim().to_string();
            let rest = after.trim_start_matches(|ch: char| ch.is_whitespace() || ".:|—–-".contains(ch)).to_string();
            return (label, rest);
        }
    }
    (String::new(), c)
}

pub(crate) fn is_box(n: Node) -> bool {
    n.name() == "figure" || n.has_class("fig")
}

/// Text of a caption as the reader shows it: reference numbers (a linked superscript) left out,
/// whitespace runs as one space.
pub(crate) fn caption_text(n: Node) -> String {
    fn rec(n: Node, out: &mut String) {
        for c in n.children() {
            if c.is_text() {
                out.push_str(c.text());
                continue;
            }
            match c.name() {
                "script" | "style" => continue,
                "sup" if c.first_descendant("a").is_some() || c.has_ancestor(|a| a.name() == "a") => continue,
                // a block inside the caption (a <p> of the legend) is a space apart from the one before
                "p" | "div" | "br" | "li" => out.push(' '),
                _ => {}
            }
            rec(c, out);
        }
    }
    let mut s = String::new();
    rec(n, &mut s);
    norm(&s)
}

fn next_element<'a>(n: Node<'a>) -> Option<Node<'a>> {
    let p = n.parent()?;
    let mut seen = false;
    for c in p.children() {
        if seen && !c.is_text() {
            return Some(c);
        }
        if seen && c.is_text() && !c.text().trim().is_empty() {
            return None;
        }
        if c.id == n.id {
            seen = true;
        }
    }
    None
}

pub(crate) fn caption_of<'a>(b: Node<'a>) -> Option<Node<'a>> {
    if let Some(c) = b.elements().find(|c| c.name() == "figcaption" || c.has_class("caption")) {
        return Some(c);
    }
    if let Some(c) = b.first(|c| c.name() == "figcaption" || c.has_class("caption")) {
        return Some(c);
    }
    let next = next_element(b)?;
    let fig = Regex::new(r"(?i)^\s*(Supplementa(ry|l)\s+|Extended\s+Data\s+)?Fig").unwrap();
    (next.has_class("caption") && fig.is_match(&next.all_text())).then_some(next)
}

fn resolve(base: &str, src: &str) -> String {
    let src = src.split(['?', '#']).next().unwrap_or("");
    if src.contains("://") || src.starts_with("data:") || src.is_empty() {
        return String::new();
    }
    let src = src.replace("%20", " ");
    let mut parts: Vec<&str> = if src.starts_with('/') { vec![] } else { base.split('/').filter(|p| !p.is_empty()).collect() };
    for p in src.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(p),
        }
    }
    parts.join("/")
}

/// The figures and tables in one section of a reading view (`base`: the section's folder in the
/// EPUB, for its images' paths), in reading order.
pub fn figures_in_html(xhtml: &str, base: &str) -> Vec<(FigureKind, String, String, String)> {
    let doc = html::parse(xhtml);
    let root = doc.root();
    let mut out = vec![];
    let fig_caption = Regex::new(r"(?i)^\s*(Supplementa(ry|l)\s+)?Table\s").unwrap();
    for n in root.all(|n| is_box(n) || n.has_class("table-wrap") || (n.name() == "table" && n.child("caption").is_some())) {
        // only the outermost: a figure in a figure (panels) is part of it
        if n.has_ancestor(|a| is_box(a) || a.has_class("table-wrap")) {
            continue;
        }
        let img = n.first_descendant("img");
        let (kind, cap) = if is_box(n) {
            let cap = caption_of(n);
            let table = n.has_class("ltx_table")
                || (n.first_descendant("table").is_some() && img.is_none())
                || cap.is_some_and(|c| fig_caption.is_match(&c.all_text()));
            (if table { FigureKind::Table } else { FigureKind::Figure }, cap)
        } else if n.name() == "table" {
            (FigureKind::Table, n.child("caption"))
        } else {
            (FigureKind::Table, n.first(|c| c.has_class("caption") || c.name() == "caption"))
        };
        let alt = img.and_then(|i| i.attr("alt")).map(norm).unwrap_or_default();
        let text = cap.map(caption_text).unwrap_or_default();
        let (mut label, mut caption) = split_label(&text);
        if label.is_empty() {
            let (l, _) = split_label(&alt);
            label = l;
        }
        if text.is_empty() && caption.is_empty() {
            caption = alt.clone();
        }
        let image = img.and_then(|i| i.attr("src")).map(|s| resolve(base, s)).unwrap_or_default();
        if image.is_empty() && caption.is_empty() && label.is_empty() {
            continue; // an empty box (an equation's, a layout's)
        }
        if label.is_empty() {
            let near = format!("{alt} {} {image}", n.attr("id").unwrap_or("")).to_lowercase();
            label = if kind == FigureKind::Table {
                "Table".into()
            } else if (near.contains("graphical") && near.contains("abstract")) || Regex::new(r"\bga\d*\b").unwrap().is_match(&near) {
                "Graphical abstract".into()
            } else {
                "Figure".into()
            };
        }
        out.push((kind, label, caption, image));
    }
    out
}

fn xml_attr(text: &str, tag: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"<{tag}\b[^>]*\s{name}="([^"]*)""#)).ok()?;
    re.captures(text).map(|c| c[1].replace("&amp;", "&"))
}

/// The figures and tables of a reading view, read from its EPUB without unpacking it.
pub fn figures_in_epub(paper: &str, epub: &Path) -> Result<Vec<PaperFigure>> {
    let f = std::fs::File::open(epub)?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| CoreError::Invalid(format!("not an EPUB: {e}")))?;
    let mut read = |name: &str| -> Option<String> {
        let mut s = String::new();
        zip.by_name(name).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let container = read("META-INF/container.xml").ok_or_else(|| CoreError::Invalid("EPUB without container".into()))?;
    let opf_path = xml_attr(&container, "rootfile", "full-path").ok_or_else(|| CoreError::Invalid("EPUB without rootfile".into()))?;
    let opf = read(&opf_path).ok_or_else(|| CoreError::Invalid("EPUB without its package".into()))?;
    let opf_dir = opf_path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    let item_re = Regex::new(r"<item\s[^>]*>").unwrap();
    let items: Vec<(String, String)> = item_re
        .find_iter(&opf)
        .filter_map(|m| Some((xml_attr(m.as_str(), "item", "id")?, xml_attr(m.as_str(), "item", "href")?)))
        .collect();
    let spine_re = Regex::new(r#"<itemref\s[^>]*idref="([^"]+)""#).unwrap();
    let mut out = vec![];
    for c in spine_re.captures_iter(&opf) {
        let Some((_, href)) = items.iter().find(|(id, _)| *id == c[1]) else { continue };
        let path = resolve(&opf_dir, href);
        if path.rsplit('/').next() == Some("cover.xhtml") {
            continue;
        }
        let Some(text) = read(&path) else { continue };
        let base = path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        for (kind, label, caption, image) in figures_in_html(&text, &base) {
            out.push(PaperFigure { paper_id: paper.into(), kind, order: out.len() as u32, label, caption, image });
        }
    }
    Ok(out)
}

/// What a reading view's figures were read from: its file's size and modification time.
fn epub_sig(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    Some(format!("{}-{t}", m.len()))
}

#[uniffi::export]
impl Library {
    /// Reads the figures and tables of the reading views new or changed since they were last read
    /// (`ids`: these papers only; None: the whole library) into this device's index, and forgets
    /// those of papers no longer in the library. Reading views only in iCloud or Google Drive are
    /// left until they are here. Returns how many papers were read. `search_figures` and
    /// `paper_figures` call it first; an app may call it ahead, off the main thread.
    pub fn index_figures(&self, ids: Option<Vec<String>>) -> Result<u32> {
        let todo: Vec<(String, std::path::PathBuf, String)> = {
            let mut g = self.inner.lock().unwrap();
            let keep: std::collections::BTreeSet<String> = g.state.papers.keys().cloned().collect();
            g.index.remove_missing_figures(&keep)?;
            let wanted: Vec<String> = match &ids {
                Some(v) => v.iter().filter(|i| keep.contains(*i)).cloned().collect(),
                None => keep.iter().cloned().collect(),
            };
            let mut todo = vec![];
            for id in wanted {
                let path = g.store.file_path(&id, FileKind::Epub);
                let Some(sig) = epub_sig(&path) else {
                    // no reading view here: none listed (one deleted since is forgotten)
                    if !g.store.has_file(&id, FileKind::Epub) && g.index.figures_signature(&id)?.is_some() {
                        g.index.set_figures(&id, &[], "")?;
                    }
                    continue;
                };
                if g.index.figures_signature(&id)?.as_deref() != Some(sig.as_str()) {
                    todo.push((id, path, sig));
                }
            }
            todo
        };
        let mut n = 0;
        for (id, path, sig) in todo {
            // read without the library locked (a big book takes a moment); an unreadable one is kept as none
            let figs = figures_in_epub(&id, &path).unwrap_or_default();
            self.inner.lock().unwrap().index.set_figures(&id, &figs, &sig)?;
            n += 1;
        }
        Ok(n)
    }

    /// Figures and tables whose label or caption matches `query` (every word, as a prefix;
    /// "quoted phrases"), best first, in these papers only (a folder's) or the whole library.
    pub fn search_figures(&self, query: String, limit: u32, ids: Option<Vec<String>>) -> Result<Vec<FigureHit>> {
        self.index_figures(ids.clone())?;
        let g = self.inner.lock().unwrap();
        let only: Option<std::collections::HashSet<String>> = ids.map(|v| v.into_iter().collect());
        let keep = |id: &str| g.state.papers.contains_key(id) && only.as_ref().map_or(true, |o| o.contains(id));
        let hits = g.index.search_figures(&query, limit, &keep)?;
        Ok(hits
            .into_iter()
            .map(|(figure, snippet, score)| {
                let p = &g.state.papers[&figure.paper_id];
                FigureHit { title: p.meta.title.clone(), byline: byline(&p.meta), figure, snippet, score }
            })
            .collect())
    }

    /// The figures and tables of these papers (a folder's), paper by paper in the order given,
    /// each in reading order: for a grid of them.
    pub fn paper_figures(&self, ids: Vec<String>) -> Result<Vec<PaperFigure>> {
        self.index_figures(Some(ids.clone()))?;
        let g = self.inner.lock().unwrap();
        let mut out = vec![];
        for id in ids.iter().filter(|i| g.state.papers.contains_key(*i)) {
            out.extend(g.index.figures_of(id)?);
        }
        Ok(out)
    }

    /// The file of a figure's image (`PaperFigure::image`) in the paper's reading view on this
    /// device (unpacked into the cache as the reader does); None when the reading view isn't here.
    pub fn figure_image_path(&self, paper: String, image: String) -> Option<String> {
        if image.is_empty() || image.split('/').any(|p| p == "..") {
            return None;
        }
        let book = self.open_epub(paper).ok()?;
        let p = Path::new(&book.dir).join(&image);
        p.exists().then(|| p.to_string_lossy().into())
    }
}

/// "Kukanja et al. 2024", for a hit's line.
fn byline(m: &PaperMeta) -> String {
    let first = m.authors.first().map(|a| crate::family_name(a.clone())).unwrap_or_default();
    let who = match m.authors.len() {
        0 => String::new(),
        1 => first,
        2 => format!("{first} & {}", crate::family_name(m.authors[1].clone())),
        _ => format!("{first} et al."),
    };
    norm(&format!("{who} {}", m.year()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(split_label("Figure 3. UMAP of microglia."), ("Figure 3".into(), "UMAP of microglia.".into()));
        assert_eq!(split_label("Fig. 2 | Lesions grow"), ("Fig. 2".into(), "Lesions grow".into()));
        assert_eq!(split_label("Extended Data Fig. 4: Gating"), ("Extended Data Fig. 4".into(), "Gating".into()));
        assert_eq!(split_label("Table S1 Primers used"), ("Table S1".into(), "Primers used".into()));
        assert_eq!(split_label("Figure 1.2 Sample code"), ("Figure 1.2".into(), "Sample code".into()));
        assert_eq!(split_label("Figures show lesions"), ("".into(), "Figures show lesions".into()));
        assert_eq!(split_label("Table 1ab extra").0, "");
    }

    #[test]
    fn figures_and_tables_in_a_section() {
        let x = r##"<html><body>
<p>Text.</p>
<figure id="f1"><img src="../images/fig1.png" alt=""/><figcaption><b>Figure 1.</b> Spatial map of <i>MS</i> lesions<sup><a href="#r3">3</a></sup>.</figcaption></figure>
<figure><figure><img src="../images/fig2a.png"/></figure><figure><img src="../images/fig2b.png"/></figure><figcaption>Fig. 2 | Two panels</figcaption></figure>
<div class="table-wrap"><p class="caption">Table 1. Patient characteristics</p><table><tr><td>a</td></tr></table></div>
<figure class="ltx_table"><figcaption>Table 2: Results</figcaption><table><tr><td>x</td></tr></table></figure>
<figure><img src="ga1.jpg" alt="Graphical abstract"/></figure>
<figure><math><mi>x</mi></math></figure>
<table><caption>Table 3 Doses</caption><tr><td>1</td></tr></table>
</body></html>"##;
        let f = figures_in_html(x, "EPUB/text");
        let short: Vec<(FigureKind, &str, &str, &str)> = f.iter().map(|(k, l, c, i)| (*k, l.as_str(), c.as_str(), i.as_str())).collect();
        assert_eq!(
            short,
            vec![
                (FigureKind::Figure, "Figure 1", "Spatial map of MS lesions.", "EPUB/images/fig1.png"),
                (FigureKind::Figure, "Fig. 2", "Two panels", "EPUB/images/fig2a.png"),
                (FigureKind::Table, "Table 1", "Patient characteristics", ""),
                (FigureKind::Table, "Table 2", "Results", ""),
                (FigureKind::Figure, "Graphical abstract", "Graphical abstract", "EPUB/text/ga1.jpg"),
                (FigureKind::Table, "Table 3", "Doses", ""),
            ]
        );
    }

    #[test]
    fn a_legend_after_its_figure() {
        let x = r#"<body><figure><img src="a.png"/></figure><p class="caption">Fig. 5 Old conversion legend</p><p class="caption">Not a legend</p></body>"#;
        let f = figures_in_html(x, "");
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].1.as_str(), f[0].2.as_str()), ("Fig. 5", "Old conversion legend"));
    }

    fn epub(sections: &[(&str, &str)], images: &[&str]) -> Vec<u8> {
        use std::io::Write;
        use zip::write::SimpleFileOptions;
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let manifest: String = sections.iter().enumerate().map(|(i, (n, _))| format!(r#"<item id="c{i}" href="text/{n}" media-type="application/xhtml+xml"/>"#)).collect();
        let spine: String = (0..sections.len()).map(|i| format!(r#"<itemref idref="c{i}"/>"#)).collect();
        let mut add = |name: &str, data: &[u8]| {
            zw.start_file(name, o).unwrap();
            zw.write_all(data).unwrap();
        };
        add("mimetype", b"application/epub+zip");
        add("META-INF/container.xml", br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="EPUB/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#);
        add("EPUB/content.opf", format!("<package><manifest>{manifest}</manifest><spine>{spine}</spine></package>").as_bytes());
        for (n, body) in sections {
            add(&format!("EPUB/text/{n}"), format!("<?xml version=\"1.0\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body>{body}</body></html>").as_bytes());
        }
        for i in images {
            add(&format!("EPUB/images/{i}"), b"png");
        }
        drop(add);
        zw.finish().unwrap().into_inner()
    }

    fn library(dir: &Path, device: &str) -> std::sync::Arc<Library> {
        Library::open(dir.join("lib").to_string_lossy().into(), dir.join(format!("cache-{device}")).to_string_lossy().into(), device.into()).unwrap()
    }

    #[test]
    fn search_captions_across_the_library_and_in_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let lib = library(dir.path(), "mac");
        let a = lib
            .add_paper(
                PaperMeta { title: "Lesions".into(), authors: vec!["Petra Kukanja".into(), "B C".into(), "D E".into()], date: "2024".into(), ..Default::default() },
                None,
                Some(epub(
                    &[
                        ("cover.xhtml", r#"<figure><img src="../images/cover.png"/><figcaption>Figure 9 cover</figcaption></figure>"#),
                        ("ch01.xhtml", r#"<figure><img src="../images/fig1.png"/><figcaption>Figure 1. UMAP of microglia in chronic lesions.</figcaption></figure>"#),
                        ("ch02.xhtml", r#"<div class="table-wrap"><p class="caption">Table 1. Donor characteristics</p><table><tr><td>x</td></tr></table></div><figure><img src="../images/fig2.png"/><figcaption>Figure 2. Iron rim lesions on MRI</figcaption></figure>"#),
                    ],
                    &["cover.png", "fig1.png", "fig2.png"],
                )),
                None,
            )
            .unwrap();
        let b = lib
            .add_paper(
                PaperMeta { title: "Atlas".into(), authors: vec!["Ann Lee".into()], date: "2021".into(), ..Default::default() },
                None,
                Some(epub(&[("ch01.xhtml", r#"<figure><img src="../images/f1.png"/><figcaption>Fig. 1 | Microglia states across the brain</figcaption></figure>"#)], &["f1.png"])),
                None,
            )
            .unwrap();
        lib.add_paper(PaperMeta { title: "No reading view".into(), ..Default::default() }, None, None, None).unwrap();

        let hits = lib.search_figures("microglia".into(), 10, None).unwrap();
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|h| h.figure.paper_id == a.id && h.figure.label == "Figure 1" && h.figure.order == 0 && h.byline == "Kukanja et al. 2024"));
        assert!(hits.iter().any(|h| h.figure.paper_id == b.id && h.snippet.contains("[Microglia]")));
        // the cover isn't a figure of the paper; labels are searched too
        assert!(lib.search_figures("cover".into(), 10, None).unwrap().is_empty());
        let t = lib.search_figures("table donor".into(), 10, None).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].figure.kind, t[0].figure.order), (FigureKind::Table, 1));
        // in a folder: only its papers
        let only_b = lib.search_figures("microglia".into(), 10, Some(vec![b.id.clone()])).unwrap();
        assert_eq!(only_b.len(), 1);
        assert_eq!(only_b[0].figure.paper_id, b.id);

        // the grid: paper by paper, in reading order, with the image found in the unpacked reading view
        let figs = lib.paper_figures(vec![b.id.clone(), a.id.clone()]).unwrap();
        let labels: Vec<&str> = figs.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, vec!["Fig. 1", "Figure 1", "Table 1", "Figure 2"]);
        let img = lib.figure_image_path(a.id.clone(), figs[3].image.clone()).unwrap();
        assert!(img.ends_with("fig2.png") && Path::new(&img).exists());
        assert!(lib.figure_image_path(a.id.clone(), "../../etc/passwd".into()).is_none());

        // a paper moved to Recently Deleted leaves the results
        lib.delete_paper(b.id.clone()).unwrap();
        assert_eq!(lib.search_figures("microglia".into(), 10, None).unwrap().len(), 1);
        // the index is the device's own: another device builds it from the same library
        let ipad = library(dir.path(), "ipad");
        assert_eq!(ipad.search_figures("iron rim".into(), 10, None).unwrap()[0].figure.label, "Figure 2");
    }

    #[test]
    fn a_new_reading_view_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let lib = library(dir.path(), "mac");
        let p = lib
            .add_paper(PaperMeta { title: "P".into(), ..Default::default() }, None, Some(epub(&[("a.xhtml", r#"<figure><img src="../images/x.png"/><figcaption>Figure 1. Old caption</figcaption></figure>"#)], &["x.png"])), None)
            .unwrap();
        assert_eq!(lib.search_figures("old".into(), 5, None).unwrap().len(), 1);
        assert_eq!(lib.index_figures(None).unwrap(), 0);
        std::thread::sleep(std::time::Duration::from_millis(20));
        lib.attach_file(
            p.id.clone(),
            FileKind::Epub,
            epub(&[("a.xhtml", r#"<figure><img src="../images/x.png"/><figcaption>Figure 1. A much newer caption here</figcaption></figure>"#)], &["x.png"]),
        )
        .unwrap();
        assert!(lib.search_figures("old".into(), 5, None).unwrap().is_empty());
        assert_eq!(lib.search_figures("newer".into(), 5, None).unwrap().len(), 1);
    }
}
