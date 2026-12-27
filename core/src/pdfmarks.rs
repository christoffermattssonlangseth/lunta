//! Highlights and notes other apps wrote into a PDF (Preview, Acrobat, Mendeley, Zotero's export,
//! GoodNotes…), made Lunta highlights: Import Highlights from PDF.
//!
//! The app reads the PDF's annotations (PDFKit on the Mac, iPhone and iPad; PDFium, `read_pdf_marks`
//! in `pdfmarks_read`, on Windows, Linux and Android): each Highlight, Underline, StrikeOut and
//! Squiggly with the text under it, and each Text (sticky) and FreeText note, as a [`PdfMark`]. The
//! core turns them into highlights ([`Library::pdf_marks_to_import`], which the app shows for review
//! first: a review manuscript's PDF can carry an editor's comments) and saves the ones chosen
//! ([`Library::import_pdf_marks`]).
//!
//! An imported highlight is a PDF highlight (`location` "pdf", `spans` where the app could tell
//! them) with the mark's quote, the nearest of Lunta's four colours, its comment as the note and
//! its date as when it was made; the reading view finds it by its quote as it finds any PDF
//! highlight. A note on a page with no text under it becomes a note on the whole paper beginning
//! "Page N:", as Zotero's sticky notes do (`zotero`). A reply to a mark (`reply_to`) is added to
//! that mark's note, after its author's name.
//!
//! Which marks were imported is kept in the op log (`OpKind::PdfMarksImported`, by the mark's
//! [`mark_key`]), so every device knows: a mark is not offered again once imported, even after
//! its highlight is deleted in Lunta, and the PDF view hides the PDF's own drawing of the marks
//! Lunta now draws itself. A mark whose words are already a highlight of the paper is not offered
//! either. Older versions skip the op.

use crate::model::*;
use crate::store::OpKind;
use crate::Library;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A highlight or note in a PDF, as the app read it from the file.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PdfMark {
    /// Tells this mark apart from the others in the PDF, the same on every device and platform
    /// (see [`mark_key`]).
    pub key: String,
    /// The page, from 0.
    pub page: u32,
    /// "highlight", "underline", "strikeout", "squiggly", "note" (a sticky note) or "text" (a text
    /// box written on the page).
    pub kind: String,
    /// The words it marks ("" for a note).
    pub quote: String,
    /// A little of the page's text just before and after the words.
    pub prefix: String,
    pub suffix: String,
    /// Where the words are, as a PDF highlight's `spans` (PDFKit's page text): "" when unknown.
    pub spans: String,
    /// Roughly where it falls in the paper's text (the characters of the pages before it, then its
    /// offset on the page), as a PDF highlight's `position`.
    pub start: i64,
    /// Its comment (the annotation's contents).
    pub note: String,
    /// Its colour, "#rrggbb" ("" when it has none).
    pub color: String,
    /// Who made it (the annotation's /T), "" when it doesn't say.
    pub author: String,
    /// When it was made or last changed, as the PDF writes dates ("D:20210305143000+01'00'"), or "".
    pub date: String,
    /// The key of the mark this one replies to ("" when it isn't a reply).
    pub reply_to: String,
}

/// A highlight or note a mark of the PDF would become (`Library::pdf_marks_to_import`), for the
/// review step: the mark's key, kind, page and author, and the highlight (not saved).
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PdfMarkImport {
    pub key: String,
    pub kind: String,
    pub page: u32,
    pub author: String,
    pub highlight: Annotation,
}

/// A mark imported (`OpKind::PdfMarksImported`): its key, the highlight it became, who made it.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ImportedMark {
    pub key: String,
    /// The highlight's id ("" for a reply, which went into another mark's note).
    pub annotation: String,
    pub author: String,
}

/// What a mark is called, the same on every platform: its page and the annotation's /NM (its name,
/// which the app that made it gives it), or without a name its kind and its /Rect rounded to whole
/// points ("p3/nm:7f0c…", "p3/highlight/72,700,301,713").
#[uniffi::export]
pub fn mark_key(page: u32, kind: String, name: String, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    let name = name.trim();
    if !name.is_empty() {
        return format!("p{page}/nm:{name}");
    }
    let r = |v: f64| if v.is_finite() { v.round() as i64 } else { 0 };
    let (a, b) = (x0.min(x1), x0.max(x1));
    let (c, d) = (y0.min(y1), y0.max(y1));
    format!("p{page}/{}/{},{},{},{}", kind.trim(), r(a), r(c), r(b), r(d))
}

