//! **Check a manuscript's citations**: each citing sentence of a manuscript, the library paper
//! each of its citations means, and the passages of that paper that best match the sentence.
//!
//! Read here: LaTeX (`\cite…{keys}`, as `claims::tex_claims` reads them, the keys found by the
//! library's citation keys or the .bib's DOI and title), Markdown/Pandoc (`[@key; @other, p. 4]`,
//! narrative `@key`), Lunta's own links (`[Smith 2019](lunta://open?id=…)`, as Outline from
//! Highlights writes them), numbered citations ("[3]", "[1–4, 7]") with the manuscript's
//! reference list, author–year citations ("(Smith et al., 2019; Lee 2020)", "Smith and Lee
//! (2019)"), and in a Word file Lunta's citations (content controls tagged `margins:<ids>`) and
//! Zotero's and Mendeley's (their fields' CSL data, DOI and title).
//!
//! Nothing leaves the device: the papers are found in the library only (no Crossref), and the
//! manuscript is neither stored nor sent anywhere.
//!
//! The support level is lexical, from the best passage's word overlap with the sentence (the share
//! of its content words in the passage): *supported* (≥ 0.6, and the sentence's numbers are in
//! the passages), *unclear* (≥ 0.3), *not found in the paper* (below, or no passage shares a
//! word). It is a pointer for the reader, not a verdict.

use super::re;
use crate::claims::{self, ClaimPaper, ClaimTextSource, CiteSpan};
use crate::model::*;
use crate::placeholders::{find_placeholders, PlaceholderCite};
use crate::refcite::{fold, title_in};
use crate::docsource::{SourceQuery, SourceState};
use crate::{metadata, Library};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Latex,
    Markdown,
    Plain,
    Docx,
}

impl Format {
    pub fn key(self) -> &'static str {
        match self {
            Format::Latex => "latex",
            Format::Markdown => "markdown",
            Format::Plain => "plain",
            Format::Docx => "docx",
        }
    }
    pub fn from_key(s: &str) -> Option<Format> {
        match s.trim().to_lowercase().as_str() {
            "latex" | "tex" => Some(Format::Latex),
            "markdown" | "md" | "pandoc" | "quarto" | "qmd" | "rmd" => Some(Format::Markdown),
            "plain" | "text" | "txt" => Some(Format::Plain),
            "docx" | "word" => Some(Format::Docx),
            _ => None,
        }
    }
    /// The format a text is written in, by its look: `\cite` → LaTeX, `[@` → Markdown, else plain.
    pub fn guess(text: &str) -> Format {
        if re!(r"\\[A-Za-z]*cite[A-Za-z]*\*?\s*[\[{]").is_match(text) {
            Format::Latex
        } else if re!(r"\[[^\]\n]*@[\p{L}\p{N}_]").is_match(text) || re!(r"(?m)^#{1,6} ").is_match(text) {
            Format::Markdown
        } else {
            Format::Plain
        }
    }
}

/// What a citation names.
#[derive(Clone, Debug, PartialEq)]
pub enum CiteRef {
    /// A citation key (LaTeX, Pandoc).
    Key(String),
    /// A Lunta paper id (a lunta:// link, a Word citation made with Lunta).
    Id(String),
    /// A number in the manuscript's reference list.
    Number(u32),
    /// First author(s) and year.
    AuthorYear(PlaceholderCite),
    /// A work by its DOI and title (Zotero's or Mendeley's citation data).
    Work { doi: String, title: String },
}

impl CiteRef {
    fn cache_key(&self) -> String {
        match self {
            CiteRef::Key(k) => format!("k:{}", k.to_lowercase()),
            CiteRef::Id(i) => format!("i:{i}"),
            CiteRef::Number(n) => format!("n:{n}"),
            CiteRef::AuthorYear(c) => format!("a:{}:{}:{}", c.surnames.join(",").to_lowercase(), c.year, c.et_al),
            CiteRef::Work { doi, title } => format!("w:{}:{}", doi.to_lowercase(), title.to_lowercase()),
        }
    }
    /// As the manuscript writes it, for the answer.
    pub fn written(&self) -> String {
        match self {
            CiteRef::Key(k) => k.clone(),
            CiteRef::Id(i) => i.clone(),
            CiteRef::Number(n) => format!("[{n}]"),
            CiteRef::AuthorYear(c) => c.text.clone(),
            CiteRef::Work { doi, title } => if doi.is_empty() { title.clone() } else { doi.clone() },
        }
    }
}

/// A citation in a paragraph: [start, end) in characters.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub refs: Vec<CiteRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    /// Its first line (a Word file: its paragraph number), from 1.
    pub line: u32,
    pub text: String,
    pub cites: Vec<Span>,
}

/// An entry of the manuscript's own reference list.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub number: u32,
    pub text: String,
}

