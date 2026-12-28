//! Highlights made by quoting: finds a quoted passage in a paper's reading view and anchors it
//! the way the reader does (apple/Shared/Highlights.swift, Android's Reader.kt share the format):
//! `location` "epub", `position` the passage's start as a UTF-16 offset into the text of the
//! combined reading view's <body> (all its text nodes, as the page's DOM has them), and `quote`,
//! `prefix`, `suffix` exactly as that text has them, so the reader finds them with indexOf.
//! Papers with no reading view are anchored in their full text with `location` "pdf"; the PDF
//! view finds a highlight by its quote alone.
//!
//! Also: filtering highlights across the library (`find_annotations`).

use crate::model::*;

/// Text of the <body> of an XHTML document: every text node in document order (script and style
/// left out), entities decoded — what the reader's `textNodes()` concatenates.
pub fn dom_text(xhtml: &str) -> String {
    dom_walk(xhtml, false).text
}

/// [`dom_text`]'s text with what tracing a citation needs from the same walk (`dom_walk` with
/// `collect`): where blocks start and end, the in-page links and their targets, and the entries
/// of the reference list those links can point to. All offsets are bytes of `text`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DomText {
    pub text: String,
    /// Where block elements (p, li, headings, table cells, …, and `<br>`) open and close, sorted.
    pub blocks: Vec<usize>,
    /// `<a href="…#id">` links in document order: their text's range and the decoded id.
    pub links: Vec<DomLink>,
    /// The reference list's entries, in document order.
    pub refs: Vec<DomRef>,
    /// Element id → index in `refs`, for the ids that are (or are inside) a reference entry.
    pub ref_ids: std::collections::HashMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DomLink {
    pub start: usize,
    pub end: usize,
    pub target: String,
}

/// An entry of a reference list: its text's range, and its place in its list (from 0).
#[derive(Debug, Clone, PartialEq)]
pub struct DomRef {
    pub start: usize,
    pub end: usize,
    pub ordinal: usize,
}

/// An open element while walking (only with `collect`).
struct Open {
    name: String,
    node: usize,
    start: usize,
    href: Option<String>,
    lis: usize,
}

/// An element with an id, and what the reader's `refTarget` (CitationPopover.swift) asks of it.
struct IdTarget {
    id: String,
    node: usize,
    li: Option<usize>,
    excluded: bool,
    in_list: bool,
    section: Option<usize>,
}

const BLOCKS: &[&str] = &[
    "p", "div", "li", "h1", "h2", "h3", "h4", "h5", "h6", "figcaption", "td", "th", "tr", "caption", "blockquote", "pre", "dt", "dd", "section", "figure",
    "table", "ol", "ul", "aside", "br", "header", "footer", "article", "nav", "dl", "hr",
];
const VOID: &[&str] = &["br", "img", "hr", "meta", "link", "input", "wbr", "col", "area", "base", "source", "embed", "param", "track"];

/// An attribute's value in a start tag (entities decoded), if it has it.
fn attr(tag: &str, name: &str) -> Option<String> {
    let b = tag.as_bytes();
    let mut i = 1;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' {
            return None;
        }
        let ns = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' && b[i] != b'/' {
            i += 1;
        }
        let key = &tag[ns..i];
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                i = vs;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                decode_into(&tag[vs..i.min(tag.len())], &mut value);
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                decode_into(&tag[vs..i], &mut value);
            }
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(value);
        }
    }
}

/// `decodeURIComponent`, forgiving: %XX sequences that make UTF-8, the rest as written.
fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Whether an element (its name and classes, id) is one of the reader's reference lists:
/// `ol.refs, ol.references, ul.references, .ref-list, .references, .bibliography, #references,
/// .ltx_bibliography, .ltx_biblist`.
fn is_ref_list(name: &str, class: &str, id: &str) -> bool {
    let has = |c: &str| class.split_whitespace().any(|x| x == c);
    (name == "ol" && has("refs"))
        || ((name == "ol" || name == "ul") && has("references"))
        || ["ref-list", "references", "bibliography", "ltx_bibliography", "ltx_biblist"].iter().any(|c| has(c))
        || id == "references"
}

/// A section heading that names a reference list (the reader's rule).
fn names_references(heading: &str) -> bool {
    let h = heading.trim().to_lowercase();
    ["references and notes", "references", "bibliography", "literature cited", "works cited"].iter().any(|w| {
        h.strip_prefix(w).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    })
}