/// A PDF date ("D:20210305143000+01'00'", "D:2021", "20210305") as milliseconds since 1970; None
/// when it can't be read.
pub fn pdf_date_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let s = s.strip_prefix("D:").unwrap_or(s);
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 4 {
        return None;
    }
    let num = |a: usize, b: usize, default: i64| digits.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(default);
    let (y, mo, d) = (num(0, 4, 0), num(4, 6, 1), num(6, 8, 1));
    let (h, mi, sec) = (num(8, 10, 0), num(10, 12, 0), num(12, 14, 0));
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 || y < 1900 {
        return None;
    }
    // the offset from UTC after the time: Z, +HH'mm' or -HH'mm'
    let rest = &s[digits.len()..];
    let mut offset = 0i64;
    if let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
        let t: String = rest[1..].chars().filter(|c| c.is_ascii_digit()).collect();
        let oh = t.get(0..2).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let om = t.get(2..4).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        offset = (oh * 60 + om) * 60 * if sign == '-' { -1 } else { 1 };
    }
    // days from 1970-01-01 (Howard Hinnant's days_from_civil)
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(((days * 86400 + h * 3600 + mi * 60 + sec) - offset) * 1000)
}

/// The nearest of Lunta's four colours to a mark's ("#rrggbb"), by its hue: reds, pinks and
/// magentas pink, oranges and yellows yellow, greens green, cyans, blues and purples blue (as
/// Zotero's purple is); greys, and no colour, yellow.
pub fn nearest_color(hex: &str) -> &'static str {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return "yellow";
    }
    let ch = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map(|v| v as f64 / 255.0);
    let (Ok(r), Ok(g), Ok(b)) = (ch(0), ch(2), ch(4)) else { return "yellow" };
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 0.12 {
        return "yellow";
    }
    let d = max - min;
    let hue = if max == r { 60.0 * ((g - b) / d).rem_euclid(6.0) } else if max == g { 60.0 * ((b - r) / d + 2.0) } else { 60.0 * ((r - g) / d + 4.0) };
    match hue {
        x if x < 20.0 || x >= 290.0 => "pink",
        x if x < 75.0 => "yellow",
        x if x < 165.0 => "green",
        _ => "blue",
    }
}

