//! **Evidence tools for agents** (lunta-mcp): reading a paper by its sections, checking quotes,
//! checking a manuscript's citations against the cited papers, and finding the sentences in the
//! library's papers that cite a paper. All of it is local: the papers' text on this device, no
//! network and no model.
//!
//! A paper's text here is its reading view's, cut at its headings (`PaperText`): from the EPUB
//! when it is on this device (the converter's `<h1>`–`<h6>`, figure and table captions), else
//! from fulltext.txt (one paragraph per line; headings are the short lines `claims::heading`
//! takes for one). Sections have ids `s1`, `s2`, … in reading order, the same for the same
//! reading view.
//!
//! - [`quotes`]: is a quote word for word in the paper, nearly (with the paper's own wording), or not.
//! - [`manuscript`]: a manuscript's citations (LaTeX, Markdown/Pandoc, plain text, Word), each
//!   resolved to a library paper, and the cited paper's passages that best match the sentence.
//! - [`citing`]: the sentences in other papers of the library that cite a paper.
//! - [`passages`]: the passages of a set of papers that best match a few queries, ranked across
//!   them (find_passages, the Challenge prompt).
//! - [`bibsync`]: a draft's bibliography from the library, and which paper each citation key means.
//! - [`claimdiff`]: what a revision changed in a manuscript's cited claims.
//! - [`handout`]: a handout's quotations checked against the highlights they come from.
//! - [`references`]: a reading list against the library, and what importing a reference list would do.
//! - [`datasets`]: the repository accessions and dataset DOIs papers name, and the ones they share.
//! - [`tables`]: a paper's tables as cells, with headers, merged cells, caption and footnotes.
//! - [`corpus`]: chosen sections of every paper in a folder searched for terms, with coverage;
//!   a review's corpus as a portable manifest, and what changed since an earlier one.
//! - [`extractions`]: two evidence tables of the same studies compared value by value.
//!
//! The text returned is the papers' own, which is untrusted: the MCP server hands it over in
//! fields named for it and says so in its instructions.

use crate::model::*;
use crate::Library;

pub mod citing;
pub mod datasets;
pub mod manuscript;
pub mod passages;
pub mod quotes;
// writing tools: bibliography and keys, a revision's claims, a handout, reading lists and imports
pub mod bibsync;
pub mod claimdiff;
pub mod handout;
pub mod references;
#[cfg(test)]
mod writing_tests;
pub mod trace;
#[cfg(all(test, feature = "convert"))]
mod trace_eval;
// literature reviews and evidence tables: tables as cells, scanning a corpus's sections, a
// review's manifest, reconciling two extractions
pub mod corpus;
pub mod extractions;
pub mod tables;

#[cfg(test)]
mod tests;

macro_rules! re {
    ($p:expr) => {{
        static R: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        R.get_or_init(|| regex::Regex::new($p).unwrap())
    }};
}
pub(crate) use re;

/// Where a paper's text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSource {
    /// The reading view (EPUB), with its headings and captions.
    ReadingView,
    /// fulltext.txt: headings guessed from short lines.
    FullText,
}

impl TextSource {
    pub fn key(self) -> &'static str {
        match self {
            TextSource::ReadingView => "reading_view",
            TextSource::FullText => "full_text",
        }
    }
}

/// A figure's or table's caption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caption {
    /// "Figure 2", "Table 1", "Supplementary Figure S3" ("" when the caption has no number).
    pub label: String,
    pub text: String,
}

/// One section of a paper: its heading and the paragraphs under it (up to the next heading).
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// "s1", "s2", … in reading order.
    pub id: String,
    /// The heading as written ("" for text before the first heading).
    pub title: String,
    /// 1–6 (h1–h6); 1 for headings guessed from the full text; 0 for text before the first heading.
    pub level: u32,
    /// Its paragraphs, one per line, word for word.
    pub lines: Vec<String>,
    pub figures: Vec<Caption>,
    pub tables: Vec<Caption>,
    /// Where it is in `PaperText::text`, in characters: [start, end), its heading line included.
    pub start: usize,
    pub end: usize,
}