/// The walk behind [`dom_text`]; with `collect`, also blocks, links and reference entries.
pub fn dom_walk(xhtml: &str, collect: bool) -> DomText {
    let start = match xhtml.find("<body") {
        Some(i) => xhtml[i..].find('>').map(|j| i + j + 1).unwrap_or(xhtml.len()),
        None => 0,
    };
    let end = xhtml.rfind("</body>").filter(|e| *e >= start).unwrap_or(xhtml.len());
    let s = &xhtml[start..end];
    let mut out = String::with_capacity(s.len() / 2);
    // with `collect`
    let mut d = DomText::default();
    let mut stack: Vec<Open> = vec![];
    let mut nodes = 0usize;
    let mut ranges: std::collections::HashMap<usize, (usize, usize)> = Default::default();
    let mut ordinals: std::collections::HashMap<usize, usize> = Default::default();
    let mut list_nodes: std::collections::HashSet<usize> = Default::default();
    let mut excluded_nodes: std::collections::HashSet<usize> = Default::default();
    let mut section_of: std::collections::HashMap<usize, usize> = Default::default(); // section node → its number
    let mut headings: Vec<Option<String>> = vec![];
    let mut targets: Vec<IdTarget> = vec![];
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if !rest.starts_with('<') {
            let next = rest.find('<').unwrap_or(rest.len());
            decode_into(&rest[..next], &mut out);
            i += next;
            continue;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            i += 4 + r.find("-->").map(|k| k + 3).unwrap_or(r.len());
        } else if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let k = r.find("]]>").unwrap_or(r.len());
            out.push_str(&r[..k]);
            i += 9 + (k + 3).min(r.len());
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            i += rest.find('>').map(|k| k + 1).unwrap_or(rest.len());
        } else {
            // a tag: find its end, minding quoted attribute values
            let bytes = rest.as_bytes();
            let mut k = 1;
            let mut q: Option<u8> = None;
            while k < bytes.len() {
                let b = bytes[k];
                match q {
                    Some(c) if b == c => q = None,
                    Some(_) => {}
                    None if b == b'"' || b == b'\'' => q = Some(b),
                    None if b == b'>' => break,
                    None => {}
                }
                k += 1;
            }
            let tag = &rest[..(k + 1).min(rest.len())];
            i += tag.len();
            let name: String = tag[1..].chars().take_while(|c| c.is_alphanumeric() || *c == ':' || *c == '-').collect::<String>().to_lowercase();
            if (name == "script" || name == "style") && !tag.ends_with("/>") {
                let close = format!("</{name}");
                let r = &s[i..];
                let at = r.to_lowercase().find(&close).unwrap_or(r.len());
                i += at;
                i += s[i..].find('>').map(|k| k + 1).unwrap_or(s.len() - i);
                continue;
            }
            if !collect {
                continue;
            }
            let pos = out.len();
            if let Some(closing) = tag.strip_prefix("</") {
                let cname: String = closing.chars().take_while(|c| c.is_alphanumeric() || *c == ':' || *c == '-').collect::<String>().to_lowercase();
                if BLOCKS.contains(&cname.as_str()) {
                    d.blocks.push(pos);
                }
                if let Some(at) = stack.iter().rposition(|o| o.name == cname) {
                    while stack.len() > at {
                        let o = stack.pop().unwrap();
                        ranges.insert(o.node, (o.start, pos));
                        if let Some(t) = o.href {
                            d.links.push(DomLink { start: o.start, end: pos, target: t });
                        }
                        if matches!(o.name.as_str(), "h1" | "h2" | "h3") {
                            if let Some(sec) = stack.iter().rev().find(|x| x.name == "section").and_then(|x| section_of.get(&x.node)) {
                                if headings[*sec].is_none() {
                                    headings[*sec] = Some(out[o.start..pos].to_string());
                                }
                            }
                        }
                    }
                }
                continue;
            }
            if name.is_empty() {
                continue;
            }
            if BLOCKS.contains(&name.as_str()) {
                d.blocks.push(pos);
            }
            let node = nodes;
            nodes += 1;
            let class = attr(tag, "class").unwrap_or_default();
            let id = attr(tag, "id").unwrap_or_default();
            if is_ref_list(&name, &class, &id) {
                list_nodes.insert(node);
            }
            if matches!(name.as_str(), "figure" | "table" | "h1" | "h2" | "h3" | "h4") || class.split_whitespace().any(|c| c == "table-wrap") {
                excluded_nodes.insert(node);
            }
            if name == "section" {
                section_of.insert(node, headings.len());
                headings.push(None);
            }
            if name == "li" {
                if let Some(parent) = stack.last_mut() {
                    ordinals.insert(node, parent.lis);
                    parent.lis += 1;
                }
            }
            let void = VOID.contains(&name.as_str()) || tag.ends_with("/>");
            if !id.is_empty() {
                let chain = || stack.iter().map(|o| o.node).chain(std::iter::once(node));
                let li = if name == "li" { Some(node) } else { stack.iter().rev().find(|o| o.name == "li").map(|o| o.node) };
                let section = if name == "section" { section_of.get(&node).copied() } else { stack.iter().rev().find(|o| o.name == "section").and_then(|o| section_of.get(&o.node).copied()) };
                targets.push(IdTarget {
                    id: id.clone(),
                    node,
                    li,
                    excluded: chain().any(|n| excluded_nodes.contains(&n)),
                    in_list: chain().any(|n| list_nodes.contains(&n)),
                    section,
                });
            }
            if void {
                ranges.insert(node, (pos, pos));
                continue;
            }
            let href = if name == "a" {
                attr(tag, "href").and_then(|h| h.split_once('#').map(|(_, f)| percent_decode(f))).filter(|f| !f.is_empty())
            } else {
                None
            };
            stack.push(Open { name, node, start: pos, href, lis: 0 });
        }
    }
    if collect {
        let pos = out.len();
        while let Some(o) = stack.pop() {
            ranges.insert(o.node, (o.start, pos));
            if let Some(t) = o.href {
                d.links.push(DomLink { start: o.start, end: pos, target: t });
            }
        }
        d.links.sort_by_key(|l| (l.start, l.end));
        d.blocks.sort_unstable();
        d.blocks.dedup();
        // the reference entries the ids are in (the reader's `refTarget`)
        let mut entry_of: std::collections::HashMap<usize, usize> = Default::default();
        let mut found: Vec<(usize, String)> = vec![];
        for t in &targets {
            let named = t.section.and_then(|s| headings[s].as_deref()).is_some_and(names_references);
            if t.excluded || !(t.in_list || named) {
                continue;
            }
            found.push((t.li.unwrap_or(t.node), t.id.clone()));
        }
        let mut entries: Vec<usize> = found.iter().map(|(n, _)| *n).collect();
        entries.sort_by_key(|n| ranges.get(n).map(|r| r.0).unwrap_or(0));
        entries.dedup();
        for n in entries {
            let (a, b) = ranges.get(&n).copied().unwrap_or((0, 0));
            entry_of.insert(n, d.refs.len());
            d.refs.push(DomRef { start: a, end: b, ordinal: ordinals.get(&n).copied().unwrap_or(0) });
        }
        for (n, id) in found {
            d.ref_ids.entry(id).or_insert(entry_of[&n]);
        }
    }
    d.text = out;
    d
}