/// A sentence that cites, and what it cites.
#[derive(Clone, Debug, PartialEq)]
pub struct CitingClaim {
    pub line: u32,
    /// As written, citations included.
    pub sentence: String,
    /// The sentence before it (context).
    pub previous: String,
    /// The sentence without its citations: what is checked.
    pub claim: String,
    pub cites: Vec<CiteRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manuscript {
    pub format: Format,
    pub claims: Vec<CitingClaim>,
    pub references: Vec<Reference>,
    /// What a Word file made with Lunta keeps of its citations' papers (the add-in's store in a
    /// custom XML part): id → its snapshot and the writer's decision, for `docsource`.
    pub sources: HashMap<String, SourceQuery>,
}

// ---------------------------------------------------------------- reading the manuscript

/// A manuscript's text read as `format` (not Docx: see `parse_docx`).
pub fn parse(text: &str, format: Format) -> Manuscript {
    if format == Format::Latex {
        return parse_latex(text);
    }
    let lines: Vec<&str> = text.lines().collect();
    let refs_at = lines.iter().rposition(|l| reference_heading(l));
    let references = refs_at.map(|i| entries(&lines[i + 1..])).unwrap_or_default();
    let body = &lines[..refs_at.unwrap_or(lines.len())];
    let mut paras: Vec<Paragraph> = vec![];
    let mut cur: Option<Paragraph> = None;
    let mut fenced = false;
    let flush = |cur: &mut Option<Paragraph>, paras: &mut Vec<Paragraph>| {
        if let Some(p) = cur.take() {
            paras.push(p);
        }
    };
    for (i, raw) in body.iter().enumerate() {
        let l = raw.trim();
        if format == Format::Markdown && (l.starts_with("```") || l.starts_with("~~~")) {
            fenced = !fenced;
            flush(&mut cur, &mut paras);
            continue;
        }
        if fenced || l.is_empty() {
            flush(&mut cur, &mut paras);
            continue;
        }
        // a heading is a paragraph of its own (and cites nothing): in Markdown "# …" or a line all
        // in bold; in plain text a short line that reads as one after a paragraph's end (not a
        // hard-wrapped line of a paragraph)
        let heading = if format == Format::Markdown {
            re!(r"^#{1,6}\s").is_match(l) || re!(r"^\*\*[^*]+\*\*$").is_match(l)
        } else {
            let after_end = i == 0 || body[i - 1].trim().is_empty() || body[i - 1].trim_end().ends_with(['.', '!', '?', ':']);
            after_end && claims::heading(l)
        };
        if heading {
            flush(&mut cur, &mut paras);
            continue;
        }
        match cur.as_mut() {
            Some(p) => {
                p.text.push(' ');
                p.text.push_str(l);
            }
            None => cur = Some(Paragraph { line: i as u32 + 1, text: l.to_string(), cites: vec![] }),
        }
    }
    flush(&mut cur, &mut paras);
    for p in paras.iter_mut() {
        p.cites = find_cites(&p.text, format == Format::Markdown, &[]);
    }
    Manuscript { format, claims: claims_of(&paras), references, sources: HashMap::new() }
}

fn parse_latex(src: &str) -> Manuscript {
    let mut out: Vec<CitingClaim> = vec![];
    for c in claims::tex_claims(src) {
        let refs: Vec<CiteRef> = c.keys.iter().map(|k| CiteRef::Key(k.clone())).collect();
        if let Some(last) = out.last_mut().filter(|l| l.sentence == c.sentence && l.line.abs_diff(c.line) <= 3) {
            for r in refs {
                if !last.cites.contains(&r) {
                    last.cites.push(r);
                }
            }
            continue;
        }
        out.push(CitingClaim { line: c.line, sentence: c.sentence, previous: c.previous, claim: c.claim, cites: refs });
    }
    Manuscript { format: Format::Latex, claims: out, references: vec![], sources: HashMap::new() }
}

/// "References", "## Bibliography", "Literature Cited:" as a line of its own.
fn reference_heading(line: &str) -> bool {
    let t = line.trim().trim_start_matches('#').trim().trim_matches(|c: char| c == '*' || c == '_' || c == ':').trim();
    t.chars().count() < 40 && super::Section { title: t.to_string(), ..empty_section() }.is_reference_list()
}

fn empty_section() -> super::Section {
    super::Section { id: String::new(), title: String::new(), level: 0, lines: vec![], figures: vec![], tables: vec![], start: 0, end: 0 }
}

/// A reference list's entries, one per line ("12.", "[12]", "12)" numbers kept; else in order).
fn entries(lines: &[&str]) -> Vec<Reference> {
    let mut out: Vec<Reference> = vec![];
    for l in lines {
        let l = l.trim().trim_start_matches(['-', '*', '•']).trim();
        if l.is_empty() {
            continue;
        }
        if re!(r"^#{1,6}\s").is_match(l) {
            break; // the next section (an appendix)
        }
        if l.chars().filter(|c| c.is_alphabetic()).count() < 8 {
            continue;
        }
        let (number, text) = match re!(r"^(?:\[(\d{1,4})\]|(\d{1,4})[.)])\s*(.*)$").captures(l) {
            Some(c) => (c.get(1).or(c.get(2)).unwrap().as_str().parse().unwrap_or(0), c[3].to_string()),
            None => (out.len() as u32 + 1, l.to_string()),
        };
        out.push(Reference { number, text });
    }
    out
}

const NAME: &str = r"(?:(?:van|von|de|der|den|di|da|du|del|la|le|dos|das|ten|ter)\s+)*\p{Lu}[\p{L}'’\-]+";

/// The citations in a paragraph (`markdown`: Pandoc's too), not overlapping `taken` ones.
pub(super) fn find_cites(text: &str, markdown: bool, taken: &[Span]) -> Vec<Span> {
    let chars_at = |b: usize| text[..b].chars().count();
    let mut out: Vec<Span> = taken.to_vec();
    let add = |out: &mut Vec<Span>, a: usize, b: usize, refs: Vec<CiteRef>| {
        if refs.is_empty() || out.iter().any(|s| a < s.end && s.start < b) {
            return;
        }
        out.push(Span { start: a, end: b, refs });
    };
    // [Smith 2019](lunta://open?id=…)
    for c in re!(r"\[[^\]\n]*\]\(lunta://open\?id=([A-Za-z0-9\-]+)[^)\s]*\)").captures_iter(text) {
        let m = c.get(0).unwrap();
        add(&mut out, chars_at(m.start()), chars_at(m.end()), vec![CiteRef::Id(c[1].to_string())]);
    }
    if markdown {
        // [@key; see @other, p. 4]
        for c in re!(r"\[([^\[\]\n]*@[^\[\]\n]*)\](?:[^(]|$)").captures_iter(text) {
            let inner = c.get(1).unwrap();
            let keys: Vec<CiteRef> = re!(r"(?:^|[\s;\[\-])-?@([\p{L}\p{N}_][\p{L}\p{N}_:.#$%&+?<>~/\-]*)")
                .captures_iter(inner.as_str())
                .map(|k| CiteRef::Key(k[1].trim_end_matches(['.', ':', ',', ';', '?']).to_string()))
                .collect();
            add(&mut out, chars_at(inner.start() - 1), chars_at(inner.end() + 1), keys);
        }
        // narrative @key
        for c in re!(r"(?:^|[\s(])(@([\p{L}\p{N}_][\p{L}\p{N}_:.\-/]*[\p{L}\p{N}_]))").captures_iter(text) {
            let m = c.get(1).unwrap();
            add(&mut out, chars_at(m.start()), chars_at(m.end()), vec![CiteRef::Key(c[2].to_string())]);
        }
    }
    // [3], [1–4, 7]
    for c in re!(r"\[(\d{1,4}[a-z]?(?:\s*[,–—\-;]\s*\d{1,4}[a-z]?)*)\]").captures_iter(text) {
        let m = c.get(0).unwrap();
        add(&mut out, chars_at(m.start()), chars_at(m.end()), numbers(&c[1]).into_iter().map(CiteRef::Number).collect());
    }
    // (Smith et al., 2019; Lee 2020), [Smith 2019], {Smith 2019}
    let utf16: Vec<usize> = {
        let mut v = vec![0];
        for ch in text.chars() {
            v.push(v.last().unwrap() + ch.len_utf16());
        }
        v
    };
    let char_of = |u: u32| utf16.iter().position(|&x| x >= u as usize).unwrap_or(utf16.len() - 1);
    for p in find_placeholders(text.to_string()) {
        add(&mut out, char_of(p.start), char_of(p.end), p.cites.into_iter().map(CiteRef::AuthorYear).collect());
    }
    // Smith et al. (2019), Smith and Lee (2019)
    static NARR: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let narr = NARR.get_or_init(|| regex::Regex::new(&format!(r"({NAME})(\s+et\s+al\.?|\s+(?:and|&)\s+({NAME}))?\s+\(((?:1[89]|20)\d{{2}}[a-z]?)\)")).unwrap());
    for c in narr.captures_iter(text) {
        let m = c.get(0).unwrap();
        let mut surnames = vec![c[1].to_string()];
        if let Some(b) = c.get(3) {
            surnames.push(b.as_str().to_string());
        }
        let cite = PlaceholderCite { text: m.as_str().to_string(), surnames, et_al: c.get(2).is_some_and(|x| x.as_str().contains("et")), year: c[4].to_string(), hints: vec![], key: String::new() };
        add(&mut out, chars_at(m.start()), chars_at(m.end()), vec![CiteRef::AuthorYear(cite)]);
    }
    out.sort_by_key(|s| s.start);
    out
}

/// "3, 5–7" → [3, 5, 6, 7].
pub(super) fn numbers(s: &str) -> Vec<u32> {
    let mut out = vec![];
    for c in re!(r"(\d{1,4})[a-z]?(?:\s*[–—\-]\s*(\d{1,4})[a-z]?)?").captures_iter(s) {
        let a: u32 = c[1].parse().unwrap_or(0);
        let b: u32 = c.get(2).and_then(|x| x.as_str().parse().ok()).unwrap_or(a);
        if b >= a && b - a <= 60 {
            out.extend(a..=b);
        } else {
            out.push(a);
        }
    }
    out.retain(|&n| n > 0);
    out.dedup();
    out
}

/// The citing sentences of paragraphs: each citation's sentence (`claims::citing_sentence`),
/// the citations of one sentence together.
fn claims_of(paras: &[Paragraph]) -> Vec<CitingClaim> {
    let mut out: Vec<CitingClaim> = vec![];
    for (k, p) in paras.iter().enumerate() {
        if p.cites.is_empty() {
            continue;
        }
        let chars: Vec<char> = p.text.chars().collect();
        let u16_at = |c: usize| chars[..c.min(chars.len())].iter().map(|x| x.len_utf16() as u32).sum::<u32>();
        let before = if k > 0 { paras[k - 1].text.as_str() } else { "" };
        let mut mine: Vec<CitingClaim> = vec![];
        for (i, s) in p.cites.iter().enumerate() {
            let others: Vec<CiteSpan> = p.cites.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| CiteSpan { start: u16_at(o.start), end: u16_at(o.end) }).collect();
            let cs = claims::citing_sentence(&p.text, u16_at(s.start), u16_at(s.end), &others, before);
            if cs.sentence.is_empty() {
                continue;
            }
            match mine.iter_mut().find(|c| c.sentence == cs.sentence) {
                Some(c) => {
                    for r in &s.refs {
                        if !c.cites.contains(r) {
                            c.cites.push(r.clone());
                        }
                    }
                }
                None => mine.push(CitingClaim { line: p.line, sentence: cs.sentence, previous: cs.previous, claim: cs.claim, cites: s.refs.clone() }),
            }
        }
        out.extend(mine);
    }
    out
}