impl Section {
    pub fn words(&self) -> usize {
        self.lines.iter().map(|l| l.split_whitespace().count()).sum()
    }
    /// References, acknowledgements, funding and the like (not evidence).
    pub fn is_back_matter(&self) -> bool {
        !self.title.is_empty() && crate::claims::skipped(&self.title)
    }
    pub fn is_reference_list(&self) -> bool {
        let t = bare_title(&self.title);
        ["references", "reference list", "bibliography", "literature cited", "works cited", "cited literature", "references and notes"].contains(&t.as_str())
    }
}

/// A paper's text in sections.
#[derive(Clone, Debug, PartialEq)]
pub struct PaperText {
    pub source: TextSource,
    pub sections: Vec<Section>,
    /// Every section's heading and lines, one per line: what offsets count in.
    pub text: String,
}

impl PaperText {
    fn build(source: TextSource, mut sections: Vec<Section>) -> PaperText {
        sections.retain(|s| !s.title.is_empty() || !s.lines.is_empty());
        let mut text = String::new();
        let mut n = 0usize;
        for (i, s) in sections.iter_mut().enumerate() {
            s.id = format!("s{}", i + 1);
            s.start = n;
            if !s.title.is_empty() {
                text.push_str(&s.title);
                text.push('\n');
                n += s.title.chars().count() + 1;
            }
            for l in &s.lines {
                text.push_str(l);
                text.push('\n');
                n += l.chars().count() + 1;
            }
            s.end = n;
        }
        PaperText { source, sections, text }
    }

    pub fn words(&self) -> usize {
        self.sections.iter().map(Section::words).sum()
    }

    /// The section a character offset of `text` is in.
    pub fn section_at(&self, offset: usize) -> Option<&Section> {
        self.sections.iter().find(|s| offset >= s.start && offset < s.end).or(self.sections.last().filter(|s| offset >= s.end))
    }

    /// The section a key names: its id ("s3"), else its title, numbering, case and punctuation
    /// aside ("Methods" for "2. Materials and Methods" when no heading is just "Methods"): the
    /// same title first, then one starting with it, then one containing it.
    pub fn find(&self, key: &str) -> Option<usize> {
        let k = key.trim();
        if let Some(i) = self.sections.iter().position(|s| s.id.eq_ignore_ascii_case(k)) {
            return Some(i);
        }
        let want = bare_title(k);
        if want.is_empty() {
            return None;
        }
        let titles: Vec<String> = self.sections.iter().map(|s| bare_title(&s.title)).collect();
        titles
            .iter()
            .position(|t| *t == want)
            .or_else(|| titles.iter().position(|t| t.starts_with(&want)))
            .or_else(|| titles.iter().position(|t| t.contains(&want)))
    }

    /// The sections a section's text runs over: itself, and with `subsections` the ones under it
    /// (after it, at a deeper level).
    pub fn span(&self, i: usize, subsections: bool) -> std::ops::Range<usize> {
        let level = self.sections[i].level;
        let mut end = i + 1;
        if subsections && level > 0 {
            while end < self.sections.len() && self.sections[end].level > level {
                end += 1;
            }
        }
        i..end
    }

