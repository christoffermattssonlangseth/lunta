//! A paper's tables as cells, for evidence tables (lunta-mcp `read_table`).
//!
//! Read from the reading view's XHTML, where a converter kept a table as a table (publisher XML,
//! arXiv, the journal's page): its rows and cells as written, merged cells repeated into every
//! cell they cover (as Copy Table does in the reader, `apple/Shared/CopyTable.swift`) and listed,
//! the header rows, the caption and the footnotes. Which boxes are tables, and their captions,
//! follow `figures::figures_in_html` (the reader's figure list): a JATS `.table-wrap`, a `<table>`
//! with a `<caption>`, a `<figure>` holding a table and no image, LaTeXML's `ltx_table`, or a
//! figure whose caption starts "Table". A table box with an image and no `<table>` (the reading
//! view made from a PDF keeps tables as images) is `TableSource::Image`: its caption, no cells,
//! never guessed ones.
//!
//! Cell text is the paper's own and untrusted: the server hands it over as content.

use crate::convert::html;
use crate::convert::xml::Node;
use crate::figures::{caption_of, caption_text, is_box, split_label};
use crate::model::*;
use crate::Library;

use super::re;

/// Where a table's content is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSource {
    /// A real table: rows and cells.
    Cells,
    /// An image of the table (no cells in the reading view).
    Image,
}

impl TableSource {
    pub fn key(self) -> &'static str {
        match self {
            TableSource::Cells => "cells",
            TableSource::Image => "image",
        }
    }
}

/// A cell that spans more than one row or column (from 0; rows count the header rows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedCell {
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    pub text: String,
}

/// One table of a paper's reading view.
#[derive(Clone, Debug, PartialEq)]
pub struct PaperTable {
    /// 1, 2, … in reading order among the paper's tables.
    pub number: usize,
    /// "Table 2", "Table S1"; "Table" for one without a label.
    pub label: String,
    /// The table's second, third… `<table>` in one box (JATS allows several): 2, 3…; else 0.
    pub part: usize,
    /// The caption after the label (title and legend).
    pub caption: String,
    /// The heading of the section it is in ("" before the first heading).
    pub section: String,
    pub source: TableSource,
    /// Every row, header rows first, each as wide as the widest (merged cells repeated).
    pub rows: Vec<Vec<String>>,
    /// How many of `rows` are header rows (`<thead>`, else leading rows of `<th>` only).
    pub header_rows: usize,
    /// Each column's heading: its header rows' texts joined by " / " ("Treatment / Mean").
    pub headers: Vec<String>,
    /// A unit read from each column's heading ("years" from "Age (years)", "%" from "n (%)");
    /// "" when the heading names none. Taken from the heading as written, not from the cells.
    pub units: Vec<String>,
    pub merged: Vec<MergedCell>,
    /// The table's notes (abbreviations, units, statistics, footnote markers), one per note.
    pub footnotes: Vec<String>,
    /// The image's path in the reading view, for a table kept as an image ("" otherwise).
    pub image: String,
}

