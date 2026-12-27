//! Lunta for agents: an MCP server (stdio) and a small command-line tool over the same library
//! the apps use.
//!
//!   lunta-mcp                     run as an MCP server (Claude Code, Claude Desktop, Cursor, …)
//!   lunta-mcp search <query>      search the library
//!   lunta-mcp show <id>           details of a paper
//!   lunta-mcp read <id> [query]   full text (or the passages matching a query)
//!   lunta-mcp cite <id>… [--style apa|harvard|chicago|cell|mla|vancouver|ieee|ama|nature|science|pnas|acs|bibtex|latex|ris]
//!   lunta-mcp path <id> [pdf|epub|text]
//!
//! The agent writes through its own change log (ops/agent-….jsonl), exactly like another device,
//! so it can work while the apps are open, and its changes sync everywhere.

use lunta_core::model::*;
use lunta_core::links::LinkRelation;
use lunta_core::refcite::TextLine;
use lunta_core::{comments, export, placeholders, Library};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::result::Result;

const PROTOCOL: &str = "2025-06-18";

use lunta_core::agent_home::{self, home};

fn library_root() -> PathBuf {
    if let Ok(p) = std::env::var("LUNTA_LIBRARY") {
        return PathBuf::from(p);
    }
    // where the app has its library (iCloud, Google Drive, only on this computer or a folder the user
    // chose, e.g. in OneDrive or on a network drive): the Mac app, or Lunta for Windows and Linux,
    // writes it (core/src/agent_home.rs). Followed even when it isn't there right now (a share not
    // connected): falling back to iCloud or the local folder would read and write an old copy
    if let Ok(p) = std::fs::read_to_string(agent_home::library_root_file()) {
        let p = PathBuf::from(p.trim());
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    if !cfg!(target_os = "macos") {
        // Lunta for Windows and Linux writes library-root whenever it opens a library
        return agent_home::handoff_dir().join("no-library-yet");
    }
    let cloud = home().join("Library/Mobile Documents/iCloud~com~cmlangseth~margins/Documents/Library");
    if cloud.exists() {
        return cloud;
    }
    home().join("Library/Application Support/Margins/Library")
}

fn open() -> Result<Arc<Library>, String> {
    open_at(&library_root())
}

fn open_at(root: &std::path::Path) -> Result<Arc<Library>, String> {
    if !root.exists() {
        if std::fs::read_to_string(agent_home::library_root_file())
            .is_ok_and(|p| std::path::Path::new(p.trim()) == root)
        {
            return Err(format!(
                "The Lunta library folder {} isn't available right now (a network drive that isn't connected, or a \
                 OneDrive or Dropbox folder that's offline?). Connect it, or open the Lunta app to choose it again.",
                root.display()
            ));
        }
        if root.ends_with("no-library-yet") {
            return Err("Lunta hasn't told the agent where its library is yet: open the Lunta app on this computer once.".into());
        }
        return Err(format!("No Lunta library at {} (open the Lunta app once first)", root.display()));
    }
    let cache = agent_home::agent_cache_dir();
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    // one stable id per machine, so the agent's changes form one log
    let idf = cache.join("device-id");
    let device = match std::fs::read_to_string(&idf) {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => {
            let id = format!("agent-{}", &uuid_like()[..8]);
            let _ = std::fs::write(&idf, &id);
            id
        }
    };
    let lib = Library::open(root.display().to_string(), cache.display().to_string(), device).map_err(|e| e.to_string())?;
    apply_remote_files(&lib, root);
    Ok(lib)
}

/// A Mac whose library is in Google Drive and downloads papers when they're opened: the app lists
/// the paper files that are only in Drive (remote-files.json, for this library root). The agent
/// doesn't download them itself (it has no Drive sign-in, and two syncs of one folder would race):
/// they count as present (no find_pdf over a PDF that's in Drive, no "no reading view"), and what
/// needs the file itself says it isn't downloaded. Full texts are always on the Mac, so read_paper
/// and search see every paper. Re-read when the file changes, or when `root` (the library open
/// in `lib`) does.
fn apply_remote_files(lib: &Library, root: &std::path::Path) {
    #[allow(clippy::type_complexity)]
    static SEEN: std::sync::Mutex<Option<(Option<std::time::SystemTime>, PathBuf)>> = std::sync::Mutex::new(None);
    let f = agent_home::remote_files_file();
    let modified = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    let mut seen = SEEN.lock().unwrap();
    let now = (modified, root.to_path_buf());
    if seen.as_ref() == Some(&now) {
        return;
    }
    *seen = Some(now);
    let files = std::fs::read_to_string(&f)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|v| v.get("root").and_then(|r| r.as_str()).map(|r| std::path::Path::new(r) == root).unwrap_or(false))
        .and_then(|v| v.get("files").and_then(|f| f.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()))
        .unwrap_or_default();
    lib.set_remote_files(files);
}

fn uuid_like() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    format!("{:x}{:x}", t, std::process::id())
}

// ---------------------------------------------------------------- helpers

/// Adds a web page by its link: with its reading view (the converter is in this build), else
/// its details only (the app makes the reading view). (paper, note)
fn add_web_page(lib: &Library, url: &str) -> Result<(Paper, Option<String>), String> {
    #[cfg(feature = "convert")]
    {
        let o = lib.add_web_page(url.to_string(), None, None).map_err(|e| e.to_string())?;
        Ok((o.paper, o.note))
    }
    #[cfg(not(feature = "convert"))]
    {
        let page = lunta_core::fetch_web_page(url.to_string()).map_err(|e| e.to_string())?;
        if !page.scholarly_id.is_empty() {
            let meta = lunta_core::resolve_metadata(page.scholarly_id.clone()).map_err(|e| e.to_string())?;
            return Ok((lib.add_paper(meta, None, None, None).map_err(|e| e.to_string())?, None));
        }
        Ok((lib.add_paper(page.meta, None, None, None).map_err(|e| e.to_string())?, Some("Added with its details; Lunta makes the reading view.".into())))
    }
}

/// Find PDF's answer when the paper is free to read on a site that refuses apps its PDF.
fn free_to_read(r: &lunta_core::metadata::ReadableAt) -> String {
    if r.label == "PubMed Central" {
        format!("Free to read at {}, but the site doesn't let apps download the PDF; open it and save the PDF into Lunta", r.url)
    } else {
        format!("Free to read at {}, but Lunta couldn't download the PDF from there; open it and save the PDF into Lunta", r.url)
    }
}

fn summary(p: &Paper) -> Value {
    json!({
        "id": p.id,
        "title": p.meta.title,
        "authors": short_authors(&p.meta.authors),
        "year": p.meta.year(),
        "journal": p.meta.journal,
        "doi": p.meta.doi,
        "cite_key": p.cite_key,
        "read": p.read,
        "starred": p.starred,
        "must_read": p.must_read,
        "tags": p.tags,
        "has_pdf": p.has_pdf,
        "has_full_text": p.has_epub,
    })
}

fn short_authors(a: &[String]) -> String {
    match a.len() {
        0 => String::new(),
        1 | 2 => a.join(", "),
        _ => format!("{} et al.", a[0]),
    }
}

fn details(lib: &Library, p: &Paper) -> Value {
    let cols: HashMap<String, String> = lib.collections().into_iter().map(|c| (c.id, c.name)).collect();
    let file = |k: FileKind| lib.file_path(p.id.clone(), k);
    let notes: Vec<Value> = lib
        .annotations(p.id.clone())
        .into_iter()
        .map(|a| json!({"id": a.id, "kind": format!("{:?}", a.kind).to_lowercase(), "color": a.color, "quote": a.quote, "note": a.note}))
        .collect();
    let not_downloaded: Vec<&str> = [(FileKind::Pdf, "pdf"), (FileKind::Epub, "reading_view_epub"), (FileKind::Audio, "narration_audio")]
        .iter()
        .filter(|(k, _)| lib.file_status(p.id.clone(), *k) == FileStatus::InCloud)
        .map(|(_, n)| *n)
        .collect();
    json!({
        "id": p.id,
        "title": p.meta.title,
        "authors": p.meta.authors,
        "date": p.meta.date,
        "journal": p.meta.journal,
        "volume": p.meta.volume, "issue": p.meta.issue, "pages": p.meta.pages,
        "doi": p.meta.doi, "pmid": p.meta.pmid, "pmcid": p.meta.pmcid, "arxiv": p.meta.arxiv, "url": p.meta.url,
        "abstract": p.meta.abstract_text,
        "keywords": p.meta.keywords,
        "cite_key": p.cite_key,
        "tags": p.tags,
        "collections": p.collections.iter().filter_map(|c| cols.get(c).cloned()).collect::<Vec<_>>(),
        "read": p.read, "starred": p.starred, "must_read": p.must_read,
        "annotations": notes,
        "files": {
            "pdf": file(FileKind::Pdf),
            "reading_view_epub": file(FileKind::Epub),
            "full_text": file(FileKind::Fulltext),
            "narration_audio": file(FileKind::Audio),
        },
        // in iCloud or Google Drive, not downloaded to this Mac (opening the paper in Lunta downloads it)
        "not_downloaded": not_downloaded,
        "open_in_app": format!("lunta://open?id={}", p.id),
        "doi_link": if p.meta.doi.is_empty() { Value::Null } else { json!(format!("https://doi.org/{}", p.meta.doi)) },
    })
}