// ---------------------------------------------------------------- Word

fn xml_unescape(s: &str) -> String {
    let s = re!(r"&#(x[0-9a-fA-F]+|\d+);").replace_all(s, |c: &regex::Captures| {
        let v = &c[1];
        let n = if let Some(h) = v.strip_prefix('x') { u32::from_str_radix(h, 16).ok() } else { v.parse().ok() };
        n.and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default()
    });
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The works a Zotero or Mendeley field cites: its CSL JSON's items, DOI and title.
fn field_works(instr: &str) -> Vec<CiteRef> {
    let Some(at) = instr.find('{') else { return vec![] };
    let Some(end) = instr.rfind('}') else { return vec![] };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&instr[at..=end]) else { return vec![] };
    v.get("citationItems")
        .and_then(|i| i.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|it| {
                    let d = it.get("itemData")?;
                    let s = |k: &str| d.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let (doi, title) = (s("DOI"), s("title"));
                    (!doi.is_empty() || !title.is_empty()).then_some(CiteRef::Work { doi, title })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A Word file's paragraphs, its citations made with Lunta (content controls tagged
/// `margins:<id>,<id>`) and with Zotero or Mendeley (fields with CSL data) marked, and the other
/// citations typed in its text found as in plain text.
pub fn parse_docx(data: &[u8]) -> Result<Manuscript> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| CoreError::Invalid(format!("not a Word file: {e}")))?;
    let mut xml = String::new();
    {
        let mut f = zip.by_name("word/document.xml").map_err(|_| CoreError::Invalid("not a Word file (no word/document.xml)".into()))?;
        std::io::Read::read_to_string(&mut f, &mut xml).map_err(|e| CoreError::Io(e.to_string()))?;
    }
    struct Field {
        instr: String,
        result: Option<usize>,
        para: usize,
    }
    let mut paras: Vec<Paragraph> = vec![];
    let mut text = String::new();
    let mut len = 0usize;
    let mut cites: Vec<Span> = vec![];
    let mut sdts: Vec<(Option<String>, usize, usize)> = vec![]; // (tag, start, paragraph)
    let mut fields: Vec<Field> = vec![];
    let mut in_instr_simple: Option<(String, usize)> = None;
    let tok = re!(r#"(?s)<w:p\b[^>]*/>|<w:p\b[^>]*>|</w:p>|<w:t\b[^>]*/>|<w:t\b[^>]*>(.*?)</w:t>|<w:tab\b[^>]*/>|<w:br\b[^>]*/>|<w:sdt\b[^>]*>|</w:sdt>|<w:tag\b[^>]*w:val="([^"]*)"[^>]*/>|<w:fldChar\b[^>]*w:fldCharType="(\w+)"[^>]*/?>|<w:instrText\b[^>]*>(.*?)</w:instrText>|<w:fldSimple\b[^>]*w:instr="([^"]*)"[^>]*>|</w:fldSimple>|<w:del\b.*?</w:del>"#);
    let end_para = |paras: &mut Vec<Paragraph>, text: &mut String, len: &mut usize, cites: &mut Vec<Span>| {
        let t = std::mem::take(text);
        paras.push(Paragraph { line: paras.len() as u32 + 1, text: t, cites: std::mem::take(cites) });
        *len = 0;
    };
    for m in tok.captures_iter(&xml) {
        let whole = m.get(0).unwrap().as_str();
        if whole.starts_with("<w:del") {
            continue; // deleted text (tracked changes)
        }
        if let Some(t) = m.get(1) {
            let t = xml_unescape(t.as_str());
            len += t.chars().count();
            text.push_str(&t);
        } else if whole.starts_with("<w:tab") || whole.starts_with("<w:br") {
            text.push(' ');
            len += 1;
        } else if whole.starts_with("</w:p>") || (whole.starts_with("<w:p") && whole.ends_with("/>")) {
            end_para(&mut paras, &mut text, &mut len, &mut cites);
        } else if whole.starts_with("<w:sdt") {
            sdts.push((None, len, paras.len()));
        } else if whole == "</w:sdt>" {
            if let Some((Some(tag), start, para)) = sdts.pop() {
                if let Some(ids) = tag.strip_prefix("margins:") {
                    let ids: Vec<CiteRef> = ids.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| CiteRef::Id(s.to_string())).collect();
                    if para == paras.len() && len > start {
                        cites.push(Span { start, end: len, refs: ids });
                    }
                }
            }
        } else if let Some(v) = m.get(2) {
            if let Some(top) = sdts.last_mut().filter(|s| s.0.is_none()) {
                top.0 = Some(xml_unescape(v.as_str()));
            }
        } else if let Some(kind) = m.get(3) {
            match kind.as_str() {
                "begin" => fields.push(Field { instr: String::new(), result: None, para: paras.len() }),
                "separate" => {
                    if let Some(f) = fields.last_mut() {
                        f.result = Some(len);
                    }
                }
                _ => {
                    if let Some(f) = fields.pop() {
                        let works = field_works(&xml_unescape(&f.instr));
                        if let Some(start) = f.result.filter(|&s| f.para == paras.len() && len > s && !works.is_empty()) {
                            cites.push(Span { start, end: len, refs: works });
                        }
                    }
                }
            }
        } else if let Some(t) = m.get(4) {
            if let Some(f) = fields.last_mut() {
                f.instr.push_str(t.as_str());
            }
        } else if let Some(instr) = m.get(5) {
            in_instr_simple = Some((xml_unescape(instr.as_str()), len));
        } else if whole == "</w:fldSimple>" {
            if let Some((instr, start)) = in_instr_simple.take() {
                let works = field_works(&instr);
                if len > start && !works.is_empty() {
                    cites.push(Span { start, end: len, refs: works });
                }
            }
        }
    }
    if !text.is_empty() {
        end_para(&mut paras, &mut text, &mut len, &mut cites);
    }
    // the reference list: the paragraphs after its heading
    let refs_at = paras.iter().rposition(|p| reference_heading(&p.text));
    let references = refs_at.map(|i| entries(&paras[i + 1..].iter().map(|p| p.text.as_str()).collect::<Vec<_>>())).unwrap_or_default();
    paras.truncate(refs_at.unwrap_or(paras.len()));
    paras.retain(|p| !p.text.trim().is_empty());
    for p in paras.iter_mut() {
        let taken = std::mem::take(&mut p.cites);
        p.cites = if claims::heading(p.text.trim()) && taken.is_empty() { vec![] } else { find_cites(&p.text, false, &taken) };
    }
    Ok(Manuscript { format: Format::Docx, claims: claims_of(&paras), references, sources: word_sources(&mut zip) })
}

/// The Word add-in's store (apple/citations/word/app.js `saveState`: JSON in a custom XML part in
/// its namespace; the newest if an interrupted save left two): each paper's snapshot (`papers[id].m`)
/// and the writer's decision (`links[id].decision`).
fn word_sources<R: std::io::Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> HashMap<String, SourceQuery> {
    const NS: &str = "https://lunta.app/ns/word-citations/1";
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).filter(|n| n.starts_with("customXml/") && n.ends_with(".xml") && !n.contains("itemProps") && !n.contains("_rels")).collect();
    let mut best: Option<serde_json::Value> = None;
    for n in names {
        let mut xml = String::new();
        let Ok(mut f) = zip.by_name(&n) else { continue };
        if std::io::Read::read_to_string(&mut f, &mut xml).is_err() || !xml.contains(NS) {
            continue;
        }
        let inner = re!(r"(?s)<lunta\b[^>]*>(.*)</lunta>").captures(&xml).map(|c| xml_unescape(&c[1])).unwrap_or_default();
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&inner) else { continue };
        let saved = |v: &serde_json::Value| v.get("saved").and_then(|x| x.as_f64()).unwrap_or(0.0);
        if best.as_ref().is_none_or(|b| saved(&v) > saved(b)) {
            best = Some(v);
        }
    }
    let Some(v) = best else { return HashMap::new() };
    let mut out = HashMap::new();
    for (id, rec) in v.get("papers").and_then(|p| p.as_object()).into_iter().flatten() {
        let snapshot = rec.get("m").and_then(|m| m.as_object()).and_then(crate::docsource::meta_from_json);
        let decision = v.pointer(&format!("/links/{}/decision", id.replace('~', "~0").replace('/', "~1"))).and_then(|d| d.as_str()).unwrap_or("").to_string();
        out.insert(id.clone(), SourceQuery { doc_id: id.clone(), snapshot, decision });
    }
    out
}