/// Letters and digits only, lower case: two quotes are the same words whatever the spaces, hyphens
/// and quote marks.
fn words(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The highlights `marks` would become in `existing`'s paper, those already imported (`imported`
/// keys) or already there (the same words as a highlight of the paper) left out, each with the
/// mark it comes from (its key in `origins`). Replies go into their mark's note.
pub(crate) fn candidates(
    paper: &str,
    marks: &[PdfMark],
    existing: &[Annotation],
    imported: &HashSet<String>,
    reading: Option<&str>,
    now: i64,
) -> Vec<(Annotation, PdfMark)> {
    let have: HashSet<String> = existing.iter().map(|a| words(&a.quote)).filter(|w| !w.is_empty()).collect();
    let have_notes: HashSet<String> = existing.iter().filter(|a| a.quote.trim().is_empty()).map(|a| words(&a.note)).collect();
    let keys: HashSet<&str> = marks.iter().map(|m| m.key.as_str()).collect();
    // replies, by the mark they answer, in the order they come
    // (a reply to a mark imported before is a note of its own: that highlight is saved already)
    let merges = |m: &PdfMark| !m.reply_to.is_empty() && keys.contains(m.reply_to.as_str()) && !imported.contains(&m.reply_to);
    let mut replies: HashMap<&str, Vec<&PdfMark>> = HashMap::new();
    for m in marks.iter().filter(|m| merges(m)) {
        replies.entry(m.reply_to.as_str()).or_default().push(m);
    }
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for m in marks {
        if m.key.is_empty() || imported.contains(&m.key) || !seen.insert(m.key.clone()) {
            continue;
        }
        if merges(m) {
            continue;
        }
        let mut note = m.note.trim().to_string();
        if !m.reply_to.is_empty() && !note.is_empty() && !m.author.trim().is_empty() {
            note = format!("{}: {note}", m.author.trim());
        }
        for r in replies.get(m.key.as_str()).into_iter().flatten() {
            let t = r.note.trim();
            if t.is_empty() {
                continue;
            }
            if !note.is_empty() {
                note.push_str("\n\n");
            }
            let who = r.author.trim();
            note.push_str(&if who.is_empty() { t.to_string() } else { format!("{who}: {t}") });
        }
        // an underline, a strike-through or a squiggle says so at the start of its note (Lunta's
        // highlights have one style)
        let style = match m.kind.as_str() {
            "underline" => Some("Underline"),
            "strikeout" => Some("Strikeout"),
            "squiggly" => Some("Squiggly"),
            _ => None,
        };
        if let Some(st) = style.filter(|_| words(&m.quote).chars().count() >= 2) {
            note = if note.is_empty() { st.to_string() } else { format!("{st}: {note}") };
        }
        let quote = clean(&m.quote);
        let at = pdf_date_ms(&m.date).filter(|t| *t > 0 && *t <= now).unwrap_or(now);
        let color = nearest_color(&m.color);
        let a = if words(&quote).chars().count() >= 2 {
            if have.contains(&words(&quote)) {
                continue;
            }
            // found in the reading view, as an agent's quote is (`Library::anchor_highlight`): a
            // reading-view highlight there, on every platform (the PDF finds it by its spans or
            // quote); else a PDF highlight, found by its quote
            let placed = reading.and_then(|text| {
                let before: Vec<&str> = m.prefix.split_whitespace().collect();
                let before = (!before.is_empty()).then(|| before[before.len().saturating_sub(4)..].join(" "));
                crate::highlight::locate(text, &quote, before.as_deref())
                    .or_else(|_| crate::highlight::locate(text, &quote, None))
                    .ok()
                    .map(|r| crate::highlight::anchor(paper, text, r, "epub"))
            });
            if placed.as_ref().is_some_and(|p| have.contains(&words(&p.quote))) {
                continue;
            }
            let base = placed.unwrap_or_else(|| Annotation {
                id: String::new(),
                paper_id: paper.to_string(),
                kind: AnnotationKind::Highlight,
                color: String::new(),
                location: "pdf".into(),
                position: m.start.max(0).to_string(),
                quote,
                prefix: m.prefix.chars().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect(),
                suffix: m.suffix.chars().take(40).collect(),
                note: String::new(),
                created: 0,
                modified: 0,
                spans: String::new(),
            });
            Annotation {
                kind: if note.is_empty() { AnnotationKind::Highlight } else { AnnotationKind::Note },
                color: color.into(),
                note,
                created: at,
                modified: at,
                spans: m.spans.clone(),
                ..base
            }
        } else {
            // a note with no words under it (a sticky note, a text box, a mark over a figure):
            // a note on the whole paper, saying which page
            if note.is_empty() {
                continue;
            }
            let note = format!("Page {}: {note}", m.page + 1);
            if have_notes.contains(&words(&note)) {
                continue;
            }
            Annotation {
                id: String::new(),
                paper_id: paper.to_string(),
                kind: AnnotationKind::Note,
                color: color.into(),
                location: "paper".into(),
                position: String::new(),
                quote: String::new(),
                prefix: String::new(),
                suffix: String::new(),
                note,
                created: at,
                modified: at,
                spans: String::new(),
            }
        };
        out.push((a, m.clone()));
    }
    out
}

/// The words a text mark covers on a page, from the page's characters (each with its centre, None
/// for one with no place, such as a space the PDF library made up) and the mark's quadrilaterals
/// (left, bottom, right, top): the characters whose centre is inside one, in the page's order,
/// spaces between kept as one; the text of other lines or columns between them left out. Returns
/// the first and last character's index on the page and the words; None when it covers none.
pub fn marked_text(chars: &[(char, Option<(f64, f64)>)], quads: &[(f64, f64, f64, f64)]) -> Option<(usize, usize, String)> {
    let inside = |(x, y): (f64, f64)| quads.iter().any(|&(l, b, r, t)| x >= l.min(r) - 0.5 && x <= l.max(r) + 0.5 && y >= b.min(t) && y <= b.max(t));
    let hit: Vec<bool> = chars.iter().map(|(_, c)| c.is_some_and(inside)).collect();
    let first = hit.iter().position(|h| *h)?;
    let last = hit.iter().rposition(|h| *h)?;
    let mut out = String::new();
    let mut gap = false;
    for i in first..=last {
        let ch = chars[i].0;
        if hit[i] && !ch.is_whitespace() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            out.push(ch);
            gap = false;
        } else if ch.is_whitespace() || !hit[i] {
            gap = true;
        }
    }
    // a word broken over two lines ("obser- vers") is joined
    let c: Vec<char> = out.chars().collect();
    let mut joined = String::with_capacity(out.len());
    let mut i = 0;
    while i < c.len() {
        if c[i] == '-' && i > 0 && c[i - 1].is_alphabetic() && c.get(i + 1) == Some(&' ') && c.get(i + 2).is_some_and(|n| n.is_lowercase()) {
            i += 2;
            continue;
        }
        joined.push(c[i]);
        i += 1;
    }
    let out = joined;
    Some((first, last + 1, out))
}