/// A highlight or note as the tools show it.
fn highlight_json(a: &Annotation, title: Option<&str>) -> Value {
    let mut v = json!({
        "highlight_id": a.id,
        "paper_id": a.paper_id,
        "kind": format!("{:?}", a.kind).to_lowercase(),
        "color": a.color,
        "quote": a.quote.split_whitespace().collect::<Vec<_>>().join(" "),
        "note": a.note,
        "made_in": match a.location.split(':').next().unwrap_or("") { "epub" => "reading view", "pdf" => "pdf", "figure" => "figure", _ => "note on the paper" },
        "created": date(a.created),
    });
    // a region the user marked on a figure's image (read-only here): which figure, where on it
    // (0–1 of the image from its top left), and the start of its caption
    if let Some(r) = lunta_core::figmark::region_of(a) {
        v["kind"] = json!("figure_mark");
        v["figure"] = json!(r.figure);
        v["region"] = json!({"x": r.x, "y": r.y, "width": r.w, "height": r.h, "shape": r.shape});
        v["caption"] = json!(a.suffix);
    }
    if let Some(t) = title {
        v["paper_title"] = json!(t);
    }
    v
}

/// A linked finding for the agent: the link, and both highlights with their papers, `from` the
/// side it was asked from.
fn linked_json(l: &lunta_core::links::LinkedFinding) -> Value {
    let rel = match (l.link.relation, l.outgoing) {
        (LinkRelation::Extends, false) => "extended_by",
        (r, _) => r.key(),
    };
    json!({
        "link_id": l.link.id,
        "relation": rel,
        "reads": format!("{} {} {}", l.highlight_label, lunta_core::links::link_relation_label(l.link.relation, l.outgoing).to_lowercase(), l.other_label),
        "note": l.link.note,
        "from": highlight_json(&l.highlight, Some(&l.highlight_title)),
        "to": highlight_json(&l.other, Some(&l.other_title)),
        "linked": date(l.link.created),
    })
}

/// YYYY-MM-DD for a time in ms since 1970 (UTC).
fn date(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

fn full_text(lib: &Library, id: &str) -> Option<String> {
    let path = lib.file_path(id.to_string(), FileKind::Fulltext)?;
    std::fs::read_to_string(path).ok()
}

fn terms(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| w.len() > 2)
        .map(String::from)
        .collect()
}

/// Paragraphs of the full text that best match a query (simple BM25).
fn passages(text: &str, query: &str, top: usize) -> Vec<(usize, String)> {
    // one paragraph per line; short lines (headings) join the paragraph after them; long ones are split
    let mut chunks: Vec<String> = vec![];
    let mut pending = String::new();
    for line in text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        if line.len() < 80 {
            pending.push_str(line);
            pending.push_str(" — ");
            continue;
        }
        let mut cur = std::mem::take(&mut pending);
        for sentence in line.split_inclusive(". ") {
            if cur.len() + sentence.len() > 1400 && cur.len() > 300 {
                chunks.push(std::mem::take(&mut cur));
            }
            cur.push_str(sentence);
        }
        chunks.push(cur);
    }
    let paras: Vec<&str> = chunks.iter().map(|c| c.as_str()).filter(|p| p.len() > 40).collect();
    best_matches(&paras, query, top).into_iter().map(|i| (i + 1, paras[i].to_string())).collect()
}

/// The texts that best match a query (simple BM25), best first: their indices.
fn best_matches(texts: &[&str], query: &str, top: usize) -> Vec<usize> {
    let q: Vec<String> = terms(query);
    if q.is_empty() {
        return vec![];
    }
    let docs: Vec<Vec<String>> = texts.iter().map(|p| terms(p)).collect();
    let n = docs.len() as f64;
    let avg = docs.iter().map(|d| d.len()).sum::<usize>() as f64 / n.max(1.0);
    let mut df: HashMap<&str, usize> = HashMap::new();
    for t in &q {
        df.insert(t, docs.iter().filter(|d| d.iter().any(|w| w == t)).count());
    }
    let mut scored: Vec<(usize, f64)> = docs
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let mut s = 0.0;
            for t in &q {
                let f = d.iter().filter(|w| *w == t).count() as f64;
                if f == 0.0 {
                    continue;
                }
                let dfi = *df.get(t.as_str()).unwrap_or(&0) as f64;
                let idf = (1.0 + (n - dfi + 0.5) / (dfi + 0.5)).ln();
                s += idf * f * 2.2 / (f + 1.2 * (0.25 + 0.75 * d.len() as f64 / avg.max(1.0)));
            }
            (i, s)
        })
        .filter(|(_, s)| *s > 0.0)
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    scored.into_iter().take(top).map(|(i, _)| i).collect()
}

// ---------------------------------------------------------------- the PDF's own text

/// The PDF's lines with where they are: PDFKit's on a Mac (as the app reads them), else PDFium's
/// where this build has it. Kept for the file last read: an assistant reads a PDF a few pages at a time.
fn pdf_lines(path: &str) -> Result<Vec<TextLine>, String> {
    static LAST: std::sync::Mutex<Option<(String, u64, Option<std::time::SystemTime>, Vec<TextLine>)>> = std::sync::Mutex::new(None);
    let m = std::fs::metadata(path).map_err(|_| "The PDF isn't on this computer (not downloaded yet?)".to_string())?;
    let (len, modified) = (m.len(), m.modified().ok());
    if let Some((p, l, t, lines)) = LAST.lock().unwrap().as_ref() {
        if p == path && *l == len && *t == modified {
            return Ok(lines.clone());
        }
    }
    #[cfg(target_os = "macos")]
    #[allow(unused_mut)]
    let mut lines = pdfkit_lines(path);
    #[cfg(not(target_os = "macos"))]
    #[allow(unused_mut)]
    let mut lines: Option<Vec<TextLine>> = None;
    #[cfg(feature = "pdf")]
    if lines.is_none() {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        lines = Some(lunta_core::convert::pdf::text_lines(&data).map_err(|e| e.to_string())?.0);
    }
    let lines = lines.ok_or("This build can't read PDFs")?;
    *LAST.lock().unwrap() = Some((path.to_string(), len, modified, lines.clone()));
    Ok(lines)
}

/// The PDF's lines as PDFKit reads them (osascript's JavaScript, which reaches PDFKit; nothing to install).
#[cfg(target_os = "macos")]
fn pdfkit_lines(path: &str) -> Option<Vec<TextLine>> {
    const JS: &str = r#"ObjC.import('PDFKit');
function run(argv) {
  var doc = $.PDFDocument.alloc.initWithURL($.NSURL.fileURLWithPath(argv[0]));
  if (doc.isNil()) return '';
  var out = [], n = doc.pageCount;
  for (var i = 0; i < n; i++) {
    var page = doc.pageAtIndex(i), box = page.boundsForBox(0), sel = page.selectionForRect(box);
    if (sel.isNil()) continue;
    var ls = sel.selectionsByLine, m = ls.count, top = box.origin.y + box.size.height;
    for (var k = 0; k < m; k++) {
      var s = ls.objectAtIndex(k), t = s.string.js;
      if (!t || !t.trim()) continue;
      var r = s.boundsForPage(page);
      out.push([i, t.trim(), r.origin.x - box.origin.x, top - r.origin.y - r.size.height, r.origin.x + r.size.width - box.origin.x, top - r.origin.y]);
    }
  }
  return JSON.stringify(out);
}"#;
    let out = std::process::Command::new("/usr/bin/osascript").args(["-l", "JavaScript", "-e", JS, path]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let rows: Vec<(u32, String, f64, f64, f64, f64)> = serde_json::from_slice(&out.stdout).ok()?;
    Some(rows.into_iter().map(|(page, text, left, top, right, bottom)| TextLine { page, text, left, top, right, bottom }).collect())
}

/// A page's text under its number: "[p. 13 (PDF page 14)]" (or "[PDF page 14]" when the PDF has
/// no page numbers printed), then its lines, each after the manuscript's line number when it has them.
fn pdf_page_text(p: &comments::PdfPage) -> String {
    let head = match &p.printed {
        Some(n) => format!("[p. {n} (PDF page {})]", p.pdf_page),
        None => format!("[PDF page {}]", p.pdf_page),
    };
    let body: Vec<String> = p.lines.iter().map(|(n, t)| match n { Some(n) => format!("{n}  {t}"), None => t.clone() }).collect();
    format!("{head}\n{}", body.join("\n"))
}

/// "13", "12-14", "12–14", "3, 5-6": the page numbers asked for.
fn page_ranges(s: &str) -> Option<Vec<(i64, i64)>> {
    let mut out = Vec::new();
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let part = part.trim_start_matches(|c: char| c == 'p' || c == '.' || c.is_whitespace());
        let (a, b): (i64, i64) = match part.split_once(|c| c == '-' || c == '–' || c == '—') {
            Some((a, b)) => (a.trim().parse().ok()?, b.trim().parse().ok()?),
            None => {
                let n = part.parse().ok()?;
                (n, n)
            }
        };
        out.push((a.min(b), a.max(b)));
    }
    (!out.is_empty()).then_some(out)
}