pub(crate) fn decode_into(s: &str, out: &mut String) {
    let mut rest = s;
    while let Some(a) = rest.find('&') {
        out.push_str(&rest[..a]);
        let r = &rest[a..];
        let end = r[1..].find(|c: char| c == ';' || c == '&' || c == '<' || c.is_whitespace()).map(|k| k + 1);
        if let Some(e) = end.filter(|e| r.as_bytes().get(*e) == Some(&b';') && *e <= 12) {
            let name = &r[1..e];
            let ch = if let Some(n) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(n, 16).ok().and_then(char::from_u32)
            } else if let Some(n) = name.strip_prefix('#') {
                n.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                named_entity(name)
            };
            if let Some(c) = ch {
                out.push(c);
                rest = &r[e + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &r[1..];
    }
    out.push_str(rest);
}

fn named_entity(n: &str) -> Option<char> {
    Some(match n {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "thinsp" => '\u{2009}',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "ndash" => '–',
        "mdash" => '—',
        "minus" => '−',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "times" => '×',
        "plusmn" => '±',
        "deg" => '°',
        "micro" => 'µ',
        "middot" => '·',
        "le" => '≤',
        "ge" => '≥',
        "shy" => '\u{ad}',
        "zwsp" => '\u{200b}',
        _ => return None,
    })
}

/// Folded text for matching, with each folded char's byte range in the original.
struct Folded {
    chars: Vec<char>,
    map: Vec<(usize, usize)>,
}

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

/// `dense`: whitespace left out entirely; otherwise runs of whitespace become one space.
/// Case, curly quotes, dashes, µ and ligatures are folded; soft hyphens and zero-width spaces dropped.
fn fold(s: &str, dense: bool) -> Folded {
    let mut f = Folded { chars: Vec::with_capacity(s.len()), map: Vec::with_capacity(s.len()) };
    for (i, c) in s.char_indices() {
        let r = (i, i + c.len_utf8());
        if c == '\u{ad}' || c == '\u{200b}' || c == '\u{200c}' || c == '\u{200d}' || c == '\u{feff}' {
            continue;
        }
        if is_space(c) {
            if !dense && f.chars.last() != Some(&' ') {
                f.chars.push(' ');
                f.map.push(r);
            }
            continue;
        }
        let push = |f: &mut Folded, x: char| {
            f.chars.push(x);
            f.map.push(r);
        };
        match c {
            '‘' | '’' | '‚' | '′' | '`' => push(&mut f, '\''),
            '“' | '”' | '„' | '″' => push(&mut f, '"'),
            '\u{2010}'..='\u{2015}' | '−' => push(&mut f, '-'),
            'µ' => push(&mut f, 'μ'),
            'ﬀ' => "ff".chars().for_each(|x| push(&mut f, x)),
            'ﬁ' => "fi".chars().for_each(|x| push(&mut f, x)),
            'ﬂ' => "fl".chars().for_each(|x| push(&mut f, x)),
            'ﬃ' => "ffi".chars().for_each(|x| push(&mut f, x)),
            'ﬄ' => "ffl".chars().for_each(|x| push(&mut f, x)),
            _ => c.to_lowercase().for_each(|x| push(&mut f, x)),
        }
    }
    f
}

fn trim_spaces(v: &[char]) -> &[char] {
    let a = v.iter().position(|c| *c != ' ').unwrap_or(v.len());
    let b = v.iter().rposition(|c| *c != ' ').map(|b| b + 1).unwrap_or(a);
    &v[a..b.max(a)]
}

fn find_all(hay: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return vec![];
    }
    let first = needle[0];
    (0..=hay.len() - needle.len()).filter(|&i| hay[i] == first && hay[i..i + needle.len()] == *needle).collect()
}

/// Whether the reader would find a highlight's `quote` in `text` (the text of a reading view, as
/// [`dom_text`] gives it): exactly, ignoring runs of whitespace, or "dense" (case, dashes and µ
/// folded; whitespace and quote marks left out), finally by its start and end close together —
/// the reader's `locate` (apple/Shared/Highlights.swift), as Paper2EpubKit's `HighlightLocator`
/// ports it. Used before a reading view is replaced: every highlight must still be found.
pub fn would_find(text: &str, quote: &str) -> bool {
    if quote.trim().is_empty() {
        return false;
    }
    if text.contains(quote) {
        return true;
    }
    // whitespace may differ between devices: match ignoring it
    fn flat(s: &str) -> Vec<u16> {
        let mut out: Vec<u16> = Vec::with_capacity(s.len());
        for c in s.encode_utf16() {
            if js_space(c) {
                if out.last() == Some(&0x20) {
                    continue;
                }
                out.push(0x20);
            } else {
                out.push(c);
            }
        }
        out
    }
    let mut q = flat(quote);
    while q.first() == Some(&0x20) {
        q.remove(0);
    }
    while q.last() == Some(&0x20) {
        q.pop();
    }
    if q.len() < 4 {
        return false;
    }
    if index_of(&flat(text), &q, 0).is_some() {
        return true;
    }
    // dense: spacing, dashes, quote marks and case left out / folded
    let dense = |s: &str| -> Vec<u16> { s.encode_utf16().filter(|&c| !dense_skip(c)).map(dense_fold).collect() };
    let dq = dense(quote);
    if dq.len() < 4 {
        return false;
    }
    let dn = dense(text);
    if index_of(&dn, &dq, 0).is_some() {
        return true;
    }
    if dq.len() > 140 && index_of(&dn, &dq[..100], 0).is_some() {
        return true;
    }
    // the longest surviving start and end of the passage, close together
    let mut pre = None;
    let mut l = (dq.len() - 1).min(120);
    while l >= 30 {
        if let Some(x) = index_of(&dn, &dq[..l], 0) {
            pre = Some((x, l));
            break;
        }
        l -= 5;
    }
    let Some((pre, pre_len)) = pre else { return false };
    let mut l2 = (dq.len() - 1).min(120);
    while l2 >= 30 {
        if let Some(y) = index_of(&dn, &dq[dq.len() - l2..], pre + pre_len) {
            return y + l2 - pre <= dq.len() * 2;
        }
        l2 -= 5;
    }
    false
}

/// JavaScript `/\s/` (ECMAScript white space and line terminators), on UTF-16 units.
fn js_space(c: u16) -> bool {
    matches!(c, 0x09..=0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF)
}

/// The reader's `skip`: whitespace and quote marks.
fn dense_skip(c: u16) -> bool {
    js_space(c)
        || matches!(c, 0x27 | 0x22 | 0x2018 | 0x2019 | 0x201A | 0x201B | 0x201C | 0x201D | 0x201E | 0x201F | 0xB4 | 0x60 | 0xAB | 0xBB)
}

/// The reader's `foldc`.
fn dense_fold(c: u16) -> u16 {
    match c {
        0xB5 => 0x3BC,
        0x2018 | 0x2019 => 0x27,
        0x201C | 0x201D => 0x22,
        0x2010..=0x2014 | 0x2212 => 0x2D,
        0x41..=0x5A => c + 32,
        0..=0x7F | 0xD800..=0xDFFF => c,
        _ => match char::from_u32(c as u32) {
            Some(ch) => {
                let l: Vec<u16> = ch.to_lowercase().collect::<String>().encode_utf16().collect();
                if l.len() == 1 {
                    l[0]
                } else {
                    c
                }
            }
            None => c,
        },
    }
}

fn index_of(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() || from > hay.len() - needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| hay[i] == needle[0] && hay[i..i + needle.len()] == *needle)
}