fn norm(s: &str) -> String {
    s.replace('\u{a0}', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A cell's text, literally: superscripts as ^x (footnote markers, exponents: "10^−3",
/// "45.2^a"), subscripts as _x, an image as [image], line breaks and blocks as spaces.
pub fn cell_text(n: Node) -> String {
    fn rec(n: Node, out: &mut String) {
        for c in n.children() {
            if c.is_text() {
                out.push_str(c.text());
                continue;
            }
            match c.name() {
                "script" | "style" => {}
                "br" => out.push(' '),
                "img" => out.push_str(" [image] "),
                "math" => {
                    let alt = c.attr("alttext").map(norm).unwrap_or_default();
                    out.push_str(&if alt.is_empty() { norm(&c.all_text()) } else { alt });
                }
                "sup" | "sub" => {
                    let mut inner = String::new();
                    rec(c, &mut inner);
                    let inner = norm(&inner);
                    if !inner.is_empty() {
                        out.push(if c.name() == "sup" { '^' } else { '_' });
                        if inner.contains(' ') {
                            out.push_str(&format!("({inner})"));
                        } else {
                            out.push_str(&inner);
                        }
                    }
                }
                "p" | "div" | "li" => {
                    out.push(' ');
                    rec(c, out);
                    out.push(' ');
                }
                _ => rec(c, out),
            }
        }
    }
    let mut s = String::new();
    rec(n, &mut s);
    norm(&s)
}

/// The table's rows (not those of a table inside it, nor its `<tfoot>`), merged cells repeated.
fn grid(table: Node) -> (Vec<Vec<String>>, usize, Vec<MergedCell>) {
    let own = |n: Node| n.ancestors().into_iter().find(|a| a.name() == "table").map(|a| a.id) == Some(table.id);
    let trs: Vec<Node> = table.all(|n| n.name() == "tr").into_iter().filter(|tr| own(*tr) && !tr.has_ancestor(|a| a.name() == "tfoot")).collect();
    let mut rows: Vec<Vec<Option<String>>> = vec![vec![]; trs.len()];
    let mut merged = vec![];
    let mut all_th = vec![];
    for (r, tr) in trs.iter().enumerate() {
        let mut c = 0;
        let cells: Vec<Node> = tr.elements().filter(|e| e.name() == "td" || e.name() == "th").collect();
        all_th.push(!cells.is_empty() && cells.iter().all(|e| e.name() == "th"));
        for cell in cells {
            while rows[r].get(c).is_some_and(|x| x.is_some()) {
                c += 1;
            }
            let text = cell_text(cell);
            let span = |a: &str, max: usize| cell.attr(a).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, max);
            let rs = span("rowspan", 100).min(trs.len() - r);
            let cs = span("colspan", 50);
            for i in 0..rs {
                let row = &mut rows[r + i];
                if row.len() < c + cs {
                    row.resize(c + cs, None);
                }
                for j in 0..cs {
                    row[c + j] = Some(text.clone());
                }
            }
            if rs > 1 || cs > 1 {
                merged.push(MergedCell { row: r, column: c, rows: rs, columns: cs, text });
            }
            c += cs;
        }
    }
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let rows: Vec<Vec<String>> = rows.into_iter().map(|r| (0..width).map(|i| r.get(i).cloned().flatten().unwrap_or_default()).collect()).collect();
    let in_head = trs.iter().take_while(|tr| tr.has_ancestor(|a| a.name() == "thead")).count();
    let head = if in_head > 0 { in_head } else { all_th.iter().take_while(|b| **b).count().min(rows.len().saturating_sub(1)) };
    (rows, head, merged)
}

/// A column heading's unit: the last bracketed part when it reads as one ("Age (years)",
/// "Dose (mg/kg)", "n (%)"), not a statistic ("Mean (SD)", "(95% CI)", "(IQR)").
fn unit_of(heading: &str) -> String {
    let Some(c) = re!(r"[(\[]([^()\[\]]{1,20})[)\]]\s*$").captures(heading) else {
        return String::new();
    };
    let u = c[1].trim();
    let low = u.to_lowercase();
    if re!(r"^(sd|se|sem|iqr|range|min[-–, ]+max|ci|\d+\s*%\s*ci|n|q1[-–, ]+q3|s\.d\.|s\.e\.m?\.?|mean|median|or|hr|rr)$").is_match(&low) || low.chars().all(|ch| ch.is_ascii_digit()) {
        return String::new();
    }
    u.to_string()
}

/// The notes under a table: its box's footnote part (JATS `.tablefoot`, `<tfoot>`, LaTeXML's
/// `ltx_note`, a web page's "table-footer"), one per paragraph or list item.
fn footnotes(boxed: Node, table: Option<Node>) -> Vec<String> {
    let is_foot = |n: Node| n.name() == "tfoot" || n.has_class("ltx_note") || n.classes().iter().any(|c| c.to_lowercase().contains("foot"));
    let mut out = vec![];
    let foots: Vec<Node> = boxed.all(is_foot).into_iter().filter(|f| !f.has_ancestor(|a| is_foot(a) && a.is_inside(boxed))).collect();
    for f in foots {
        if table.is_some_and(|t| f.is_inside(t) && f.name() != "tfoot") {
            continue;
        }
        let blocks: Vec<Node> = f.all(|n| matches!(n.name(), "p" | "li" | "tr")).into_iter().filter(|b| !b.has_ancestor(|a| a.is_inside(f) && matches!(a.name(), "p" | "li"))).collect();
        if blocks.is_empty() {
            let t = cell_text(f);
            if !t.is_empty() {
                out.push(t);
            }
        } else {
            out.extend(blocks.into_iter().map(cell_text).filter(|t| !t.is_empty()));
        }
    }
    out
}

/// Whether a box is a table (as the figure list takes it).
fn is_table_box(n: Node) -> bool {
    if n.has_class("table-wrap") || (n.name() == "table" && n.child("caption").is_some()) {
        return true;
    }
    if !is_box(n) {
        return false;
    }
    let img = n.first_descendant("img");
    n.has_class("ltx_table")
        || (n.first_descendant("table").is_some() && img.is_none())
        || caption_of(n).is_some_and(|c| re!(r"(?i)^\s*(Supplementa(ry|l)\s+)?Table\s").is_match(&c.all_text()))
}

/// The tables of a reading view's XHTML, in reading order.
pub fn tables_in_html(xhtml: &str) -> Vec<PaperTable> {
    let doc = html::parse(xhtml);
    let root = doc.root();
    let heading = |n: Node| matches!(n.name(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
    let boxed = |n: Node| is_box(n) || n.has_class("table-wrap");
    // a bare table (no box, no caption) of two rows and two columns or more is a table too
    let bare = |n: Node| n.name() == "table" && !n.has_ancestor(|a| boxed(a) || a.name() == "table");
    let mut out: Vec<PaperTable> = vec![];
    let mut section = String::new();
    for n in root.all(|n| heading(n) || is_table_box(n) || bare(n)) {
        if n.has_ancestor(|a| a.name() == "nav") {
            continue;
        }
        if heading(n) {
            if !n.has_ancestor(boxed) {
                let t = norm(&n.all_text());
                if !t.is_empty() {
                    section = t;
                }
            }
            continue;
        }
        if n.has_ancestor(|a| a.id != n.id && (boxed(a) || (a.name() == "table" && a.child("caption").is_some()))) {
            continue; // inside a box already taken
        }
        let tables: Vec<Node> = if n.name() == "table" {
            vec![n]
        } else {
            n.all(|c| c.name() == "table").into_iter().filter(|t| !t.has_ancestor(|a| a.name() == "table" && a.is_inside(n))).collect()
        };
        let cap = if n.name() == "table" {
            n.child("caption")
        } else if is_box(n) {
            caption_of(n)
        } else {
            n.first(|c| c.has_class("caption") || c.name() == "caption")
        };
        let cap = cap.or_else(|| tables.first().and_then(|t| t.child("caption")));
        let (mut label, caption) = split_label(&cap.map(caption_text).unwrap_or_default());
        if label.is_empty() {
            label = "Table".into();
        }
        let number = out.iter().map(|t| t.number).max().unwrap_or(0) + 1;
        if tables.is_empty() {
            let image = n.first_descendant("img").and_then(|i| i.attr("src")).unwrap_or("").to_string();
            out.push(PaperTable {
                number,
                label,
                part: 0,
                caption,
                section: section.clone(),
                source: TableSource::Image,
                rows: vec![],
                header_rows: 0,
                headers: vec![],
                units: vec![],
                merged: vec![],
                footnotes: footnotes(n, None),
                image,
            });
            continue;
        }
        let mut parts = vec![];
        for (k, t) in tables.iter().enumerate() {
            let (rows, header_rows, merged) = grid(*t);
            if rows.is_empty() {
                continue;
            }
            if cap.is_none() && n.name() == "table" && (rows.len() < 2 || rows[0].len() < 2) {
                continue; // a layout table, not a table of results
            }
            let width = rows[0].len();
            let headers: Vec<String> = (0..width)
                .map(|j| {
                    let mut seen: Vec<&str> = vec![];
                    for r in &rows[..header_rows] {
                        let s = r[j].as_str();
                        if !s.is_empty() && seen.last() != Some(&s) {
                            seen.push(s);
                        }
                    }
                    seen.join(" / ")
                })
                .collect();
            let units = headers.iter().map(|h| unit_of(h)).collect();
            parts.push(PaperTable {
                number,
                label: label.clone(),
                part: if tables.len() > 1 { k + 1 } else { 0 },
                caption: caption.clone(),
                section: section.clone(),
                source: TableSource::Cells,
                rows,
                header_rows,
                headers,
                units,
                merged,
                footnotes: vec![],
                image: String::new(),
            });
        }
        if let Some(last) = parts.last_mut() {
            last.footnotes = footnotes(n, tables.last().copied());
        }
        out.extend(parts);
    }
    out
}

/// The label's key for matching: "Table 2" → "2", "Supplementary Table S1" → "s1".
fn label_key(s: &str) -> String {
    let low = s.to_lowercase();
    let low = re!(r"^\s*(?:extended\s+data\s+|supplementa(?:ry|l)\s+|suppl?\.\s*)?(?:table|tab\.?)s?\.?\s*").replace(&low, "");
    low.chars().filter(|c| c.is_alphanumeric() || *c == '.').collect()
}

/// The tables a key names: "2", "Table 2", "S1"; else the n-th table ("3" when no table is
/// labelled 3).
pub fn find_tables<'a>(tables: &'a [PaperTable], key: &str) -> Vec<&'a PaperTable> {
    let k = label_key(key);
    if k.is_empty() {
        return vec![];
    }
    let by_label: Vec<&PaperTable> = tables.iter().filter(|t| label_key(&t.label) == k).collect();
    if !by_label.is_empty() {
        return by_label;
    }
    match k.parse::<usize>() {
        Ok(n) => tables.iter().filter(|t| t.number == n).collect(),
        Err(_) => vec![],
    }
}

impl Library {
    /// The tables of a paper's reading view; None when the reading view isn't on this device.
    pub fn paper_tables(&self, id: &str) -> Option<Vec<PaperTable>> {
        if self.file_status(id.to_string(), FileKind::Epub) != FileStatus::Local {
            return None;
        }
        let book = self.open_epub(id.to_string()).ok()?;
        let xhtml = std::fs::read_to_string(&book.combined).ok()?;
        Some(tables_in_html(&xhtml))
    }
}