/// read_paper with source "pdf": the PDF's own text layer, page by page.
fn read_pdf(lib: &Library, p: &Paper, a: &Value) -> Result<Value, String> {
    let id = &p.id;
    let Some(path) = lib.file_path(id.clone(), FileKind::Pdf) else {
        return Err("This paper has no PDF in Lunta; read its reading view (source \"reading_view\")".into());
    };
    if lib.file_status(id.clone(), FileKind::Pdf) == FileStatus::InCloud {
        return Err("The PDF isn't downloaded on this computer yet (open it in Lunta once)".into());
    }
    let pages = comments::pdf_pages(&pdf_lines(&path)?);
    if pages.is_empty() {
        return Ok(json!({"id": id, "title": p.meta.title, "source": "pdf", "text": Value::Null,
            "note": "The PDF has no text layer (a scanned PDF?); only the reading view has its text."}));
    }
    let printed = pages.iter().any(|g| g.printed.is_some());
    let numbering = if printed { "p. is the number printed on the page; PDF page counts the PDF's pages" } else { "PDF page counts the PDF's pages (no page numbers are printed on them)" };
    let numbers = if pages.iter().any(|g| g.lines.iter().any(|l| l.0.is_some())) { "; a line starts with its line number in the manuscript's margin" } else { "" };
    let about = format!("The PDF's own text layer (what the PDF says, before Lunta's conversion). {numbering}{numbers}.");
    let label = |g: &comments::PdfPage| g.printed.clone().unwrap_or_else(|| g.pdf_page.to_string());
    if let Some(want) = arg_str(a, "pages") {
        let ranges = page_ranges(&want).ok_or("pages: a page number or range, e.g. \"13\" or \"12-14\"")?;
        // the printed numbers when the PDF has them (else the PDF's own)
        let n = |g: &comments::PdfPage| -> Option<i64> { if printed { g.printed.as_ref()?.parse().ok() } else { Some(g.pdf_page as i64) } };
        let hit: Vec<&comments::PdfPage> = pages.iter().filter(|g| n(g).map(|x| ranges.iter().any(|r| x >= r.0 && x <= r.1)).unwrap_or(false)).take(40).collect();
        if hit.is_empty() {
            return Err(format!(
                "No page {want} in the PDF (its pages are {}–{}{})",
                label(&pages[0]),
                label(pages.last().unwrap()),
                if printed { ", as printed on them" } else { "" }
            ));
        }
        return Ok(json!({"id": id, "title": p.meta.title, "source": "pdf", "about": about,
            "text": hit.iter().map(|g| pdf_page_text(g)).collect::<Vec<_>>().join("\n\n")}));
    }
    let texts: Vec<String> = pages.iter().map(pdf_page_text).collect();
    if let Some(q) = arg_str(a, "query") {
        let refs: Vec<&str> = texts.iter().map(|t| t.as_str()).collect();
        let best = best_matches(&refs, &q, 3);
        return Ok(json!({"id": id, "title": p.meta.title, "source": "pdf", "query": q, "about": about,
            "pages": best.iter().map(|&i| label(&pages[i])).collect::<Vec<_>>(),
            "text": best.iter().map(|&i| texts[i].as_str()).collect::<Vec<_>>().join("\n\n")}));
    }
    let all = texts.join("\n\n");
    let mut v = paged(&all, a);
    v["id"] = json!(id);
    v["title"] = json!(p.meta.title);
    v["source"] = json!("pdf");
    v["about"] = json!(about);
    Ok(v)
}

/// A long text a piece at a time (offset/max_chars).
fn paged(text: &str, a: &Value) -> Value {
    let chars: Vec<char> = text.chars().collect();
    let off = (arg_u(a, "offset", 0) as usize).min(chars.len());
    let max = arg_u(a, "max_chars", 12000).clamp(500, 60000) as usize;
    let end = (off + max).min(chars.len());
    json!({"total_chars": chars.len(), "offset": off,
        "next_offset": if end < chars.len() { json!(end) } else { Value::Null },
        "text": chars[off..end].iter().collect::<String>()})
}

fn style(s: &str) -> Option<CitationStyle> {
    CitationStyle::from_key(s)
}

/// "apa, harvard, …, bibtex or ris", for help and errors.
fn style_keys() -> String {
    CitationStyle::ALL.iter().map(|s| s.key()).collect::<Vec<_>>().join(", ") + ", bibtex, latex or ris"
}

fn cite(lib: &Library, ids: &[String], st: &str) -> Result<String, String> {
    let papers: Vec<Paper> = ids.iter().filter_map(|i| lib.paper(i.clone())).collect();
    if papers.is_empty() {
        return Err("no such papers".into());
    }
    Ok(match st.to_lowercase().as_str() {
        // the papers' fixed citation keys, as in the apps
        "bibtex" | "bib" => lib.export_bibtex(papers.iter().map(|p| p.id.clone()).collect()),
        "latex" | "cite" => lib.latex_cite(papers.iter().map(|p| p.id.clone()).collect()),
        "ris" => export::ris(&papers),
        s => {
            let st = style(s).ok_or(format!("unknown style {s}: use {}", style_keys()))?;
            papers.iter().map(|p| export::citation(p, st)).collect::<Vec<_>>().join("\n")
        }
    })
}