    /// A section's text (its heading, then its paragraphs; with `subsections` the sections under it too).
    pub fn section_text(&self, i: usize, subsections: bool) -> String {
        self.sections[self.span(i, subsections)]
            .iter()
            .enumerate()
            .map(|(k, s)| {
                let head = if s.title.is_empty() {
                    String::new()
                } else if k == 0 {
                    format!("{}\n", s.title)
                } else {
                    format!("\n{} {}\n", "#".repeat(s.level.max(1) as usize + 1), s.title)
                };
                format!("{head}{}", s.lines.join("\n"))
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    }

    pub fn has_reference_list(&self) -> bool {
        self.sections.iter().any(|s| s.is_reference_list() && !s.lines.is_empty())
    }
}

/// A heading without its numbering and punctuation, lower case: "2.1. Materials and Methods" →
/// "materials and methods", "II. RESULTS" → "results".
pub fn bare_title(t: &str) -> String {
    let low = t.trim().to_lowercase();
    let s = re!(r"^(?:(?:\d+[a-z]?\.?)+|[ivxlc]+\.|[a-h]\.|[a-h]\))\s+").replace(&low, "");
    s.trim_matches(|c: char| !c.is_alphanumeric()).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Figure 2", "Table S1", "Extended Data Fig. 3" at the start of a caption, written the one way.
pub fn caption_label(caption: &str) -> String {
    let Some(c) = re!(r"(?i)^\s*((?:supplementary|extended data|supporting)\s+)?(fig(?:ure)?s?\.?|tab(?:le)?\.?)\s*(S?\d+[A-Za-z]?)\b").captures(caption) else {
        return String::new();
    };
    let pre = c.get(1).map(|m| {
        let w = m.as_str().trim().to_lowercase();
        let mut cs = w.chars();
        format!("{}{} ", cs.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(), cs.as_str())
    });
    let kind = if c[2].to_lowercase().starts_with("tab") { "Table" } else { "Figure" };
    format!("{}{kind} {}", pre.unwrap_or_default().replace("Extended data", "Extended Data"), &c[3])
}

fn is_table_caption(caption: &str) -> bool {
    caption_label(caption).contains("Table")
}

// ---------------------------------------------------------------- from the reading view's XHTML

fn unescape(s: &str) -> String {
    let s = re!(r"&#(x[0-9a-fA-F]+|\d+);").replace_all(s, |c: &regex::Captures| {
        let v = &c[1];
        let n = if let Some(h) = v.strip_prefix('x') { u32::from_str_radix(h, 16).ok() } else { v.parse().ok() };
        n.and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default()
    });
    s.replace("&nbsp;", "\u{a0}").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Inline markup's text, its whitespace as single spaces (no-break spaces as plain ones).
fn inline_text(html: &str) -> String {
    let t = re!(r"(?s)<[^>]+>").replace_all(html, "");
    unescape(&t).replace('\u{a0}', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Block markup's text, a line per block (paragraph, list item, caption, table row: its cells
/// separated by " | ").
fn block_lines(html: &str) -> Vec<String> {
    let t = re!(r"(?is)</t[dh]\s*>").replace_all(html, " | ");
    let t = re!(r"(?is)</(?:p|h[1-6]|li|figcaption|div|tr|caption|blockquote|pre|dt|dd|section|figure|table)\s*>|<br\s*/?>").replace_all(&t, "\n");
    let t = re!(r"(?s)<[^>]+>").replace_all(&t, "");
    unescape(&t)
        .replace('\u{a0}', " ")
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|l| l.trim_end_matches(" |").trim_end_matches('|').trim().to_string())
        .filter(|l| !l.is_empty() && l != "[Figure image not available]")
        .collect()
}

fn captions_in(html: &str) -> (Vec<Caption>, Vec<Caption>) {
    let (mut figures, mut tables) = (vec![], vec![]);
    for c in re!(r"(?is)<figcaption\b[^>]*>(.*?)</figcaption\s*>").captures_iter(html) {
        let text = inline_text(&c[1]);
        if text.is_empty() {
            continue;
        }
        let cap = Caption { label: caption_label(&text), text };
        if is_table_caption(&cap.text) { tables.push(cap) } else { figures.push(cap) }
    }
    // a JATS table: <div class="table-wrap"><p class="caption">…; an HTML table's <caption>
    for c in re!(r#"(?is)<div\b[^>]*class="table-wrap"[^>]*>\s*<p\b[^>]*class="caption"[^>]*>(.*?)</p\s*>|<caption\b[^>]*>(.*?)</caption\s*>"#).captures_iter(html) {
        let text = inline_text(c.get(1).or(c.get(2)).map(|m| m.as_str()).unwrap_or(""));
        if !text.is_empty() {
            tables.push(Caption { label: caption_label(&text), text });
        }
    }
    (figures, tables)
}

/// A reading view's XHTML (one document, or its sections one after another) in sections.
pub fn from_html(html: &str) -> PaperText {
    let body = match (html.find("<body"), html.rfind("</body>")) {
        (Some(a), Some(b)) if a < b => html[a..b].find('>').map(|k| &html[a + k + 1..b]).unwrap_or(&html[a..b]),
        _ => html,
    };
    let body = re!(r"(?is)<script\b.*?</script\s*>").replace_all(body, "");
    let body = re!(r"(?is)<style\b.*?</style\s*>").replace_all(&body, "");
    let body = re!(r"(?is)<nav\b.*?</nav\s*>").replace_all(&body, "");
    let mut sections = vec![];
    let new = |title: String, level: u32| Section { id: String::new(), title, level, lines: vec![], figures: vec![], tables: vec![], start: 0, end: 0 };
    let mut cur = new(String::new(), 0);
    let fill = |s: &mut Section, seg: &str| {
        s.lines.extend(block_lines(seg));
        let (f, t) = captions_in(seg);
        s.figures.extend(f);
        s.tables.extend(t);
    };
    let mut last = 0;
    for m in re!(r"(?is)<h([1-6])\b[^>]*>(.*?)</h[1-6]\s*>").captures_iter(&body) {
        let whole = m.get(0).unwrap();
        fill(&mut cur, &body[last..whole.start()]);
        last = whole.end();
        let title = inline_text(&m[2]);
        if title.is_empty() {
            continue;
        }
        sections.push(std::mem::replace(&mut cur, new(title, m[1].parse().unwrap_or(1))));
    }
    fill(&mut cur, &body[last..]);
    sections.push(cur);
    PaperText::build(TextSource::ReadingView, sections)
}

/// fulltext.txt (a paragraph per line) in sections: a short line that reads as a heading starts one.
pub fn from_plain(text: &str) -> PaperText {
    let mut sections = vec![];
    let mut cur = Section { id: String::new(), title: String::new(), level: 0, lines: vec![], figures: vec![], tables: vec![], start: 0, end: 0 };
    for line in text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()) {
        if crate::claims::heading(&line) {
            let next = Section { id: String::new(), title: line, level: 1, lines: vec![], figures: vec![], tables: vec![], start: 0, end: 0 };
            sections.push(std::mem::replace(&mut cur, next));
            continue;
        }
        let label = caption_label(&line);
        // a caption is a line of its own that starts "Figure 2." / "Table 1:" (not "Figure 2 shows")
        if !label.is_empty() && re!(r"(?i)^\s*(?:\w+\s+)?(?:\w+\s+)?(?:fig(?:ure)?s?\.?|tab(?:le)?\.?)\s*S?\d+[A-Za-z]?\s*[.:|—–-]").is_match(&line) {
            let cap = Caption { label, text: line.clone() };
            if is_table_caption(&line) { cur.tables.push(cap) } else { cur.figures.push(cap) }
        }
        cur.lines.push(line);
    }
    sections.push(cur);
    PaperText::build(TextSource::FullText, sections)
}

impl Library {
    /// A paper's text in sections: its reading view's when that is on this device, else its
    /// fulltext.txt's; None when it has neither.
    pub fn paper_text(&self, id: &str) -> Option<PaperText> {
        if self.file_status(id.to_string(), FileKind::Epub) == FileStatus::Local {
            if let Ok(book) = self.open_epub(id.to_string()) {
                if let Ok(html) = std::fs::read_to_string(&book.combined) {
                    let t = from_html(&html);
                    if t.words() > 0 {
                        return Some(t);
                    }
                }
            }
        }
        let path = self.file_path(id.to_string(), FileKind::Fulltext)?;
        let text = std::fs::read_to_string(path).ok()?;
        let t = from_plain(&text);
        (t.words() > 0).then_some(t)
    }
}