/// Where a quote is in `text`, as a byte range of `text`.
pub fn locate(text: &str, quote: &str, before: Option<&str>) -> Result<(usize, usize)> {
    let dense_q = fold(quote, true).chars;
    if dense_q.len() < 3 {
        return Err(CoreError::Invalid("the quote is too short: quote at least a few words".into()));
    }
    let dense_text = fold(text, true);
    let before_d = before.map(|b| fold(b, true).chars).filter(|b| !b.is_empty());
    let squashed = fold(text, false);
    for dense in [false, true] {
        let hay = if dense { &dense_text } else { &squashed };
        let q = fold(quote, dense).chars;
        let needle = trim_spaces(&q);
        let hits: Vec<(usize, usize)> =
            find_all(&hay.chars, needle).into_iter().map(|i| (hay.map[i].0, hay.map[i + needle.len() - 1].1)).collect();
        if hits.is_empty() {
            continue;
        }
        let chosen: Vec<(usize, usize)> = match &before_d {
            Some(b) if hits.len() > 1 => hits
                .iter()
                .copied()
                .filter(|(s, _)| {
                    let k = dense_text.map.partition_point(|m| m.0 < *s);
                    dense_text.chars[..k].ends_with(b)
                })
                .collect(),
            _ => hits.clone(),
        };
        match chosen.len() {
            1 => return Ok(chosen[0]),
            0 => {
                return Err(CoreError::Invalid(format!(
                    "the passage occurs {} time(s), but never right after the given `before` text. Occurrences: {}",
                    hits.len(),
                    contexts(text, &hits)
                )))
            }
            n => {
                return Err(CoreError::Invalid(format!(
                    "the passage occurs {n} times in the paper; quote a longer passage or give `before` (a few words just before it). Occurrences: {}",
                    contexts(text, &chosen)
                )))
            }
        }
    }
    // not found: say how far it does match, to help fix the quote
    let n = dense_q.len();
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if find_all(&dense_text.chars, &dense_q[..mid]).is_empty() {
            hi = mid - 1;
        } else {
            lo = mid;
        }
    }
    let mut msg = "that passage isn't in the paper's reading view; quote its text exactly (e.g. as read_paper shows it)".to_string();
    if lo >= 12 {
        if let Some(&i) = find_all(&dense_text.chars, &dense_q[..lo]).first() {
            let s = dense_text.map[i].0;
            let e = dense_text.map[i + lo - 1].1;
            let after: String = text[e..].chars().take(60).collect();
            msg += &format!(
                ". It matches up to “{}”; there the paper continues “{}”",
                squash(&text[s..e]).chars().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect::<String>(),
                squash(&after)
            );
        }
    }
    Err(CoreError::NotFound(msg))
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn contexts(text: &str, hits: &[(usize, usize)]) -> String {
    hits.iter()
        .take(5)
        .enumerate()
        .map(|(n, (s, _))| {
            let pre: String = text[..*s].chars().rev().take(50).collect::<Vec<_>>().into_iter().rev().collect();
            let post: String = text[*s..].chars().take(70).collect();
            format!("{}. “…{}⟦{}…”", n + 1, squash(&pre), squash(&post))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// An unsaved highlight for the passage at `range` of `text` (the reader's anchoring).
pub fn anchor(paper: &str, text: &str, range: (usize, usize), location: &str) -> Annotation {
    let (s, e) = range;
    let prefix: String = text[..s].chars().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
    let suffix: String = text[e..].chars().take(40).collect();
    Annotation {
        id: String::new(),
        paper_id: paper.to_string(),
        kind: AnnotationKind::Highlight,
        color: "yellow".into(),
        location: location.into(),
        position: if location == "epub" { text[..s].encode_utf16().count().to_string() } else { "0".into() },
        quote: text[s..e].to_string(),
        prefix,
        suffix,
        note: String::new(),
        created: 0,
        modified: 0,
        spans: String::new(),
    }
}

/// Which highlights `Library::find_annotations` returns. Every given field must match.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct AnnotationFilter {
    /// Only this paper's.
    #[uniffi(default = None)]
    pub paper: Option<String>,
    /// "yellow", "green", "blue" or "pink".
    #[uniffi(default = None)]
    pub color: Option<String>,
    /// Only in papers with this tag.
    #[uniffi(default = None)]
    pub tag: Option<String>,
    /// Only in papers in this collection (id).
    #[uniffi(default = None)]
    pub collection: Option<String>,
    /// Words that must all appear in the quote or the note (case-insensitive).
    #[uniffi(default = None)]
    pub query: Option<String>,
}

/// A highlight or note of the reader's that matches a citation search (`Library::search_citable_findings`):
/// shown under its paper in the Word and Google Docs pickers, to open in Lunta or to cite the paper
/// from. Nothing of it goes into the document.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct CitationFinding {
    pub annotation_id: String,
    /// "highlight", "underline" or "note".
    pub kind: String,
    /// The marked passage (shortened past 600 characters; "" for a note on the whole paper).
    pub quote: String,
    /// The reader's note on it (shortened likewise).
    pub note: String,
    pub color: String,
    /// The paper in the apps at this highlight: `lunta://open?id=…&highlight=…`.
    pub link: String,
}

/// A citation search hit: the paper and its highlights and notes that match the search, newest first.
#[derive(uniffi::Record, Clone, Debug)]
pub struct CitableHit {
    pub paper: Paper,
    pub findings: Vec<CitationFinding>,
}

/// The finding shown for `a`, or None for what isn't the reader's own mark with words in it
/// (figure marks, a model's explanations, notes an agent wrote).
pub fn citation_finding(a: &Annotation) -> Option<CitationFinding> {
    let kind = match a.kind {
        AnnotationKind::Highlight => "highlight",
        AnnotationKind::Underline => "underline",
        AnnotationKind::Note => "note",
        _ => return None,
    };
    if a.color.eq_ignore_ascii_case("agent") {
        return None;
    }
    let short = |s: &str| {
        let s = squash(s);
        if s.chars().count() > 600 { format!("{}…", s.chars().take(600).collect::<String>().trim_end()) } else { s }
    };
    let (quote, note) = (short(&a.quote), short(&a.note));
    if quote.is_empty() && note.is_empty() {
        return None;
    }
    let id: String = a.id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let link = format!("{}&highlight={id}", crate::outline::paper_link(&a.paper_id));
    Some(CitationFinding { annotation_id: a.id.clone(), kind: kind.into(), quote, note, color: a.color.clone(), link })
}

/// Lower-case, diacritic- and punctuation-light text for word matching.
pub fn matches_query(a: &Annotation, query: &str) -> bool {
    let hay: String = format!("{} {}", a.quote, a.note).chars().flat_map(|c| fold_char(c)).collect();
    let hay = squash(&hay);
    query
        .split_whitespace()
        .map(|w| w.chars().flat_map(fold_char).collect::<String>())
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|w| !w.is_empty())
        .all(|w| hay.contains(&w))
}

fn fold_char(c: char) -> Vec<char> {
    match c {
        '‘' | '’' => vec!['\''],
        '“' | '”' => vec!['"'],
        '\u{2010}'..='\u{2015}' | '−' => vec!['-'],
        _ => c.to_lowercase().collect(),
    }
}

pub const COLORS: [&str; 4] = ["yellow", "green", "blue", "pink"];