// ---------------------------------------------------------------- the library's papers

/// Finds the library's paper a reference-list entry names: by its DOI, else by its title with
/// the first author's family name and the year in the entry too.
pub struct ReferenceMatcher<'a> {
    lib: &'a Library,
    papers: Vec<(Paper, String, String)>, // (paper, first author's family name folded, year)
}

impl<'a> ReferenceMatcher<'a> {
    pub fn new(lib: &'a Library) -> Self {
        let papers = lib
            .full_papers(PaperFilter::default(), SortKey::Added)
            .into_iter()
            .filter(|p| p.meta.title.split_whitespace().count() >= 2)
            .map(|p| {
                let fam = p.meta.authors.first().map(|a| fold(&crate::export::split_name(a).0)).unwrap_or_default();
                let y = p.meta.year();
                (p, fam, y)
            })
            .collect();
        ReferenceMatcher { lib, papers }
    }

    /// (paper id, how it was matched)
    pub fn find(&self, entry: &str) -> Option<(String, &'static str)> {
        if let Some(d) = metadata::doi_in(entry) {
            if let Some(p) = self.lib.find_by_doi(d) {
                return Some((p.id, "DOI"));
            }
        }
        let low = fold(entry);
        self.papers
            .iter()
            .filter(|(p, fam, y)| (fam.is_empty() || low.contains(fam.as_str())) && (y.is_empty() || entry.contains(y.as_str())) && title_in(entry, &p.meta.title))
            .max_by_key(|(p, _, _)| p.meta.title.len())
            .map(|(p, _, _)| (p.id.clone(), "title, first author and year"))
    }
}