fn collection_id(lib: &Library, name: &str, create: bool) -> Result<String, String> {
    if let Some(c) = lib.collections().into_iter().find(|c| c.name.eq_ignore_ascii_case(name) || c.id == name) {
        return Ok(c.id);
    }
    if !create {
        return Err(format!("no collection called {name}"));
    }
    lib.create_collection(name.to_string(), None).map(|c| c.id).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- tools

fn tools() -> Value {
    fn t(name: &str, desc: &str, props: Value, required: &[&str], read_only: bool) -> Value {
        json!({
            "name": name,
            "description": desc,
            "inputSchema": {"type": "object", "properties": props, "required": required},
            "annotations": {"readOnlyHint": read_only, "openWorldHint": name == "find_new_papers" || name == "add_paper" || name == "find_pdf" || name == "resolve_citations" || name == "check_references"},
        })
    }
    let ids = json!({"type": "array", "items": {"type": "string"}, "description": "Paper ids"});
    json!([
        t("search_papers", "Search the user's Lunta library (titles, authors, abstracts, full text, and the user's highlights and notes). Returns paper summaries with ids.",
          json!({"query": {"type": "string"}, "limit": {"type": "integer", "default": 10}}), &["query"], true),
        t("list_papers", "List papers in the library, optionally filtered (unread, starred, must_read: the user's reading queue, tag, collection) and sorted.",
          json!({"unread": {"type": "boolean"}, "starred": {"type": "boolean"}, "must_read": {"type": "boolean"}, "tag": {"type": "string"},
                 "collection": {"type": "string", "description": "Collection name"},
                 "sort": {"type": "string", "enum": ["added", "year", "title", "author"], "default": "added"},
                 "limit": {"type": "integer", "default": 25}, "offset": {"type": "integer", "default": 0}}), &[], true),
        t("get_paper", "Full details of a paper: metadata, abstract, tags, collections, notes and highlights, and local file paths (PDF, EPUB reading view, full text).",
          json!({"id": {"type": "string"}}), &["id"], true),
        t("read_paper", "Read a paper's full text. With `query`, returns only the best-matching paragraphs (with source \"pdf\": pages); otherwise pages through the text with offset/max_chars. The default text is Lunta's reading view, converted from the PDF, and may have conversion mistakes (lost superscripts, wrapped words or table cells, figure text). Before reporting a typo, a missing or garbled passage or a broken reference in the paper, check the PDF's own text: source \"pdf\" (page by page, headed with the page number; `pages` \"13\" or \"12-14\").",
          json!({"id": {"type": "string"}, "query": {"type": "string"},
                 "source": {"type": "string", "enum": ["reading_view", "pdf"], "default": "reading_view", "description": "reading_view: Lunta's reading view; pdf: the PDF's own text layer, page by page"},
                 "pages": {"type": "string", "description": "With source pdf: pages as numbered on them (else the PDF's own), e.g. \"13\" or \"12-14\""},
                 "offset": {"type": "integer", "default": 0},
                 "max_chars": {"type": "integer", "default": 12000}}), &["id"], true),
        t("cite", "Formatted citations or a bibliography for papers. `bibtex` uses each paper's citation key (fixed, the same as in the Lunta apps); `latex` gives \\cite{key1,key2} to paste into a LaTeX document.",
          json!({"ids": ids, "style": {"type": "string", "enum": CitationStyle::ALL.iter().map(|s| s.key()).chain(["bibtex", "latex", "ris"]).collect::<Vec<_>>(), "default": "apa"}}), &["ids"], true),
        t("resolve_citations", "Find citation placeholders in a text the user is writing ((Langseth et al. 2025), (Smith 2019; Lee 2020), [Smith 2019 hint words], {Smith 2019}; with latex: \\cite{?smith2019}) and propose, for each, up to 5 papers it may mean: the library's first (family names, year, hint words), then Crossref/OpenAlex. Read-only: nothing is added or changed; show the candidates and let the user confirm each one (then cite them, adding an outside paper with add_paper).",
          json!({"text": {"type": "string"}, "latex": {"type": "boolean", "default": false, "description": "The text is LaTeX: \\cite{?key} placeholders, comments skipped"},
                 "external": {"type": "boolean", "default": true, "description": "Also search Crossref/OpenAlex when the library has no exact match"}}), &["text"], true),
        t("library_overview", "Size of the library, its tags and collections.", json!({}), &[], true),
        t("find_new_papers", "Search published literature beyond the library (OpenAlex). Marks results already in the library.",
          json!({"query": {"type": "string"}, "limit": {"type": "integer", "default": 10}}), &["query"], true),
        t("add_paper", "Add a paper to the library by DOI, PubMed ID, PMCID, arXiv id or URL. Fetches its metadata and, when legally available, its open-access PDF. The Lunta app makes the reading view. A link to a web page or blog post without a DOI (e.g. https://karpathy.github.io/2019/04/25/recipe/) is added as a web page (type webpage or post-weblog) with the page's title, authors, date, site, address and today's date as the access date, and a reading view of its text; cite it like any paper.",
          json!({"identifier": {"type": "string"}, "fetch_pdf": {"type": "boolean", "default": true}}), &["identifier"], false),
        t("find_pdf", "Find and attach a legal open-access PDF for a paper in the library. When the paper is free to read on a site that doesn't let apps download its PDF (PubMed Central), says where (free_to_read_at): tell the user to open it there and save the PDF into Lunta.", json!({"id": {"type": "string"}}), &["id"], false),
        t("tag_papers", "Add (or remove) a tag on papers.",
          json!({"ids": ids, "tag": {"type": "string"}, "remove": {"type": "boolean", "default": false}}), &["ids", "tag"], false),
        t("add_to_collection", "Put papers into a collection (created if missing), or take them out.",
          json!({"ids": ids, "collection": {"type": "string"}, "remove": {"type": "boolean", "default": false}}), &["ids", "collection"], false),
        t("set_status", "Mark papers read/unread, starred/unstarred, and/or on/off the Must Read list (the user's reading queue; marking a paper read takes it off).",
          json!({"ids": ids, "read": {"type": "boolean"}, "starred": {"type": "boolean"}, "must_read": {"type": "boolean"}}), &["ids"], false),
        t("add_note", "Attach a note to a paper (shown in Lunta on every device). Optionally quote the passage it refers to.",
          json!({"id": {"type": "string"}, "note": {"type": "string"}, "quote": {"type": "string"}}), &["id", "note"], false),
        t("write_summary", "Write a summary of a whole paper into the paper itself: Lunta shows it folded at the top of the reading view, on the Mac and on the iPhone, so the user can read it where they read the paper. Read the paper first (read_paper) and summarise only what it says. Plain prose in short paragraphs under a few headings written as \"## Heading\"; no bullet points, and don't open by repeating the title. Say what the paper asked, how, what it found and what the findings do and don't support, keeping every number and direction as the paper states them. One summary is kept per paper: this replaces an earlier one unless `keep_existing`.",
          json!({"id": {"type": "string", "description": "Paper id"}, "summary": {"type": "string", "description": "The summary, in Markdown-style \"## Heading\" sections"},
                 "focus": {"type": "string", "description": "What the user wants it for, shown with the summary (e.g. \"Presenting Figure 7 at a journal club\")"},
                 "by": {"type": "string", "description": "Who wrote it, shown with the summary (e.g. \"Claude Opus 5\")"},
                 "keep_existing": {"type": "boolean", "default": false, "description": "Keep any earlier summary of this paper instead of replacing it"}}), &["id", "summary"], false),
        t("list_highlights", "The user's highlights and notes across the library, newest first, with the paper each is in. Figure marks (kind figure_mark: a region the user marked on a figure's image, with the figure's label, the region and the start of the caption) are listed too; they can't be added here. Filter by paper, colour, tag, collection, or words in the highlighted text or note (e.g. to find papers where the user highlighted something).",
          json!({"paper_id": {"type": "string"}, "color": {"type": "string", "enum": ["yellow", "green", "blue", "pink"]},
                 "tag": {"type": "string"}, "collection": {"type": "string", "description": "Collection name"},
                 "query": {"type": "string", "description": "Words that must all appear in the highlighted text or the note"},
                 "limit": {"type": "integer", "default": 25}, "offset": {"type": "integer", "default": 0}}), &[], true),
        t("add_highlight", "Highlight a passage in a paper's reading view by quoting it exactly (copy the text from read_paper; a sentence or part of one). Optionally attach a note. Shows in Lunta on every device, in the reading view and the PDF. If the passage occurs more than once, pass `before`: a few words just before it.",
          json!({"id": {"type": "string", "description": "Paper id"}, "quote": {"type": "string", "description": "The passage, word for word"},
                 "before": {"type": "string", "description": "A few words just before the passage, to tell repeated passages apart"},
                 "note": {"type": "string"}, "color": {"type": "string", "enum": ["yellow", "green", "blue", "pink"], "default": "yellow"}}), &["id", "quote"], false),
        t("update_highlight", "Change a highlight's or note's text note or colour, or delete it (ids from list_highlights or get_paper).",
          json!({"highlight_id": {"type": "string"}, "note": {"type": "string", "description": "New note; empty string removes the note"},
                 "color": {"type": "string", "enum": ["yellow", "green", "blue", "pink"]}, "delete": {"type": "boolean", "default": false}}), &["highlight_id"], false),
        t("list_linked_findings", "Findings the user linked: pairs of highlights (in one paper or two) where one disagrees with, agrees with or extends the other, with the user's note about why. Each gives both highlights (quote, note, paper) and the relation as it reads from `from` to `to` (\"from extends to\"). Filter by a paper or a highlight (then that one is `from`, and the relation is said from its side), or by relation.",
          json!({"paper_id": {"type": "string"}, "highlight_id": {"type": "string"},
                 "relation": {"type": "string", "enum": ["disagrees", "agrees", "extends"]},
                 "limit": {"type": "integer", "default": 25}, "offset": {"type": "integer", "default": 0}}), &[], true),
        t("add_link", "Link two highlights (ids from list_highlights or add_highlight; from any papers) as findings that disagree, agree, or where `from` extends `to`, with a note saying why (e.g. \"different assay; the cohort is older\"). Shows on both highlights in Lunta on every device. Linking a pair that is linked already changes that link. Only link findings the user asked you to, or that you have read in both papers.",
          json!({"from_highlight_id": {"type": "string"}, "to_highlight_id": {"type": "string"},
                 "relation": {"type": "string", "enum": ["disagrees", "agrees", "extends"]},
                 "note": {"type": "string", "description": "Why they are linked"}}), &["from_highlight_id", "to_highlight_id", "relation"], false),
        t("update_paper", "Correct a paper's details. Only the fields given are changed.",
          json!({"id": {"type": "string"}, "title": {"type": "string"}, "authors": {"type": "array", "items": {"type": "string"}},
                 "date": {"type": "string"}, "journal": {"type": "string"}, "doi": {"type": "string"}, "abstract": {"type": "string"},
                 "keywords": {"type": "array", "items": {"type": "string"}},
                 "work_type": {"type": "string", "description": "Crossref's words: journal-article, proceedings-article, book-chapter, book, posted-content (preprint), report, dissertation, dataset, standard, webpage, post-weblog"},
                 "publisher": {"type": "string", "description": "Publisher; for a dissertation or report, the university or institution"},
                 "url": {"type": "string"}, "volume": {"type": "string"}, "issue": {"type": "string"}, "pages": {"type": "string"},
                 "series": {"type": "string"}}), &["id"], false),
        t("check_references", "Check a reference list (a manuscript's, or one being reviewed) against the published record: each reference looked up by DOI (Crossref, DataCite), else by its details (Crossref, OpenAlex, PubMed), and its title, first author, number of authors, year, venue, volume, pages and DOI compared. Results per reference: verified, minor differences (which fields), not found (\"could not be found in Crossref, OpenAlex or PubMed\": report it as that, not as invented), DOI points to a different work, or not a paper. Retracted or corrected works are flagged. Pass `text` (a pasted list, numbered or author-year, or RIS) or `bibtex`. Read-only; about a second per reference.",
          json!({"text": {"type": "string", "description": "The references: a pasted list (one per line or numbered) or RIS"},
                 "bibtex": {"type": "string", "description": "A .bib file's contents"},
                 "markdown": {"type": "boolean", "default": false, "description": "Also return the report as Markdown with links"}}), &[], true),
        t("outline_from_highlights", "An outline of the user's highlights and notes in some papers (`ids`, or a `collection`/folder name, or a `tag`), optionally about a `topic` (then only the highlights that mention it, unless none does): Markdown with headings per paper and section, each point a highlight word for word or the user's own note (marked Note), cited author-year with a lunta:// link and the citation key ([@key]), and a Sources list. Read-only. You may regroup the points into themes for the user, but keep every quote as it is and never present your own words as a highlight.",
          json!({"ids": ids, "collection": {"type": "string", "description": "Collection (folder) name"}, "tag": {"type": "string"},
                 "topic": {"type": "string", "description": "What the outline is about (keeps the highlights that mention it)"}}), &[], true),
        t("check_citation", "Check Citations: the passages of each cited paper (in the library) that best match a sentence citing it, to judge whether the paper plausibly supports the claim. Per paper: which text was searched (full_text, or abstract only: then say the paper may say more), and the top 3 passages word for word with their section and word_overlap (the share of the claim's content words in the passage, 0–1; BM25 ranked). No model here and no verdict: you judge. Report Supported / Partly supported / Not found in this paper / Contradicted only with a passage quoted exactly as evidence, and never as certain (Lunta proposes, the researcher decides). Pass the sentence with its citation taken out; `context` is the sentence before it. Read-only, on this computer.",
          json!({"claim": {"type": "string", "description": "The citing sentence (citations taken out)"}, "paper_ids": ids,
                 "context": {"type": "string", "description": "The sentence before it (optional)"}}), &["claim", "paper_ids"], true),
        t("library_status", "Papers in the library flagged by Lunta's checks: retracted, withdrawn, corrected or with an expression of concern (Crossref and Retraction Watch notices), and preprints that have been published (with the published version), linked to it, or switched to it. Also lists damaged records in the library's change logs, if any (skipped, left in the files). Read-only; the apps check weekly.",
          json!({"id": {"type": "string", "description": "Only this paper"}}), &[], true),
    ])
}

fn arg_str(a: &Value, k: &str) -> Option<String> {
    a.get(k).and_then(|v| v.as_str()).map(|s| s.to_string()).filter(|s| !s.trim().is_empty())
}
/// The paper ids: a list, or (as some assistants send lists) the list written as a JSON string,
/// or one id or several separated by commas.
fn arg_ids(a: &Value) -> Vec<String> {
    arg_ids_in(a, "ids")
}
/// Paper ids under another name (check_citation's `paper_ids`), read as `arg_ids`.
fn arg_ids_in(a: &Value, k: &str) -> Vec<String> {
    let list = |v: &[Value]| v.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect();
    match a.get(k) {
        Some(Value::Array(v)) => list(v),
        Some(Value::String(s)) => match serde_json::from_str::<Value>(s.trim()) {
            Ok(Value::Array(v)) => list(&v),
            _ => s.split([',', ' ', '\n']).map(|x| x.trim().trim_matches('"').to_string()).filter(|x| !x.is_empty()).collect(),
        },
        _ => vec![],
    }
}
/// The ids of a tool that changes papers: at least one, each a paper in the library.
fn need_ids(lib: &Library, a: &Value) -> Result<Vec<String>, String> {
    let ids = arg_ids(a);
    if ids.is_empty() {
        return Err("ids is required: a list of paper ids (from search_papers or list_papers)".into());
    }
    let missing: Vec<&String> = ids.iter().filter(|i| lib.paper(i.to_string()).is_none()).collect();
    if !missing.is_empty() {
        return Err(format!("no paper with id {}", missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
    }
    Ok(ids)
}
/// A true/false argument, also written as a string ("true", "false").
fn arg_bool(a: &Value, k: &str) -> Option<bool> {
    match a.get(k)? {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "true" | "yes" | "1" => Some(true),
            "false" | "no" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}
fn arg_u(a: &Value, k: &str, d: u64) -> u64 {
    a.get(k).and_then(|v| v.as_u64()).unwrap_or(d)
}

fn call(lib: &Library, name: &str, a: &Value) -> Result<Value, String> {
    let need = |id: &str| lib.paper(id.to_string()).ok_or(format!("no paper with id {id}"));
    match name {
        "search_papers" => {
            let q = arg_str(a, "query").ok_or("query is required")?;
            let hits = lib.search(q, arg_u(a, "limit", 10).min(50) as u32).map_err(|e| e.to_string())?;
            Ok(json!(hits.iter().map(|h| { let mut s = summary(&h.paper); s["match"] = json!(h.snippet); s }).collect::<Vec<_>>()))
        }
        "list_papers" => {
            let collection = match arg_str(a, "collection") { Some(c) => Some(collection_id(lib, &c, false)?), None => None };
            let f = PaperFilter {
                collection,
                tag: arg_str(a, "tag"),
                starred_only: arg_bool(a, "starred").unwrap_or(false),
                unread_only: arg_bool(a, "unread").unwrap_or(false),
                must_read_only: arg_bool(a, "must_read").unwrap_or(false),
            };
            let sort = match arg_str(a, "sort").as_deref() {
                Some("year") => SortKey::Year,
                Some("title") => SortKey::Title,
                Some("author") => SortKey::FirstAuthor,
                _ => SortKey::Added,
            };
            let all = lib.papers(f, sort);
            let off = arg_u(a, "offset", 0) as usize;
            let lim = arg_u(a, "limit", 25).min(200) as usize;
            Ok(json!({"total": all.len(), "papers": all.iter().skip(off).take(lim).map(summary).collect::<Vec<_>>()}))
        }
        "get_paper" => {
            let p = need(&arg_str(a, "id").ok_or("id is required")?)?;
            Ok(details(lib, &p))
        }
        "read_paper" => {
            let id = arg_str(a, "id").ok_or("id is required")?;
            let p = need(&id)?;
            match arg_str(a, "source").as_deref() {
                Some("pdf") => return read_pdf(lib, &p, a),
                None | Some("") | Some("reading_view") => {}
                Some(o) => return Err(format!("source: \"reading_view\" (the default) or \"pdf\", not \"{o}\"")),
            }
            let Some(text) = full_text(lib, &id) else {
                return Ok(json!({"id": id, "title": p.meta.title, "full_text": Value::Null,
                    "note": "No full text yet (no reading view). The abstract is below; find_pdf may help, then open Lunta to convert it.",
                    "abstract": p.meta.abstract_text}));
            };
            if let Some(q) = arg_str(a, "query") {
                let hits = passages(&text, &q, 6);
                return Ok(json!({"id": id, "title": p.meta.title, "query": q,
                    "passages": hits.iter().map(|(n, t)| json!({"paragraph": n, "text": t})).collect::<Vec<_>>()}));
            }
            let mut v = paged(&text, a);
            v["id"] = json!(id);
            v["title"] = json!(p.meta.title);
            Ok(v)
        }
        "cite" => Ok(json!(cite(lib, &need_ids(lib, a)?, &arg_str(a, "style").unwrap_or("apa".into()))?)),
        "resolve_citations" => {
            let text = arg_str(a, "text").ok_or("text is required")?;
            let latex = a.get("latex").and_then(Value::as_bool).unwrap_or(false);
            let external = a.get("external").and_then(Value::as_bool).unwrap_or(true);
            let found = if latex { placeholders::find_tex_placeholders(text) } else { placeholders::find_placeholders(text) };
            Ok(json!(found.iter().take(200).map(|p| json!({
                "placeholder": p.text, "start": p.start, "end": p.end,
                "cites": p.cites.iter().map(|c| {
                    let s = lib.suggest_citation(c.clone(), external);
                    json!({
                        "cite": c.text, "surnames": c.surnames, "year": c.year, "hints": c.hints,
                        "exact": s.exact, "note": s.note,
                        "candidates": s.candidates.iter().map(|k| json!({
                            "id": (!k.paper_id.is_empty()).then(|| k.paper_id.clone()), "in_library": !k.paper_id.is_empty(),
                            "source": k.source, "confidence": (k.confidence * 100.0).round() / 100.0, "exact": k.exact,
                            "title": k.meta.title, "authors": short_authors(&k.meta.authors), "year": k.meta.year(),
                            "journal": k.meta.journal, "doi": k.meta.doi, "cite_key": (!k.cite_key.is_empty()).then(|| k.cite_key.clone()),
                        })).collect::<Vec<_>>(),
                    })
                }).collect::<Vec<_>>(),
            })).collect::<Vec<_>>()))
        }
        "library_overview" => {
            let all = lib.papers(PaperFilter::default(), SortKey::Added);
            Ok(json!({
                "papers": all.len(),
                "unread": all.iter().filter(|p| !p.read).count(),
                "starred": all.iter().filter(|p| p.starred).count(),
                "must_read": all.iter().filter(|p| p.must_read).count(),
                "with_full_text": all.iter().filter(|p| p.has_epub).count(),
                "tags": lib.tags(),
                "collections": lib.collections().iter().map(|c| json!({"name": c.name, "papers": c.paper_count})).collect::<Vec<_>>(),
                "library_folder": library_root().display().to_string(),
            }))
        }
        "find_new_papers" => {
            let q = arg_str(a, "query").ok_or("query is required")?;
            let hits = lib.discover(q, arg_u(a, "limit", 10).min(25) as u32).map_err(|e| e.to_string())?;
            Ok(json!(hits.iter().map(|h| json!({
                "title": h.meta.title, "authors": short_authors(&h.meta.authors), "year": h.meta.year(),
                "journal": h.meta.journal, "doi": h.meta.doi, "cited_by": h.cited_by, "open_access": h.open_access,
                "abstract": h.meta.abstract_text.chars().take(600).collect::<String>(),
                "in_library": h.in_library,
            })).collect::<Vec<_>>()))
        }
        "add_paper" => {
            let ident = arg_str(a, "identifier").ok_or("identifier is required")?;
            // a web page or blog post (a page that declares a DOI comes back as that paper)
            if lunta_core::is_web_link(ident.clone()) {
                let o = add_web_page(lib, &ident)?;
                let p = lib.paper(o.0.id.clone()).unwrap_or(o.0);
                let mut out = json!({"added": summary(&p), "type": p.meta.work_type, "url": p.meta.url, "accessed": p.meta.accessed});
                if let Some(n) = o.1 {
                    out["note"] = json!(n);
                }
                return Ok(out);
            }
            let meta = lunta_core::resolve_metadata(ident).map_err(|e| e.to_string())?;
            if !meta.doi.is_empty() {
                if let Some(p) = lib.find_by_doi(meta.doi.clone()) {
                    return Ok(json!({"already_in_library": true, "paper": summary(&p)}));
                }
            }
            let p = lib.add_paper(meta, None, None, None).map_err(|e| e.to_string())?;
            let mut pdf = Value::Null;
            if arg_bool(a, "fetch_pdf").unwrap_or(true) {
                pdf = match lib.find_pdf_or_page(p.id.clone()) {
                    Ok(o) => match (o.source, o.readable_at) {
                        (Some(src), _) => json!(src),
                        (None, Some(r)) => json!(free_to_read(&r)),
                        _ => json!("no open-access PDF found"),
                    },
                    _ => json!("no open-access PDF found"),
                };
            }
            Ok(json!({"added": summary(&lib.paper(p.id.clone()).unwrap_or(p)), "pdf": pdf}))
        }
        "find_pdf" => {
            let id = arg_str(a, "id").ok_or("id is required")?;
            need(&id)?;
            let o = lib.find_pdf_or_page(id).map_err(|e| e.to_string())?;
            Ok(match (o.source, o.readable_at) {
                (Some(src), _) => json!({"attached": true, "source": src}),
                (None, Some(r)) => json!({"attached": false, "free_to_read_at": r.url, "site": r.label, "note": free_to_read(&r)}),
                _ => json!({"attached": false, "note": "no legal open-access PDF found"}),
            })
        }
        "tag_papers" => {
            let tag = arg_str(a, "tag").ok_or("tag is required")?;
            let on = !arg_bool(a, "remove").unwrap_or(false);
            let ids = need_ids(lib, a)?;
            for id in &ids { lib.set_tag(id.clone(), tag.clone(), on).map_err(|e| e.to_string())?; }
            Ok(json!({"tag": tag, "papers": ids.len(), "removed": !on}))
        }
        "add_to_collection" => {
            let name = arg_str(a, "collection").ok_or("collection is required")?;
            let on = !arg_bool(a, "remove").unwrap_or(false);
            let ids = need_ids(lib, a)?;
            let cid = collection_id(lib, &name, on)?;
            for id in &ids { lib.set_membership(cid.clone(), id.clone(), on).map_err(|e| e.to_string())?; }
            Ok(json!({"collection": name, "papers": ids.len(), "removed": !on}))
        }
        "set_status" => {
            let ids = need_ids(lib, a)?;
            if ["read", "starred", "must_read"].iter().all(|k| arg_bool(a, k).is_none()) {
                return Err("give read, starred or must_read (true or false)".into());
            }
            for id in &ids {
                if let Some(r) = arg_bool(a, "read") { lib.set_read(id.clone(), r).map_err(|e| e.to_string())?; }
                if let Some(s) = arg_bool(a, "starred") { lib.set_starred(id.clone(), s).map_err(|e| e.to_string())?; }
                if let Some(m) = arg_bool(a, "must_read") { lib.set_must_read(id.clone(), m).map_err(|e| e.to_string())?; }
            }
            Ok(json!({"updated": ids.len()}))
        }
        "add_note" => {
            let id = arg_str(a, "id").ok_or("id is required")?;
            need(&id)?;
            let ann = Annotation {
                id: String::new(), paper_id: id, kind: AnnotationKind::Note, color: "agent".into(),
                location: "paper".into(), position: String::new(),
                quote: arg_str(a, "quote").unwrap_or_default(), prefix: String::new(), suffix: String::new(),
                note: arg_str(a, "note").ok_or("note is required")?, created: 0, modified: 0, spans: String::new(),
            };
            let saved = lib.save_annotation(ann).map_err(|e| e.to_string())?;
            Ok(json!({"note_id": saved.id}))
        }
        "write_summary" => {
            let id = arg_str(a, "id").ok_or("id is required")?;
            let p = need(&id)?;
            let text = arg_str(a, "summary").ok_or("summary is required")?;
            if text.trim().is_empty() {
                return Err("the summary is empty".into());
            }
            // one summary per paper: the earlier one goes, unless the caller keeps it
            let mut replaced = 0;
            if !arg_bool(a, "keep_existing").unwrap_or(false) {
                for old in lib.annotations(id.clone()).iter().filter(|x| lunta_core::summary::is_paper_summary(x)) {
                    lib.delete_annotation(id.clone(), old.id.clone()).map_err(|e| e.to_string())?;
                    replaced += 1;
                }
            }
            let ann = Annotation {
                id: String::new(), paper_id: id, kind: AnnotationKind::Explanation,
                color: arg_str(a, "by").unwrap_or_else(|| "an AI assistant".into()),
                location: "paper".into(), position: String::new(),
                quote: String::new(), prefix: arg_str(a, "focus").unwrap_or_default(), suffix: String::new(),
                note: text, created: 0, modified: 0, spans: String::new(),
            };
            let saved = lib.save_annotation(ann).map_err(|e| e.to_string())?;
            Ok(json!({"summary_id": saved.id, "paper": p.meta.title, "replaced": replaced,
                      "shown": "folded at the top of the paper's reading view in Lunta"}))
        }
        "list_highlights" => {
            let collection = match arg_str(a, "collection") { Some(c) => Some(collection_id(lib, &c, false)?), None => None };
            let paper = arg_str(a, "paper_id");
            if let Some(p) = &paper { need(p)?; }
            let all = lib.find_annotations(lunta_core::highlight::AnnotationFilter {
                paper, color: arg_str(a, "color"), tag: arg_str(a, "tag"), collection, query: arg_str(a, "query"),
            });
            let off = arg_u(a, "offset", 0) as usize;
            let lim = arg_u(a, "limit", 25).min(200) as usize;
            let mut titles: HashMap<String, String> = HashMap::new();
            let page: Vec<Value> = all.iter().skip(off).take(lim).map(|x| {
                let t = titles.entry(x.paper_id.clone()).or_insert_with(|| lib.paper(x.paper_id.clone()).map(|p| p.meta.title).unwrap_or_default());
                highlight_json(x, Some(t))
            }).collect();
            let next = if off + page.len() < all.len() { json!(off + page.len()) } else { Value::Null };
            Ok(json!({"total": all.len(), "next_offset": next, "highlights": page}))
        }
        "add_highlight" => {
            let id = arg_str(a, "id").ok_or("id is required")?;
            let p = need(&id)?;
            let quote = arg_str(a, "quote").ok_or("quote is required")?;
            let saved = lib
                .add_highlight(id, quote, arg_str(a, "before"), arg_str(a, "color").unwrap_or_default(), arg_str(a, "note").unwrap_or_default())
                .map_err(|e| e.to_string())?;
            Ok(highlight_json(&saved, Some(&p.meta.title)))
        }
        "update_highlight" => {
            let hid = arg_str(a, "highlight_id").ok_or("highlight_id is required")?;
            let mut h = lib.annotation(hid.clone()).ok_or(format!("no highlight with id {hid}"))?;
            if arg_bool(a, "delete").unwrap_or(false) {
                lib.delete_annotation(h.paper_id.clone(), hid.clone()).map_err(|e| e.to_string())?;
                return Ok(json!({"deleted": hid}));
            }
            if let Some(c) = arg_str(a, "color") {
                let c = c.trim().to_lowercase();
                if !lunta_core::highlight::COLORS.contains(&c.as_str()) { return Err(format!("unknown colour {c}: use yellow, green, blue or pink")); }
                h.color = c;
            }
            if let Some(n) = a.get("note").and_then(|v| v.as_str()) {
                h.note = n.trim().to_string();
                // a quoted passage without a note is a plain highlight; a note on the paper stays a note
                if !h.quote.trim().is_empty() && !lunta_core::figmark::is_mark(&h) && h.kind != AnnotationKind::Explanation {
                    h.kind = if h.note.is_empty() { AnnotationKind::Highlight } else { AnnotationKind::Note };
                }
            }
            let saved = lib.save_annotation(h).map_err(|e| e.to_string())?;
            let title = lib.paper(saved.paper_id.clone()).map(|p| p.meta.title);
            Ok(highlight_json(&saved, title.as_deref()))
        }
        "list_linked_findings" => {
            let relation = match arg_str(a, "relation") {
                Some(r) => Some(LinkRelation::from_key(&r).ok_or(format!("unknown relation {r}: use disagrees, agrees or extends"))?),
                None => None,
            };
            let all = if let Some(h) = arg_str(a, "highlight_id") {
                lib.annotation(h.clone()).ok_or(format!("no highlight with id {h}"))?;
                lib.links_for(h)
            } else if let Some(p) = arg_str(a, "paper_id") {
                need(&p)?;
                lib.paper_links(p)
            } else {
                lib.all_links()
            };
            let all: Vec<_> = all.into_iter().filter(|l| relation.map_or(true, |r| l.link.relation == r)).collect();
            let off = arg_u(a, "offset", 0) as usize;
            let lim = arg_u(a, "limit", 25).min(200) as usize;
            let page: Vec<Value> = all.iter().skip(off).take(lim).map(linked_json).collect();
            let next = if off + page.len() < all.len() { json!(off + page.len()) } else { Value::Null };
            Ok(json!({"total": all.len(), "next_offset": next, "links": page}))
        }
        "add_link" => {
            let from = arg_str(a, "from_highlight_id").ok_or("from_highlight_id is required")?;
            let to = arg_str(a, "to_highlight_id").ok_or("to_highlight_id is required")?;
            let r = arg_str(a, "relation").ok_or("relation is required")?;
            let relation = LinkRelation::from_key(&r).ok_or(format!("unknown relation {r}: use disagrees, agrees or extends"))?;
            let link = lib.add_link(from.clone(), to, relation, arg_str(a, "note").unwrap_or_default()).map_err(|e| e.to_string())?;
            let shown = lib.links_for(from).into_iter().find(|l| l.link.id == link.id).ok_or("the link was saved but can't be read back")?;
            Ok(linked_json(&shown))
        }
        "update_paper" => {
            let id = arg_str(a, "id").ok_or("id is required")?;
            let mut m = need(&id)?.meta;
            if let Some(v) = arg_str(a, "title") { m.title = v; }
            if let Some(v) = a.get("authors").and_then(|v| v.as_array()) { m.authors = v.iter().filter_map(|x| x.as_str().map(String::from)).collect(); }
            if let Some(v) = arg_str(a, "date") { m.date = v; }
            if let Some(v) = arg_str(a, "journal") { m.journal = v; }
            if let Some(v) = arg_str(a, "doi") { m.doi = v; }
            if let Some(v) = arg_str(a, "abstract") { m.abstract_text = v; }
            if let Some(v) = a.get("keywords").and_then(|v| v.as_array()) { m.keywords = v.iter().filter_map(|x| x.as_str().map(String::from)).collect(); }
            if let Some(v) = arg_str(a, "work_type") { m.work_type = v; }
            if let Some(v) = arg_str(a, "publisher") { m.publisher = v; }
            if let Some(v) = arg_str(a, "url") { m.url = v; }
            if let Some(v) = arg_str(a, "volume") { m.volume = v; }
            if let Some(v) = arg_str(a, "issue") { m.issue = v; }
            if let Some(v) = arg_str(a, "pages") { m.pages = v; }
            if let Some(v) = arg_str(a, "series") { m.series = v; }
            lib.update_meta(id.clone(), m).map_err(|e| e.to_string())?;
            Ok(summary(&need(&id)?))
        }
        "check_citation" => {
            let claim = arg_str(a, "claim").ok_or("claim is required")?;
            // a list, the list as a string, or one id (as the other tools take `ids`)
            let mut ids = arg_ids_in(a, "paper_ids");
            if ids.is_empty() {
                ids = arg_ids(a);
            }
            ids.truncate(20);
            if ids.is_empty() {
                return Err("paper_ids is required: a list of paper ids (from search_papers or list_papers)".into());
            }
            let claim = lunta_core::claims::strip_citations(&claim);
            let papers = lib.claim_papers(claim.clone(), arg_str(a, "context").unwrap_or_default(), ids);
            Ok(json!({
                "claim": claim,
                "note": "No model here: judge from the passages, quote them exactly as evidence, and say how sure (never certain). Not found among the top passages doesn't prove the paper never says it.",
                "papers": papers.iter().map(|p| {
                    let source = match p.source {
                        lunta_core::claims::ClaimTextSource::FullText => "full_text",
                        lunta_core::claims::ClaimTextSource::Abstract => "abstract",
                        lunta_core::claims::ClaimTextSource::None => "none",
                        lunta_core::claims::ClaimTextSource::Missing => "not_in_library",
                    };
                    json!({
                        "id": p.paper_id, "title": p.title, "label": p.label, "searched": source,
                        "passages": p.passages.iter().map(|x| json!({"text": x.text, "section": x.section, "word_overlap": x.score, "bm25": x.bm25, "open_in_app": x.link})).collect::<Vec<_>>(),
                    })
                }).collect::<Vec<_>>(),
            }))
        }
        "check_references" => {
            let text = arg_str(a, "bibtex").or_else(|| arg_str(a, "text")).ok_or("text or bibtex is required")?;
            let cache = agent_home::agent_cache_dir();
            let r = lunta_core::checks::refcheck::check_references(text, cache.display().to_string(), None);
            let r = lib.mark_references_in_library(r);
            let items: Vec<Value> = r
                .items
                .iter()
                .map(|i| {
                    let mut v = json!({
                        "number": i.number, "key": i.key, "reference": i.reference,
                        "result": lunta_core::checks::refcheck::verdict_name(i.verdict),
                        "source": i.source, "link": i.link, "note": i.note,
                        "differences": i.differences.iter().map(|d| json!({"field": d.field, "in_reference": d.given, "in_record": d.found})).collect::<Vec<_>>(),
                        "notices": i.notices.iter().map(|n| json!({"kind": n.kind, "date": n.date, "notice": if n.doi.is_empty() { Value::Null } else { json!(format!("https://doi.org/{}", n.doi)) }, "source": n.source})).collect::<Vec<_>>(),
                    });
                    if let Some(f) = &i.found {
                        v["found"] = json!({"title": f.title, "authors": short_authors(&f.authors), "year": f.year(), "venue": f.journal, "doi": f.doi});
                    }
                    if !i.suggested_doi.is_empty() {
                        v["suggested_doi"] = json!(i.suggested_doi);
                    }
                    if let Some(id) = &i.in_library {
                        v["in_library"] = json!(id);
                    }
                    v
                })
                .collect();
            let mut out = json!({"summary": r.summary, "verified": r.verified, "minor_differences": r.minor, "not_found": r.not_found,
                                 "wrong_doi": r.wrong_doi, "not_papers": r.not_checked, "could_not_check": r.failed, "retracted": r.retracted, "references": items});
            if arg_bool(a, "markdown").unwrap_or(false) {
                out["markdown"] = json!(r.markdown);
            }
            Ok(out)
        }
        "outline_from_highlights" => {
            let mut ids = arg_ids(a);
            if ids.is_empty() {
                let collection = match arg_str(a, "collection") {
                    Some(c) => Some(collection_id(lib, &c, false)?),
                    None => None,
                };
                let tag = arg_str(a, "tag");
                if collection.is_none() && tag.is_none() {
                    return Err("give ids, a collection or a tag".into());
                }
                ids = lib.papers(PaperFilter { collection, tag, ..Default::default() }, SortKey::FirstAuthor).into_iter().map(|p| p.id).collect();
            }
            let o = lib.outline_from_highlights(ids, arg_str(a, "topic").unwrap_or_default(), None, None);
            Ok(json!({"markdown": o.markdown, "highlights": o.items, "papers": o.papers, "note": o.note}))
        }
        "library_status" => {
            let only = arg_str(a, "id");
            let mut list: Vec<Value> = vec![];
            for (id, u) in lib.all_paper_updates() {
                if only.as_ref().is_some_and(|o| o != &id) {
                    continue;
                }
                let Some(p) = lib.paper(id.clone()) else { continue };
                let mut v = summary(&p);
                let level = format!("{:?}", lunta_core::checks::updates_level(u.clone())).to_lowercase();
                if level != "none" {
                    v["status"] = json!(level);
                    v["headline"] = json!(lunta_core::checks::updates_headline(u.clone()));
                    v["notices"] = json!(u.notices.iter().map(|n| json!({"kind": n.kind, "label": n.label, "date": n.date, "notice": if n.doi.is_empty() { Value::Null } else { json!(format!("https://doi.org/{}", n.doi)) }, "source": n.source})).collect::<Vec<_>>());
                }
                let version = |pv: &lunta_core::checks::PublishedVersion| json!({"doi": pv.doi, "title": pv.title, "journal": pv.journal, "date": pv.date, "found_by": pv.found_by, "link": format!("https://doi.org/{}", pv.doi)});
                if let Some(pv) = &u.published {
                    v["published_version"] = version(pv);
                    v["published_note"] = json!("A preprint with a published version; the user can switch to it in Lunta (not done automatically).");
                }
                if let Some(pv) = &u.linked {
                    v["linked_published_version"] = version(pv);
                }
                if let Some(pre) = &u.preprint {
                    v["switched_from_preprint"] = json!({"doi": pre.doi, "journal": pre.journal});
                }
                if v.get("status").is_none() && v.get("published_version").is_none() && v.get("linked_published_version").is_none() && v.get("switched_from_preprint").is_none() {
                    continue;
                }
                list.push(v);
            }
            list.sort_by_key(|v| v["title"].as_str().unwrap_or("").to_lowercase());
            let mut out = json!({"papers": list, "note": "From Lunta's checks of Crossref (with Retraction Watch), bioRxiv, arXiv and OpenAlex, run weekly by the apps."});
            let problems = lib.log_problems();
            if !problems.is_empty() {
                out["log_problems"] = json!(problems.iter().map(|p| json!({"log": format!("ops/{}", p.log), "line": p.line})).collect::<Vec<_>>());
                out["log_problems_note"] = json!("Damaged records in the library's change logs: Lunta skipped them, so what they recorded (an edit, a note, a highlight) is missing. The files are left as they are.");
            }
            Ok(out)
        }
        _ => Err(format!("unknown tool {name}")),
    }
}

// ---------------------------------------------------------------- MCP over stdio

/// Full text joins the search index in the background, until `stop` (the library was reopened elsewhere).
fn index_in_background(lib: &Arc<Library>) -> Arc<std::sync::atomic::AtomicBool> {
    use std::sync::atomic::{AtomicBool, Ordering};
    let stop = Arc::new(AtomicBool::new(false));
    let (l, s) = (lib.clone(), stop.clone());
    std::thread::spawn(move || while !s.load(Ordering::Relaxed) && matches!(l.index_fulltext(25), Ok(n) if n > 0) {});
    stop
}

fn serve() {
    let mut root = library_root();
    let mut lib = match open_at(&root) {
        Ok(l) => l,
        Err(e) => { eprintln!("lunta-mcp: {e}"); std::process::exit(1); }
    };
    let mut indexing = index_in_background(&lib);
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() { continue; }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            send(&mut out, json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}));
            continue;
        };
        let Some(id) = msg.get("id").cloned() else { continue }; // notifications need no answer
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOL),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "lunta", "title": "Lunta", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Lunta is the user's reference manager (scientific papers). Search or list papers to get ids, \
                    read_paper to read full texts (use `query` for long papers), cite for references. Prefer reading the paper \
                    over answering from memory, and quote it. Changes you make sync to the user's other devices. \
                    read_paper's text is Lunta's reading view, converted from the PDF: it can have conversion mistakes (lost \
                    superscripts, wrapped words or table cells, figure text). Before reporting a typo, a missing or garbled \
                    passage, or a broken reference in a paper, check the PDF's own text (read_paper with source \"pdf\").",
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "resources/list" => Ok(json!({"resources": []})),
            "prompts/list" => Ok(json!({"prompts": []})),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                // the user may have moved the library in the app (iCloud, Google Drive, this Mac)
                // since this server started: follow it, or changes would go to the old folder
                let now = library_root();
                if now != root {
                    match open_at(&now) {
                        Ok(l) => {
                            indexing.store(true, std::sync::atomic::Ordering::Relaxed);
                            lib = l;
                            root = now;
                            indexing = index_in_background(&lib);
                        }
                        Err(e) => eprintln!("lunta-mcp: the library moved to {}, but it couldn't be opened there: {e}", now.display()),
                    }
                }
                let _ = lib.refresh(); // see changes made in the apps since the last call
                apply_remote_files(&lib, &root);
                Ok(match call(&lib, name, &args) {
                    Ok(v) => json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap()}], "isError": false}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                })
            }
            _ => Err(json!({"code": -32601, "message": format!("method not found: {method}")})),
        };
        send(&mut out, match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        });
    }
}