#[uniffi::export]
impl Library {
    /// The highlights and notes the PDF's marks (as the app read them from the paper's PDF) would
    /// become, not saved: those imported before (on any device) and those whose words are already
    /// a highlight of the paper are left out. For the review step of Import Highlights from PDF.
    pub fn pdf_marks_to_import(&self, paper: String, marks: Vec<PdfMark>) -> Vec<PdfMarkImport> {
        let existing = self.annotations(paper.clone());
        let imported: HashSet<String> = self.imported_pdf_marks(paper.clone()).into_iter().map(|m| m.key).collect();
        let reading = self.reading_text(&paper);
        candidates(&paper, &marks, &existing, &imported, reading.as_deref(), now_ms())
            .into_iter()
            .map(|(a, m)| PdfMarkImport { key: m.key, kind: m.kind, page: m.page, author: m.author.trim().to_string(), highlight: a })
            .collect()
    }

    /// Imports the marks of the paper's PDF chosen in the review step (`chosen`: their keys; all
    /// the PDF's `marks` are given, for the replies to them) as highlights and notes, and keeps
    /// which marks they were (synced), so they aren't offered again. Returns the highlights saved.
    pub fn import_pdf_marks(&self, paper: String, marks: Vec<PdfMark>, chosen: Vec<String>) -> Result<Vec<Annotation>> {
        let chosen: HashSet<String> = chosen.into_iter().collect();
        if self.paper(paper.clone()).is_none() {
            return Err(CoreError::NotFound(paper));
        }
        let existing = self.annotations(paper.clone());
        let imported: HashSet<String> = self.imported_pdf_marks(paper.clone()).into_iter().map(|m| m.key).collect();
        let now = now_ms();
        let reading = self.reading_text(&paper);
        let made = candidates(&paper, &marks, &existing, &imported, reading.as_deref(), now);
        let mut saved = Vec::new();
        let mut record = Vec::new();
        for (mut a, m) in made.into_iter().filter(|(_, m)| chosen.contains(&m.key)) {
            a.id = uuid::Uuid::new_v4().to_string();
            self.op(OpKind::AnnotationUpsert { annotation: a.clone() })?;
            record.push(ImportedMark { key: m.key.clone(), annotation: a.id.clone(), author: m.author.trim().to_string() });
            // its replies are in its note: theirs are imported too
            for r in marks.iter().filter(|r| r.reply_to == m.key && !r.key.is_empty() && !imported.contains(&r.key)) {
                record.push(ImportedMark { key: r.key.clone(), annotation: String::new(), author: r.author.trim().to_string() });
            }
            saved.push(a);
        }
        if !record.is_empty() {
            self.op(OpKind::PdfMarksImported { paper: paper.clone(), marks: record })?;
            self.reindex()?;
        }
        Ok(saved)
    }

    /// The marks of the paper's PDF imported so far, on any device (the PDF view leaves the PDF's
    /// own drawing of them out: Lunta draws their highlights).
    pub fn imported_pdf_marks(&self, paper: String) -> Vec<ImportedMark> {
        let g = self.inner.lock().unwrap();
        g.state.pdf_marks.get(&paper).map(|m| m.values().cloned().collect()).unwrap_or_default()
    }
}