/// What a citation was resolved to.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub cited_as: String,
    pub paper_id: Option<String>,
    /// How ("citation key", "reference 3: DOI", "author and year", …), or why not.
    pub how: String,
    /// Other library papers it may mean (an author and year more than one paper fits).
    pub candidates: Vec<String>,
}

/// How well the cited paper's best passages match the sentence (see the module's notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unclear,
    NotFound,
    /// The paper has no text here (neither full text nor abstract).
    NoText,
    /// The citation wasn't resolved to a library paper.
    NotResolved,
    /// Library papers may be it (candidates), but none is certain: no verdict.
    Unconfirmed,
}

impl Support {
    pub fn key(self) -> &'static str {
        match self {
            Support::Supported => "supported",
            Support::Unclear => "unclear",
            Support::NotFound => "not_found_in_paper",
            Support::NoText => "no_text",
            Support::NotResolved => "not_in_library",
            Support::Unconfirmed => "unconfirmed",
        }
    }
}

/// One cited work of a sentence, checked.
#[derive(Clone, Debug, PartialEq)]
pub struct CitedCheck {
    pub resolved: Resolved,
    pub paper: Option<ClaimPaper>,
    pub support: Support,
    /// Why the level is what it is.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClaimCheck {
    pub claim: CitingClaim,
    pub cited: Vec<CitedCheck>,
}