fn send(out: &mut std::io::Stdout, v: Value) {
    let _ = writeln!(out, "{}", v);
    let _ = out.flush();
}

// ---------------------------------------------------------------- command line

fn cli(args: &[String]) -> Result<(), String> {
    let lib = open()?;
    let rest = &args[1..];
    let print = |v: Value| match v { Value::String(s) => println!("{s}"), v => println!("{}", serde_json::to_string_pretty(&v).unwrap()) };
    match args[0].as_str() {
        "search" => {
            let _ = lib.index_fulltext(2000);
            print(call(&lib, "search_papers", &json!({"query": rest.join(" "), "limit": 20}))?)
        }
        "show" => print(call(&lib, "get_paper", &json!({"id": rest.first().ok_or("usage: show <id>")?}))?),
        "read" => {
            let id = rest.first().ok_or("usage: read <id> [query]")?;
            let q = rest[1..].join(" ");
            let v = call(&lib, "read_paper", &json!({"id": id, "query": q, "max_chars": 60000}))?;
            if let Some(t) = v.get("text").and_then(|t| t.as_str()) { println!("{t}") } else { print(v) }
        }
        "cite" => {
            let mut st = "apa".to_string();
            let mut ids = vec![];
            let mut it = rest.iter();
            while let Some(x) = it.next() {
                if x == "--style" { st = it.next().cloned().unwrap_or(st) } else { ids.push(x.clone()) }
            }
            println!("{}", cite(&lib, &ids, &st)?)
        }
        "path" => {
            let id = rest.first().ok_or("usage: path <id> [pdf|epub|text]")?;
            let k = match rest.get(1).map(|s| s.as_str()) { Some("epub") => FileKind::Epub, Some("text") => FileKind::Fulltext, _ => FileKind::Pdf };
            println!("{}", lib.file_path(id.clone(), k).ok_or("no such file")?)
        }
        "help" | "--help" | "-h" => println!("{}", include_str!("lunta-mcp.rs").lines().take(10).map(|l| l.trim_start_matches("//!").trim_start_matches(' ')).collect::<Vec<_>>().join("\n")),
        other => return Err(format!("unknown command {other} (try: help)")),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "serve" {
        serve();
    } else if let Err(e) = cli(&args) {
        eprintln!("lunta-mcp: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_flags_as_assistants_send_them() {
        assert_eq!(arg_ids(&json!({"ids": ["a", "b"]})), ["a", "b"]);
        assert_eq!(arg_ids(&json!({"ids": "[\"a\", \"b\"]"})), ["a", "b"]);
        assert_eq!(arg_ids(&json!({"ids": "a, b"})), ["a", "b"]);
        assert_eq!(arg_ids(&json!({"ids": "a"})), ["a"]);
        assert!(arg_ids(&json!({})).is_empty());
        assert_eq!(arg_ids_in(&json!({"paper_ids": "[\"a\"]"}), "paper_ids"), ["a"]);
        assert_eq!(arg_ids_in(&json!({"paper_ids": "a"}), "paper_ids"), ["a"]);
        assert_eq!(arg_bool(&json!({"read": true}), "read"), Some(true));
        assert_eq!(arg_bool(&json!({"read": "false"}), "read"), Some(false));
        assert_eq!(arg_bool(&json!({}), "read"), None);
    }

    #[test]
    fn changing_papers_needs_papers_and_something_to_change() {
        let dir = std::env::temp_dir().join(format!("lunta-mcp-test-{}", uuid_like()));
        let lib = Library::open(dir.join("lib").display().to_string(), dir.join("cache").display().to_string(), "t".into()).unwrap();
        let p = lib.add_paper(PaperMeta { title: "A paper to mark".into(), ..Default::default() }, None, None, None).unwrap();
        assert!(call(&lib, "set_status", &json!({"read": true})).unwrap_err().contains("ids is required"));
        assert!(call(&lib, "set_status", &json!({"ids": [p.id]})).unwrap_err().contains("give read"));
        assert!(call(&lib, "tag_papers", &json!({"ids": ["nope"], "tag": "x"})).unwrap_err().contains("no paper with id nope"));
        // the list as a string, the flag as a string: done, not "updated: 0"
        call(&lib, "set_status", &json!({"ids": format!("[\"{}\"]", p.id), "starred": "true"})).unwrap();
        assert!(lib.paper(p.id.clone()).unwrap().starred);
        assert!(call(&lib, "cite", &json!({"ids": [p.id.clone(), "nope"]})).unwrap_err().contains("nope"));
        assert!(call(&lib, "cite", &json!({"ids": p.id})).unwrap().as_str().unwrap().contains("A paper to mark"));
        // check_citation: paper_ids as a string, or one id, read as the others read ids
        for ids in [json!(format!("[\"{}\"]", p.id)), json!(p.id.clone()), json!([p.id.clone()])] {
            let r = call(&lib, "check_citation", &json!({"claim": "A paper to mark is marked.", "paper_ids": ids})).unwrap();
            assert_eq!(r["papers"].as_array().unwrap().len(), 1, "{r}");
            assert_eq!(r["papers"][0]["id"], json!(p.id));
        }
        assert!(call(&lib, "check_citation", &json!({"claim": "x y z"})).unwrap_err().contains("paper_ids is required"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A PDF of these pages (each a list of (x, y from the bottom, size, text)), Times-Roman.
    fn tiny_pdf(pages: &[Vec<(f64, f64, f64, &str)>]) -> Vec<u8> {
        let n = pages.len();
        let mut objs: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            format!("<< /Type /Pages /Kids [{}] /Count {n} >>", (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect::<Vec<_>>().join(" ")),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>".into(),
        ];
        for pg in pages {
            let c: String = pg.iter().map(|(x, y, sz, t)| format!("BT /F1 {sz} Tf {x} {y} Td ({t}) Tj ET\n")).collect();
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", objs.len() + 2));
            objs.push(format!("<< /Length {} >>\nstream\n{c}endstream", c.len()));
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }

    #[test]
    fn page_numbers_asked_for() {
        assert_eq!(page_ranges("13"), Some(vec![(13, 13)]));
        assert_eq!(page_ranges("12-14"), Some(vec![(12, 14)]));
        assert_eq!(page_ranges("14–12, 3"), Some(vec![(12, 14), (3, 3)]));
        assert_eq!(page_ranges("p. 7"), Some(vec![(7, 7)]));
        assert_eq!(page_ranges("seven"), None);
    }

    /// read_paper with source "pdf": the PDF's own text, page by page under the number printed on
    /// the page (and the PDF's), its lines after the manuscript's line numbers; one page or a range,
    /// the pages that best match a query, or all of it a piece at a time. (PDFKit on a Mac; PDFium
    /// elsewhere, with PDFIUM_PATH.)
    #[test]
    fn the_pdfs_own_text_page_by_page() {
        if !cfg!(target_os = "macos") && std::env::var_os("PDFIUM_PATH").is_none() {
            return;
        }
        // three manuscript pages printed 12-14, line numbers in the margin
        let body = ["Boxes were weighed every morning before the experiment began",
            "and the scale was checked against a reference weight each week",
            "so that drift in the readings could be corrected afterwards",
            "using the notebook kept beside the scale for that purpose alone",
            "with the date and the initials of whoever made the reading"];
        let mut pages = Vec::new();
        for (k, words) in [["the quick boxes", "dry storage rooms", "the warm cellar"], ["growth of", "small boxes over", "a long winter"], ["final words on", "the welfare of", "all the boxes"]].iter().enumerate() {
            let mut pg: Vec<(f64, f64, f64, String)> = Vec::new();
            for (i, line) in body.iter().cycle().take(10).enumerate() {
                let y = 700.0 - 24.0 * i as f64;
                pg.push((30.0, y, 9.0, format!("{}", 10 * k + i + 21)));
                pg.push((72.0, y, 12.0, format!("{line} {}", words[i % 3])));
            }
            pg.push((300.0, 40.0, 10.0, format!("{}", 12 + k)));
            pages.push(pg);
        }
        let pages: Vec<Vec<(f64, f64, f64, &str)>> = pages.iter().map(|pg| pg.iter().map(|(x, y, s, t)| (*x, *y, *s, t.as_str())).collect()).collect();
        let dir = std::env::temp_dir().join(format!("lunta-mcp-pdf-{}", uuid_like()));
        let lib = Library::open(dir.join("lib").display().to_string(), dir.join("cache").display().to_string(), "t".into()).unwrap();
        let p = lib.add_paper(PaperMeta { title: "Boxes".into(), ..Default::default() }, Some(tiny_pdf(&pages)), None, Some("The reading view.".into())).unwrap();

        let r = call(&lib, "read_paper", &json!({"id": p.id, "source": "pdf", "pages": "13"})).unwrap();
        let t = r["text"].as_str().unwrap();
        assert!(t.starts_with("[p. 13 (PDF page 2)]\n"), "{t}");
        assert!(t.contains("\n32  and the scale was checked against a reference weight each week small boxes over"), "{t}");
        assert!(!t.contains("[p. 12") && !t.contains("[p. 14") && !t.lines().any(|l| l.trim() == "13"), "{t}");
        assert!(r["about"].as_str().unwrap().contains("printed on the page"), "{r}");

        let r = call(&lib, "read_paper", &json!({"id": p.id, "source": "pdf", "pages": "13-14"})).unwrap();
        let t = r["text"].as_str().unwrap();
        assert!(t.contains("[p. 13 (PDF page 2)]") && t.contains("[p. 14 (PDF page 3)]") && !t.contains("[p. 12"), "{t}");

        let r = call(&lib, "read_paper", &json!({"id": p.id, "source": "pdf", "query": "welfare boxes"})).unwrap();
        assert_eq!(r["pages"][0], json!("14"), "{r}");
        assert!(r["text"].as_str().unwrap().starts_with("[p. 14 (PDF page 3)]"), "{r}");

        let r = call(&lib, "read_paper", &json!({"id": p.id, "source": "pdf"})).unwrap();
        let t = r["text"].as_str().unwrap();
        assert!(t.starts_with("[p. 12 (PDF page 1)]") && t.contains("[p. 14 (PDF page 3)]"), "{t}");

        assert!(call(&lib, "read_paper", &json!({"id": p.id, "source": "pdf", "pages": "40"})).unwrap_err().contains("its pages are 12–14"));
        assert!(call(&lib, "read_paper", &json!({"id": p.id, "source": "epub"})).is_err());
        // the default stays the reading view
        assert_eq!(call(&lib, "read_paper", &json!({"id": p.id})).unwrap()["text"], json!("The reading view."));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