impl Library {
    /// The paper's reading view's text, as the reader finds passages in it (None without one on
    /// this device).
    fn reading_text(&self, paper: &str) -> Option<String> {
        self.file_path(paper.to_string(), FileKind::Epub)?;
        let book = self.open_epub(paper.to_string()).ok()?;
        Some(crate::highlight::dom_text(&std::fs::read_to_string(&book.combined).ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(key: &str, kind: &str, quote: &str, note: &str) -> PdfMark {
        PdfMark { key: key.into(), page: 2, kind: kind.into(), quote: quote.into(), note: note.into(), color: "#ffff00".into(), start: 4200, ..Default::default() }
    }

    #[test]
    fn keys_dates_colours() {
        assert_eq!(mark_key(3, "highlight".into(), "".into(), 301.4, 713.2, 72.0, 699.6), "p3/highlight/72,700,301,713");
        assert_eq!(mark_key(0, "note".into(), " 7f0c ".into(), 0.0, 0.0, 0.0, 0.0), "p0/nm:7f0c");
        assert_eq!(pdf_date_ms("D:19700101000000Z"), Some(0));
        assert_eq!(pdf_date_ms("D:20210305143000+01'00'"), Some(1_614_951_000_000));
        assert_eq!(pdf_date_ms("D:2021"), Some(1_609_459_200_000));
        assert_eq!(pdf_date_ms("yesterday"), None);
        let names: Vec<&str> = ["#ffff00", "#ffd400", "#f19837", "#ff0000", "#ff6666", "#e56eee", "#5fb236", "#00ffff", "#2ea8e5", "#a28ae5", "#aaaaaa", ""]
            .iter()
            .map(|c| nearest_color(c))
            .collect();
        assert_eq!(names, ["yellow", "yellow", "yellow", "pink", "pink", "pink", "green", "blue", "blue", "blue", "yellow", "yellow"]);
    }

    #[test]
    fn marks_become_highlights_once() {
        let now = 1_700_000_000_000;
        let marks = vec![
            PdfMark { date: "D:20210305143000Z".into(), author: "Ann".into(), ..mark("p2/nm:a", "highlight", "  the cells   were\ncounted ", "Which marker?") },
            PdfMark { color: "#00ff00".into(), ..mark("p2/nm:b", "underline", "blinded observers", "") },
            PdfMark { author: "Bo".into(), reply_to: "p2/nm:a".into(), ..mark("p2/nm:c", "note", "", "DAPI, see methods") },
            mark("p2/nm:d", "note", "", "Check the scale bar"),
            mark("p2/nm:e", "note", "", ""),
            mark("p2/nm:f", "strikeout", "already highlighted words", ""),
            mark("p2/nm:a", "highlight", "the cells were counted", ""),
        ];
        let existing = vec![Annotation { quote: "Already highlighted — words".into(), ..mark_annotation() }];
        let out = candidates("P", &marks, &existing, &HashSet::new(), None, now);
        let got: Vec<(&str, &str, &str, &str)> = out.iter().map(|(a, m)| (m.key.as_str(), a.quote.as_str(), a.note.as_str(), a.color.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("p2/nm:a", "the cells were counted", "Which marker?\n\nBo: DAPI, see methods", "yellow"),
                ("p2/nm:b", "blinded observers", "Underline", "green"),
                ("p2/nm:d", "", "Page 3: Check the scale bar", "yellow"),
            ]
        );
        let (a, _) = &out[0];
        assert_eq!((a.kind.clone(), a.location.as_str(), a.position.as_str(), a.created), (AnnotationKind::Note, "pdf", "4200", 1_614_954_600_000));
        assert_eq!(out[1].0.kind, AnnotationKind::Note);
        let struck = candidates("P", &[mark("p2/nm:s", "strikeout", "cut at forty microns", "Thirty?")], &[], &HashSet::new(), None, now);
        assert_eq!(struck[0].0.note, "Strikeout: Thirty?");
        assert_eq!((out[2].0.location.as_str(), out[2].0.created), ("paper", now));
        // imported before: not again
        let imported: HashSet<String> = ["p2/nm:a".to_string(), "p2/nm:b".to_string()].into();
        let again = candidates("P", &marks, &existing, &imported, None, now);
        // with a reading view: placed in it where its words are (the first of two, by the words before)
        let text = "Methods. Sections were cut. Then the cells were counted twice. Results: the cells were counted once.";
        let m = PdfMark { prefix: "Results: ".into(), spans: "[[2,10,22]]".into(), ..mark("p2/nm:z", "highlight", "the cells were counted", "") };
        let placed = candidates("P", &[m], &[], &HashSet::new(), Some(text), now);
        let a = &placed[0].0;
        let at = text.find("the cells were counted once").unwrap();
        assert_eq!((a.location.as_str(), a.position.clone(), a.quote.as_str(), a.spans.as_str()), ("epub", at.to_string(), "the cells were counted", "[[2,10,22]]"));
        assert!(a.prefix.ends_with("Results: "), "{:?}", a.prefix);
        assert_eq!(again.iter().map(|(_, m)| m.key.as_str()).collect::<Vec<_>>(), vec!["p2/nm:c", "p2/nm:d"]);
    }

    #[test]
    fn words_under_the_quads() {
        // two lines of 10-point characters, 6 points apart; the mark covers "cells were" and "obser-"/"vers"
        let line = |text: &str, y: f64, x0: f64| -> Vec<(char, Option<(f64, f64)>)> {
            text.chars().enumerate().map(|(i, c)| (c, (c != ' ').then(|| (x0 + 6.0 * i as f64 + 3.0, y)))).collect()
        };
        let mut chars = line("the cells were obser-", 705.0, 0.0);
        chars.push(('\n', None));
        chars.extend(line("vers in a column", 691.0, 0.0));
        let quads = [(24.0, 700.0, 300.0, 711.0), (0.0, 686.0, 24.0, 697.0)];
        let (s, e, q) = marked_text(&chars, &quads).unwrap();
        assert_eq!((s, e, q.as_str()), (4, 26, "cells were observers"));
        assert!(marked_text(&chars, &[(500.0, 0.0, 600.0, 10.0)]).is_none());
    }

    fn mark_annotation() -> Annotation {
        Annotation {
            id: "x".into(),
            paper_id: "P".into(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: "epub".into(),
            position: "0".into(),
            quote: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            note: String::new(),
            created: 0,
            modified: 0,
            spans: String::new(),
        }
    }

    #[test]
    fn import_syncs_and_is_not_offered_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("lib").to_string_lossy().to_string();
        let cache = |d: &str| dir.path().join(format!("cache-{d}")).to_string_lossy().to_string();
        let lib = Library::open(root.clone(), cache("a"), "dev-a".into()).unwrap();
        let p = lib.add_paper(PaperMeta { title: "Cell counts".into(), ..Default::default() }, None, None, None).unwrap();
        let marks = vec![mark("p2/nm:a", "highlight", "the cells were counted", "Which marker?"), mark("p2/nm:d", "note", "", "Check the scale bar")];
        let offered = lib.pdf_marks_to_import(p.id.clone(), marks.clone());
        assert_eq!(offered.iter().map(|o| (o.key.as_str(), o.page)).collect::<Vec<_>>(), vec![("p2/nm:a", 2), ("p2/nm:d", 2)]);
        let saved = lib.import_pdf_marks(p.id.clone(), marks.clone(), vec!["p2/nm:a".into()]).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(lib.annotations(p.id.clone()).len(), 1);
        // the one not chosen is still offered; the one imported isn't, even once deleted
        lib.delete_annotation(p.id.clone(), saved[0].id.clone()).unwrap();
        let left: Vec<String> = lib.pdf_marks_to_import(p.id.clone(), marks.clone()).into_iter().map(|o| o.highlight.note).collect();
        assert_eq!(left, vec!["Page 3: Check the scale bar".to_string()]);
        // another device sees what was imported
        let other = Library::open(root, cache("b"), "dev-b".into()).unwrap();
        let im = other.imported_pdf_marks(p.id.clone());
        assert_eq!((im.len(), im[0].key.as_str(), im[0].annotation == saved[0].id), (1, "p2/nm:a", true));
        assert!(other.import_pdf_marks(p.id.clone(), marks.clone(), vec!["p2/nm:a".into()]).unwrap().is_empty());
    }
}