/// The sentence's numbers ("42%", "3.5", "120"; not single digits) that none of the passages has.
fn numbers_missing(claim: &str, passages: &[claims::ClaimPassage]) -> Vec<String> {
    let all: String = passages.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
    re!(r"\d+(?:[.,]\d+)?")
        .find_iter(claim)
        .map(|m| m.as_str().to_string())
        .filter(|n| n.chars().count() >= 2)
        .filter(|n| !re!(r"\d+(?:[.,]\d+)?").find_iter(&all).any(|m| m.as_str() == n || m.as_str().replace(',', ".") == n.replace(',', ".")))
        .collect()
}

pub fn support_of(p: &ClaimPaper, claim: &str) -> (Support, String) {
    match p.source {
        ClaimTextSource::Missing => return (Support::NotResolved, "not in the library".into()),
        ClaimTextSource::None => return (Support::NoText, "the paper has no full text or abstract here".into()),
        _ => {}
    }
    let only_abstract = if p.source == ClaimTextSource::Abstract { " (only the abstract was searched: the paper may say more)" } else { "" };
    let Some(top) = p.passages.first() else {
        return (Support::NotFound, format!("no passage shares the sentence's content words{only_abstract}"));
    };
    if top.score >= 0.6 {
        let missing = numbers_missing(claim, &p.passages);
        if !missing.is_empty() {
            return (Support::Unclear, format!("the best passage has {:.0}% of the sentence's content words, but not its number(s) {}{only_abstract}", top.score * 100.0, missing.join(", ")));
        }
        return (Support::Supported, format!("the best passage has {:.0}% of the sentence's content words{only_abstract}", top.score * 100.0));
    }
    if top.score >= 0.3 {
        return (Support::Unclear, format!("the best passage has only {:.0}% of the sentence's content words{only_abstract}", top.score * 100.0));
    }
    (Support::NotFound, format!("the best passage has {:.0}% of the sentence's content words{only_abstract}", top.score * 100.0))
}

/// A citation Lunta found candidates for without being sure (a title alone, identifiers that
/// disagree, another version of the paper cited): candidates, not a paper to check.
fn unconfirmed(cited_as: &str, s: &crate::docsource::DocumentSource) -> Resolved {
    let how = match (s.state, s.how.as_str()) {
        (SourceState::VersionChanged, _) => "the document cites another version of this paper (a preprint since published, or switched in the library): version may have changed; see candidates",
        (SourceState::IdentityChanged, _) => "the library's paper under this id has other identifiers than the document's copy (its record was edited): see candidates",
        (SourceState::FromDocument, _) => "the writer kept the document's copy, another version than the library's: see candidates",
        (_, "title") => "found by its title only, not by an identifier: see candidates",
        _ => "its identifiers point to more than one paper in the library: see candidates",
    };
    Resolved { cited_as: cited_as.to_string(), paper_id: None, how: how.into(), candidates: s.candidates.clone() }
}

/// Resolves a manuscript's citations to library papers (once each).
pub struct Resolver<'a> {
    lib: &'a Library,
    bib: String,
    references: Vec<Reference>,
    sources: HashMap<String, SourceQuery>,
    matcher: Option<ReferenceMatcher<'a>>,
    done: HashMap<String, Resolved>,
}

impl<'a> Resolver<'a> {
    pub fn new(lib: &'a Library, m: &Manuscript, bib: &str) -> Self {
        Resolver { lib, bib: bib.to_string(), references: m.references.clone(), sources: m.sources.clone(), matcher: None, done: HashMap::new() }
    }

    fn matcher(&mut self) -> &ReferenceMatcher<'a> {
        if self.matcher.is_none() {
            self.matcher = Some(ReferenceMatcher::new(self.lib));
        }
        self.matcher.as_ref().unwrap()
    }

    pub fn resolve(&mut self, r: &CiteRef) -> Resolved {
        let key = r.cache_key();
        if let Some(x) = self.done.get(&key) {
            return x.clone();
        }
        let x = self.resolve_new(r);
        self.done.insert(key, x.clone());
        x
    }

    fn resolve_new(&mut self, r: &CiteRef) -> Resolved {
        let cited_as = r.written();
        let found = |id: String, how: &str| Resolved { cited_as: cited_as.clone(), paper_id: Some(id), how: how.to_string(), candidates: vec![] };
        let missing = |how: String| Resolved { cited_as: cited_as.clone(), paper_id: None, how, candidates: vec![] };
        match r {
            CiteRef::Key(k) => match self.lib.papers_for_keys(std::slice::from_ref(k), &self.bib).into_iter().next().filter(|i| !i.is_empty()) {
                Some(id) => found(id, "citation key"),
                None => missing(if self.bib.trim().is_empty() {
                    "no paper in the library has this citation key (pass the .bib to find it by DOI or title)".into()
                } else {
                    "no paper in the library has this citation key, and its .bib entry's DOI and title aren't in the library".into()
                }),
            },
            CiteRef::Id(id) => {
                // with the document's snapshot when the Word file has one: the library's paper under
                // this id may be another version now (crate::docsource)
                let q = self.sources.get(id).cloned().unwrap_or_else(|| SourceQuery { doc_id: id.clone(), ..Default::default() });
                let s = self.lib.resolve_document_source(q.doc_id, q.snapshot, q.decision);
                match (s.state, s.library_id()) {
                    (_, Some(t)) => found(t.to_string(), if s.how == "id" || s.how == "switched" { "Lunta citation" } else { "Lunta citation (found again by its identifiers)" }),
                    (SourceState::Missing, _) | (SourceState::FromDocument, _) if s.candidates.is_empty() => {
                        missing("a Lunta citation of a paper that isn't in this library".into())
                    }
                    _ => unconfirmed(&cited_as, &s),
                }
            }
            CiteRef::Work { doi, title } => {
                let s = self.lib.resolve_document_source(String::new(), Some(PaperMeta { doi: doi.clone(), title: title.clone(), ..Default::default() }), String::new());
                match (s.state, s.library_id()) {
                    (_, Some(t)) => found(t.to_string(), "citation data: DOI"),
                    (SourceState::FromDocument, _) | (SourceState::Missing, _) => missing("the cited work (Zotero or Mendeley citation) isn't in the library".into()),
                    _ => unconfirmed(&cited_as, &s),
                }
            }
            CiteRef::Number(n) => {
                let Some(entry) = self.references.iter().find(|e| e.number == *n).map(|e| e.text.clone()) else {
                    return missing(if self.references.is_empty() {
                        "a numbered citation, but the manuscript has no reference list (a \"References\" heading and its entries) to look it up in".into()
                    } else {
                        format!("no entry {n} in the manuscript's reference list")
                    });
                };
                match self.matcher().find(&entry) {
                    Some((id, how)) => found(id, &format!("reference {n}: {how}")),
                    None => missing(format!("reference {n} isn't in the library: {entry}")),
                }
            }
            CiteRef::AuthorYear(c) => {
                // the manuscript's own reference list first: the entry by this first author and year
                let fam = fold(c.surnames.first().map(|s| s.as_str()).unwrap_or(""));
                let entry = self
                    .references
                    .iter()
                    .find(|e| {
                        let t = fold(e.text.trim());
                        !fam.is_empty() && t.starts_with(&fam) && e.text.contains(&c.year)
                    })
                    .map(|e| e.text.clone());
                if let Some(entry) = entry {
                    if let Some((id, how)) = self.matcher().find(&entry) {
                        return found(id, &format!("reference list entry: {how}"));
                    }
                }
                let s = self.lib.suggest_citation(c.clone(), false);
                let ids: Vec<String> = s.candidates.iter().filter(|k| !k.paper_id.is_empty()).map(|k| k.paper_id.clone()).collect();
                if s.exact && !ids.is_empty() {
                    return found(ids[0].clone(), "author and year (the only such paper in the library)");
                }
                let strong: Vec<&crate::placeholders::CitationCandidate> = s.candidates.iter().filter(|k| !k.paper_id.is_empty() && k.confidence >= 0.5).collect();
                if strong.len() == 1 {
                    return found(strong[0].paper_id.clone(), "author and year (best match in the library)");
                }
                Resolved {
                    cited_as: cited_as.clone(),
                    paper_id: None,
                    how: if ids.is_empty() { "no paper in the library by this author and year".into() } else { format!("{} papers in the library may be this one: see candidates", ids.len().min(5)) },
                    candidates: ids.into_iter().take(5).collect(),
                }
            }
        }
    }
}

impl Library {
    /// The citing sentences given, each cited work resolved and its best passages for the
    /// sentence (`top` each), with a support level. Local only.
    pub fn check_manuscript_claims(&self, resolver: &mut Resolver, claims: &[CitingClaim], top: usize) -> Vec<ClaimCheck> {
        let mut out = vec![];
        for c in claims {
            let mut seen: Vec<String> = vec![];
            let mut cited = vec![];
            for r in c.cites.iter().map(|r| resolver.resolve(r)) {
                let Some(id) = r.paper_id.clone() else {
                    let why = r.how.clone();
                    let support = if r.candidates.is_empty() { Support::NotResolved } else { Support::Unconfirmed };
                    cited.push(CitedCheck { resolved: r, paper: None, support, why });
                    continue;
                };
                // a paper cited twice in the sentence is checked once
                if seen.contains(&id) {
                    continue;
                }
                seen.push(id.clone());
                let mut p = self.claim_papers(c.claim.clone(), c.previous.clone(), vec![id]).remove(0);
                let (support, why) = support_of(&p, &c.claim);
                p.passages.truncate(top);
                p.prompt = None;
                cited.push(CitedCheck { resolved: r, paper: Some(p), support, why });
            }
            out.push(ClaimCheck { claim: c.clone(), cited });
        }
        out
    }
}
