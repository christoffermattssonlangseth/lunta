//! Importing from other reference managers: BibTeX and RIS exports (ReadCube Papers, Zotero,
//! Mendeley, EndNote, JabRef…), including linked PDF paths where the export carries them.

use crate::model::*;

#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct ImportEntry {
    pub meta: PaperMeta,
    /// PDF paths mentioned in the export (may not exist on this machine).
    pub files: Vec<String>,
    pub tags: Vec<String>,
    pub note: String,
    /// When it was added in the reference manager it came from (Unix ms; BibTeX `date-added`,
    /// JabRef's `creationdate`), 0 when the export doesn't say.
    #[uniffi(default = 0)]
    pub added: i64,
}

/// A date added as reference managers write it, as Unix ms: "2019-03-14 10:21:33 +0000"
/// (BibDesk, ReadCube Papers), "2021-03-04T10:22:33" (JabRef, taken as UTC), an ISO time with
/// its offset, or a day ("2019-03-14", midnight UTC). None for anything else, or a time before
/// 1970 or in the future.
pub fn date_added_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let c = regex::Regex::new(r"^(\d{4}-\d{2}-\d{2})(?:[T ](\d{2}:\d{2})(:\d{2}(?:\.\d+)?)?\s*(Z|[+-]\d{2}:?\d{2})?)?$").unwrap().captures(s)?;
    let iso = format!(
        "{}T{}{}{}",
        &c[1],
        c.get(2).map_or("00:00", |m| m.as_str()),
        c.get(3).map_or(":00", |m| m.as_str()),
        c.get(4).map_or("Z", |m| m.as_str())
    );
    let ms = crate::foryou::time::parse_iso8601(&iso)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(i64::MAX);
    (ms >= 0 && ms <= now + 86_400_000).then_some(ms)
}

#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct ImportReport {
    pub added: u32,
    pub merged: u32,
    pub skipped: u32,
    pub pdfs_copied: u32,
    /// Entries for papers in the library kept away from AI or added without online lookups: not
    /// added again (a plain copy would undo that).
    pub kept_protected: u32,
    /// Ids of papers that were added or updated (to convert into reading views afterwards).
    pub paper_ids: Vec<String>,
}

// ---------------------------------------------------------------- BibTeX

pub fn parse_bibtex(text: &str) -> Vec<ImportEntry> {
    let entries = parse_bibtex_raw(text).iter().map(|e| entry_from_bib(&e.kind, &e.fields)).collect();
    keywords_as_tags(entries, zotero_bibtex(text))
}

/// Whether a BibTeX file is Zotero's export, whose `keywords` are the researcher's Zotero tags
/// (a journal's or Mendeley's `keywords` are the authors' keywords; Mendeley writes its tags in
/// `mendeley-tags`). Zotero writes no header; it is known by its layout (each field on its own
/// line after a tab, `\ttitle = {…}`) or by its attachments (`file = {…:application/pdf}`, a
/// path in Zotero's storage folder). Better BibTeX's layout is the common one, so it is known by
/// its attachments only.
pub fn zotero_bibtex(text: &str) -> bool {
    if text.contains("Mendeley Desktop") || text.contains("mendeley-tags") {
        return false;
    }
    if text.contains(":application/pdf") || text.contains("Zotero/storage") || text.contains("Zotero\\storage") || text.contains("Zotero\\\\storage") {
        return true;
    }
    regex::Regex::new(r"(?m)^@[A-Za-z]+\{[^,\s]*,\r?\n\t[a-z]+ = \{").unwrap().is_match(text)
}

/// Whether a RIS file is Zotero's export, whose `KW` lines are the researcher's Zotero tags (a
/// journal's or PubMed's are the authors' keywords or MeSH terms): its attachments (`L1` paths
/// in Zotero's storage folder, or "files/12/…" next to the export) or its access dates with the
/// time (`Y2  - 2024/05/12/14:22:01`).
pub fn zotero_ris(text: &str) -> bool {
    regex::Regex::new(r"(?m)^(?:L1|L4)  - (?:.*Zotero[/\\]storage|files/\d+/)|^Y2  - \d{4}/\d{2}/\d{2}/\d{2}:\d{2}").unwrap().is_match(text)
}

/// The entries with their keywords also as tags (`as_tags`: the export is Zotero's), the
/// keywords kept as they are. A tag already there in another case isn't added twice.
fn keywords_as_tags(entries: Vec<ImportEntry>, as_tags: bool) -> Vec<ImportEntry> {
    if !as_tags {
        return entries;
    }
    entries
        .into_iter()
        .map(|mut e| {
            for k in e.meta.keywords.clone() {
                if !e.tags.iter().any(|t| t.eq_ignore_ascii_case(&k)) {
                    e.tags.push(k);
                }
            }
            e
        })
        .collect()
}

/// One BibTeX entry as written: its type ("article"), key, fields (LaTeX turned into text) and
/// its text in the file, from "@" to the closing brace (for an entry that never closes, to the
/// end of its text before the next entry).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawBibEntry {
    pub kind: String,
    pub key: String,
    pub fields: Vec<(String, String)>,
    pub raw: String,
    /// Read again with escaped braces (`\{`, `\}`) not counted, because counting them didn't
    /// give a sensible end: its fields are split the same way.
    escapes: bool,
    /// `raw` has no closing bracket (the entry never closed; it ends before the next entry).
    unclosed: bool,
}

impl RawBibEntry {
    pub fn get(&self, k: &str) -> String {
        self.fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// A field's value as written, LaTeX and inner braces kept, without its outer `{…}` or
    /// `"…"` ("{Qwen Team}" for `author = {{Qwen Team}}`). None when the field isn't there or is
    /// a @string macro or a `#` concatenation (`get` has those resolved).
    pub fn get_raw(&self, k: &str) -> Option<String> {
        let open = self.raw.find(['{', '('])?;
        let end = if self.unclosed { self.raw.len() } else { self.raw.len().saturating_sub(1).max(open + 1) };
        let body = &self.raw[open + 1..end];
        let v = parse_field_values(body, self.escapes).into_iter().find(|(n, _)| n == k)?.1;
        let v = v.trim();
        let wrapped = (v.starts_with('{') && v.ends_with('}')) || (v.starts_with('"') && v.ends_with('"') && v.len() >= 2);
        if wrapped && split_concat(v, self.escapes).len() == 1 {
            Some(unwrap_raw(v))
        } else if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
            Some(v.to_string())
        } else {
            None
        }
    }
}

/// The entries of a .bib file (not @string, @comment or @preamble), with their keys.
///
/// An entry ends at its matching bracket, braces counted as BibTeX counts them (escaped ones
/// too). Exports often have an abstract cut off mid-formula with an uneven number of escaped
/// braces (`\{x, y}`): counted, that entry would run on through the entries after it, or end
/// early and lose its later fields. So an end is accepted only when nothing but whitespace lies
/// between it and the next line that starts an entry (`@word{` or `@word(`) or the end of the
/// file; otherwise the entry is read again with escaped braces not counted, and if that doesn't
/// fit either it ends before the next entry's line, so one damaged entry can't take others
/// with it. Valid files are read as before.
pub fn parse_bibtex_raw(text: &str) -> Vec<RawBibEntry> {
    let chars: Vec<char> = text.chars().collect();
    let heads = entry_lines(&chars);
    let mut i = 0;
    let mut strings: Vec<(String, String)> = vec![];
    let mut out = vec![];
    while i < chars.len() {
        if chars[i] != '@' {
            i += 1;
            continue;
        }
        let at = i;
        i += 1;
        let start = i;
        while i < chars.len() && chars[i].is_alphanumeric() {
            i += 1;
        }
        let kind: String = chars[start..i].iter().collect::<String>().to_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() || (chars[i] != '{' && chars[i] != '(') {
            continue;
        }
        let body_start = i + 1;
        // the next line that starts an entry, after this one's "@"
        let next = heads.get(heads.partition_point(|&h| h <= at)).copied().unwrap_or(chars.len());
        // whether an end at `j` is followed by whitespace only up to the next entry's line
        let fits = |j: usize| {
            let after = heads.get(heads.partition_point(|&h| h <= j)).copied().unwrap_or(chars.len());
            chars[j + 1..after].iter().all(|c| c.is_whitespace())
        };
        let counted = entry_end(&chars, i, false);
        let (end, escapes, unclosed) = match counted {
            // as counted, and no other entry's line inside it
            Some(j) if j < next && fits(j) => (j, false, false),
            _ => match entry_end(&chars, i, true) {
                Some(j) if j < next && fits(j) => (j, true, false),
                // text that isn't an entry after it (a comment), or an extra unescaped brace: as before
                _ if counted.is_some_and(|j| j < next) => (counted.unwrap(), false, false),
                // another entry's line inside it, but it closes where an entry should: a value
                // with a line starting "@word{" (not a damaged entry), as before
                _ if counted.is_some_and(&fits) => (counted.unwrap(), false, false),
                // damaged: it ends before the next entry's line
                _ => {
                    let mut e = next;
                    while e > body_start && chars[e - 1].is_whitespace() {
                        e -= 1;
                    }
                    (e, true, true)
                }
            },
        };
        let body: String = chars[body_start..end.min(chars.len()).max(body_start)].iter().collect();
        let raw_end = if unclosed { end } else { (end + 1).min(chars.len()) };
        i = raw_end.max(at + 1);
        match kind.as_str() {
            "comment" | "preamble" => continue,
            "string" => {
                if let Some((k, v)) = body.split_once('=') {
                    strings.push((k.trim().to_lowercase(), unwrap_value(v.trim(), &strings, escapes)));
                }
                continue;
            }
            _ => {}
        }
        let fields = parse_fields(&body, &strings, escapes);
        let key = body.split(',').next().unwrap_or("").trim().to_string();
        let raw: String = chars[at..raw_end].iter().collect();
        out.push(RawBibEntry { kind, key, fields, raw, escapes, unclosed });
    }
    out
}

/// Where the lines that start an entry (`@word{` or `@word(`, after any spaces) start.
fn entry_lines(chars: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut line = 0;
    while line < chars.len() {
        let mut k = line;
        while k < chars.len() && (chars[k] == ' ' || chars[k] == '\t') {
            k += 1;
        }
        if k < chars.len() && chars[k] == '@' {
            let mut w = k + 1;
            while w < chars.len() && chars[w].is_ascii_alphabetic() {
                w += 1;
            }
            let word = w > k + 1;
            while w < chars.len() && (chars[w] == ' ' || chars[w] == '\t') {
                w += 1;
            }
            if word && w < chars.len() && (chars[w] == '{' || chars[w] == '(') {
                out.push(line);
            }
        }
        match chars[line..].iter().position(|c| *c == '\n') {
            Some(n) => line += n + 1,
            None => break,
        }
    }
    out
}

/// The entry's matching close bracket, from its open bracket at `i`; None if it never closes.
/// `escapes`: the character after a backslash is skipped, so `\{` and `\}` aren't counted.
fn entry_end(chars: &[char], i: usize, escapes: bool) -> Option<usize> {
    let open = chars[i];
    let close = if open == '{' { '}' } else { ')' };
    let mut depth = 0i32;
    let mut j = i;
    let mut in_quote = false;
    while j < chars.len() {
        let c = chars[j];
        if escapes && c == '\\' {
            j += 2;
            continue;
        }
        if c == '"' && depth == 1 && (j == 0 || chars[j - 1] != '\\') {
            in_quote = !in_quote;
        } else if !in_quote && c == open {
            depth += 1;
        } else if !in_quote && c == close {
            depth -= 1;
            if depth == 0 {
                return Some(j);
            }
        } else if !in_quote && close == ')' && c == '{' {
            depth += 1; // braces nest inside a (…)-delimited entry
        } else if !in_quote && close == ')' && c == '}' {
            depth -= 1;
        }
        j += 1;
    }
    None
}

/// How many entries (not @string, @comment or @preamble) a .bib file has by its lines that start
/// one (`@article{`), to compare with the entries read.
pub fn bibtex_entry_lines(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    entry_lines(&chars)
        .into_iter()
        .filter(|&l| {
            let kind: String = chars[l..].iter().skip_while(|c| **c == ' ' || **c == '\t').skip(1).take_while(|c| c.is_ascii_alphabetic()).collect();
            !matches!(kind.to_lowercase().as_str(), "comment" | "preamble" | "string")
        })
        .count()
}

/// Splits `key, name = value, name = {value}, …` into (name, value) pairs.
fn parse_fields(body: &str, strings: &[(String, String)], escapes: bool) -> Vec<(String, String)> {
    parse_field_values(body, escapes)
        .into_iter()
        .map(|(name, raw)| {
            if is_file_field(&name) {
                // paths as written: LaTeX cleaning would eat Windows' backslashes ("\Users") and
                // Zotero's escapes ("C\:\\Users")
                let v = unwrap_raw(raw.trim());
                (name, v)
            } else {
                (name, unwrap_value(raw.trim(), strings, escapes))
            }
        })
        .collect()
}

/// (name, value as written) pairs of an entry's body. `escapes`: `\{` and `\}` aren't counted
/// as braces (an entry that only made sense read that way).
fn parse_field_values(body: &str, escapes: bool) -> Vec<(String, String)> {
    let chars: Vec<char> = body.chars().collect();
    // skip the cite key
    let mut i = chars.iter().position(|c| *c == ',').map(|p| p + 1).unwrap_or(chars.len());
    let mut out = vec![];
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == ',') {
            i += 1;
        }
        let ns = i;
        while i < chars.len() && chars[i] != '=' {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let name: String = chars[ns..i].iter().collect::<String>().trim().to_lowercase();
        i += 1;
        // value runs to the next top-level comma
        let vs = i;
        let mut depth = 0;
        let mut in_quote = false;
        while i < chars.len() {
            let c = chars[i];
            if escapes && c == '\\' {
                i += 2;
                continue;
            }
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
            } else if c == '"' && depth == 0 {
                in_quote = !in_quote;
            } else if c == ',' && depth == 0 && !in_quote {
                break;
            }
            i += 1;
        }
        let raw: String = chars[vs..i.min(chars.len())].iter().collect();
        if !name.is_empty() {
            out.push((name, raw));
        }
    }
    out
}

/// Fields that hold paths to the paper's files (Zotero, JabRef, Mendeley, BibDesk).
fn is_file_field(name: &str) -> bool {
    name == "file" || name == "pdf" || name == "local-url" || name.starts_with("bdsk-file")
}

/// A value without its outer `{…}` or `"…"`, otherwise as written.
fn unwrap_raw(v: &str) -> String {
    let v = v.trim();
    if (v.starts_with('{') && v.ends_with('}')) || (v.starts_with('"') && v.ends_with('"') && v.len() >= 2) {
        v[1..v.len() - 1].trim().to_string()
    } else {
        v.to_string()
    }
}

/// Resolves `{…}`, `"…"`, numbers, @string macros and `#` concatenation, then cleans LaTeX.
fn unwrap_value(v: &str, strings: &[(String, String)], escapes: bool) -> String {
    let mut parts = vec![];
    for piece in split_concat(v, escapes) {
        let p = piece.trim();
        if (p.starts_with('{') && p.ends_with('}')) || (p.starts_with('"') && p.ends_with('"') && p.len() >= 2) {
            parts.push(p[1..p.len() - 1].to_string());
        } else if let Some((_, s)) = strings.iter().find(|(k, _)| *k == p.to_lowercase()) {
            parts.push(s.clone());
        } else {
            parts.push(p.to_string());
        }
    }
    delatex(&parts.join(""))
}

fn split_concat(v: &str, escapes: bool) -> Vec<String> {
    let mut out = vec![];
    let mut depth = 0;
    let mut in_quote = false;
    let mut cur = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if escapes && c == '\\' {
            cur.push(c);
            if let Some(n) = chars.next() {
                cur.push(n);
            }
            continue;
        }
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            '"' if depth == 0 => in_quote = !in_quote,
            '#' if depth == 0 && !in_quote => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push(cur);
    out
}

/// Converts common LaTeX accents and escapes to Unicode and drops grouping braces.
pub fn delatex(s: &str) -> String {
    let accents: &[(&str, char)] = &[
        ("\"", '\u{0308}'), ("'", '\u{0301}'), ("`", '\u{0300}'), ("^", '\u{0302}'), ("~", '\u{0303}'),
        ("=", '\u{0304}'), (".", '\u{0307}'), ("c", '\u{0327}'), ("v", '\u{030C}'), ("u", '\u{0306}'),
        ("H", '\u{030B}'), ("r", '\u{030A}'), ("k", '\u{0328}'),
    ];
    let specials: &[(&str, &str)] = &[
        ("\\textasciitilde", "~"), ("\\textbackslash", "\\"), ("\\textbar", "|"), ("\\textless", "<"), ("\\textgreater", ">"), ("\\o", "ø"), ("\\O", "Ø"), ("\\aa", "å"), ("\\AA", "Å"), ("\\ae", "æ"), ("\\AE", "Æ"), ("\\ss", "ß"), ("\\oe", "œ"), ("\\OE", "Œ"), ("\\dj", "đ"), ("\\DJ", "Đ"), ("\\dh", "ð"),
        ("\\l", "ł"), ("\\L", "Ł"), ("\\i", "ı"), ("\\&", "&"), ("\\%", "%"), ("\\_", "_"), ("\\#", "#"),
        ("\\$", "$"), ("--", "–"), ("\\textendash", "–"), ("\\textemdash", "—"), ("~", "\u{00A0}"),
    ];
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    'outer: while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            // accent: \"o  \"{o}  {\"o}  \c{c}  \'{\i}
            for (cmd, comb) in accents {
                let cmd_chars: Vec<char> = cmd.chars().collect();
                let n = cmd_chars.len();
                if chars[i + 1..].starts_with(&cmd_chars) {
                    let mut k = i + 1 + n;
                    // letter commands (\c, \v, …) must be followed by "{" or a space,
                    // otherwise this is a longer command such as \cite
                    if cmd.chars().all(|c| c.is_alphabetic()) {
                        if k >= chars.len() || !(chars[k] == '{' || chars[k] == ' ') {
                            continue;
                        }
                        while k < chars.len() && chars[k] == ' ' {
                            k += 1;
                        }
                    }
                    let braced = k < chars.len() && chars[k] == '{';
                    if braced {
                        k += 1;
                    }
                    if k < chars.len() && chars[k] == '\\' && k + 1 < chars.len() && chars[k + 1] == 'i' {
                        k += 1; // dotless i
                    }
                    if k < chars.len() && chars[k].is_alphabetic() {
                        let base = if chars[k] == 'ı' { 'i' } else { chars[k] };
                        let composed: String = [base, *comb].iter().collect();
                        out.push_str(&nfc(&composed));
                        k += 1;
                        if braced && k < chars.len() && chars[k] == '}' {
                            k += 1;
                        }
                        i = k;
                        continue 'outer;
                    }
                }
            }
            for (cmd, rep) in specials {
                if cmd.starts_with('\\') {
                    let cc: Vec<char> = cmd.chars().collect();
                    let end = i + cc.len();
                    if chars[i..].starts_with(&cc) && (end >= chars.len() || !chars[end].is_alphabetic() || !cmd[1..].chars().all(|c| c.is_alphabetic())) {
                        out.push_str(rep);
                        i = end;
                        if i < chars.len() && chars[i] == ' ' && cmd[1..].chars().all(|c| c.is_alphabetic()) {
                            i += 1;
                        }
                        continue 'outer;
                    }
                }
            }
            // drop unknown commands like \textit, \emph (keep their argument)
            let mut k = i + 1;
            while k < chars.len() && chars[k].is_alphabetic() {
                k += 1;
            }
            if k > i + 1 {
                i = k;
                continue;
            }
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if chars[i] == '-' && chars.get(i + 1) == Some(&'-') {
            out.push('–');
            i += if chars.get(i + 2) == Some(&'-') { 3 } else { 2 };
            continue;
        }
        if chars[i] == '{' || chars[i] == '}' {
            i += 1;
            continue;
        }
        if chars[i] == '~' {
            out.push(' ');
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Composes base letter + combining mark for the common Latin cases.
fn nfc(s: &str) -> String {
    let table: &[(&str, &str)] = &[
        ("a\u{0308}", "ä"), ("o\u{0308}", "ö"), ("u\u{0308}", "ü"), ("A\u{0308}", "Ä"), ("O\u{0308}", "Ö"), ("U\u{0308}", "Ü"),
        ("e\u{0308}", "ë"), ("i\u{0308}", "ï"), ("a\u{0301}", "á"), ("e\u{0301}", "é"), ("i\u{0301}", "í"), ("o\u{0301}", "ó"),
        ("u\u{0301}", "ú"), ("E\u{0301}", "É"), ("a\u{0300}", "à"), ("e\u{0300}", "è"), ("o\u{0300}", "ò"), ("a\u{0302}", "â"),
        ("e\u{0302}", "ê"), ("o\u{0302}", "ô"), ("n\u{0303}", "ñ"), ("a\u{0303}", "ã"), ("o\u{0303}", "õ"), ("c\u{0327}", "ç"),
        ("C\u{0327}", "Ç"), ("s\u{030C}", "š"), ("c\u{030C}", "č"), ("z\u{030C}", "ž"), ("r\u{030C}", "ř"), ("S\u{030C}", "Š"),
        ("a\u{030A}", "å"), ("A\u{030A}", "Å"), ("o\u{030B}", "ő"), ("u\u{030B}", "ű"), ("e\u{0328}", "ę"), ("a\u{0328}", "ą"),
        ("g\u{0306}", "ğ"), ("e\u{0304}", "ē"), ("z\u{0307}", "ż"),
    ];
    if let Some((_, v)) = table.iter().find(|(k, _)| *k == s) {
        return v.to_string();
    }
    let mut c = s.chars();
    match (c.next(), c.next(), c.next()) {
        (Some(b), Some(m), None) => crate::export::compose(b, m).map(|x| x.to_string()).unwrap_or_else(|| s.to_string()),
        _ => s.to_string(),
    }
}

/// The work type a BibTeX entry type says (with an arXiv "journal" a preprint).
pub fn bib_work_type(kind: &str, f: &[(String, String)]) -> String {
    let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let venue = format!("{} {} {}", get("journal"), get("howpublished"), get("archiveprefix")).to_lowercase();
    let preprint = venue.contains("arxiv") || venue.contains("biorxiv") || venue.contains("medrxiv") || venue.contains("preprint")
        || get("eprinttype").eq_ignore_ascii_case("arxiv");
    match kind {
        "article" if preprint => "posted-content",
        "article" => "journal-article",
        "inproceedings" | "conference" => "proceedings-article",
        "incollection" | "inbook" => "book-chapter",
        "book" | "mvbook" | "collection" | "proceedings" => "book",
        "techreport" | "report" => "report",
        "phdthesis" | "mastersthesis" | "thesis" => "dissertation",
        "dataset" => "dataset",
        "standard" => "standard",
        "misc" | "online" | "unpublished" if preprint => "posted-content",
        // biblatex's web page types; a @misc that is only a title, authors and a web address
        "online" | "electronic" | "www" | "webpage" => if blog_venue(&venue, &get("url")) { "post-weblog" } else { "webpage" },
        "misc" if get("journal").is_empty() && get("doi").is_empty() && get("eprint").is_empty() && !web_address(f).is_empty() => {
            if blog_venue(&venue, &web_address(f)) { "post-weblog" } else { "webpage" }
        }
        _ => "",
    }
    .to_string()
}

/// A web address in an entry: its `url`, or one in `howpublished` (`\url{…}`, as Lunta writes
/// web pages: "Andrej Karpathy blog, \url{https://…}").
fn web_address(f: &[(String, String)]) -> String {
    let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    if !get("url").trim().is_empty() {
        return get("url").trim().to_string();
    }
    regex::Regex::new(r"https?://[^\s{}]+").unwrap().find(&get("howpublished")).map(|m| m.as_str().trim_end_matches(['.', ',']).to_string()).unwrap_or_default()
}

fn blog_venue(venue: &str, url: &str) -> bool {
    venue.contains("blog") || crate::webmeta::blog_address(url)
}

pub(crate) fn entry_from_bib(kind: &str, f: &[(String, String)]) -> ImportEntry {
    let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let authors = split_bib_authors(&get("author"));
    let year = get("year");
    let month = month_num(&get("month"));
    let date = if !get("date").is_empty() { get("date") } else if !month.is_empty() && !year.is_empty() { format!("{year}-{month}") } else { year };
    let mut journal = get("journal");
    if journal.is_empty() {
        journal = get("journaltitle");
    }
    if journal.is_empty() && kind != "article" {
        journal = get("booktitle");
    }
    let work_type = bib_work_type(kind, f);
    // "arXiv preprint arXiv:2308.13418" is where it is, not a journal
    let mut arxiv_venue = String::new();
    if work_type == "posted-content" {
        let venue = if journal.is_empty() { get("howpublished") } else { journal.clone() };
        if let Some(c) = regex::Regex::new(r"(?i)arxiv[:\s]*(\d{4}\.\d{4,5})").unwrap().captures(&venue) {
            arxiv_venue = c[1].to_string();
        }
        if venue.to_lowercase().contains("arxiv") {
            journal = "arXiv".into();
        }
    }
    let mut publisher = get("publisher");
    if publisher.is_empty() {
        publisher = if !get("institution").is_empty() { get("institution") } else { get("school") };
    }
    let eprint = get("eprint");
    let arxiv = if get("archiveprefix").eq_ignore_ascii_case("arxiv") || get("eprinttype").eq_ignore_ascii_case("arxiv") { eprint } else { arxiv_venue };
    let doi = crate::metadata::doi_in(&get("doi")).unwrap_or_else(|| crate::metadata::doi_in(&get("url")).unwrap_or_default());
    let web = crate::worktype::is_web(&work_type);
    let mut url = get("url");
    let mut accessed = crate::webmeta::iso_date(&get("urldate"));
    if web {
        url = web_address(f);
        // the site before the address in howpublished ("Andrej Karpathy blog, \url{…}"), or the
        // organization; "Accessed 2026-11-21" in the note
        if journal.is_empty() {
            let hp = get("howpublished");
            let site = match hp.find("http") {
                Some(i) => hp[..i].trim().trim_end_matches([',', ':', '.']).trim().to_string(),
                None => hp.trim().to_string(),
            };
            journal = if site.is_empty() { get("organization") } else { site };
        }
        if accessed.is_empty() {
            if let Some(c) = regex::Regex::new(r"(?i)(?:accessed|retrieved|visited)(?: on)?:?\s*([^.;]+)").unwrap().captures(&get("note")) {
                accessed = crate::webmeta::iso_date(c[1].trim());
            }
        }
    }
    let meta = PaperMeta {
        title: get("title"),
        authors,
        date,
        journal,
        volume: get("volume"),
        issue: get("number"),
        pages: get("pages").replace('–', "-"),
        publisher,
        doi,
        pmid: get("pmid"),
        pmcid: get("pmcid"),
        arxiv,
        url,
        abstract_text: get("abstract"),
        keywords: split_list(&get("keywords")),
        license: String::new(),
        work_type,
        series: get("series"),
        accessed,
        abstract_left_out: false,
    };
    let mut files = vec![];
    for (n, v) in f {
        if is_file_field(n) {
            files.extend(pdf_paths(v));
        }
    }
    let mut tags = split_list(&get("mendeley-tags"));
    tags.extend(split_list(&get("tags")));
    let mut note = get("note");
    if web {
        // the access date is kept as such, not as a note
        note = regex::Regex::new(r"(?i)\s*(?:accessed|retrieved|visited)(?: on)?:?\s*[^.;]+[.;]?").unwrap().replace(&note, "").trim().to_string();
    }
    // annote and note both kept, a blank line between them
    let note = [get("annote"), note].into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
    let added = ["date-added", "dateadded", "creationdate"].iter().find_map(|k| date_added_ms(&get(k))).unwrap_or(0);
    ImportEntry { meta, files, tags, note, added }
}

fn split_bib_authors(s: &str) -> Vec<String> {
    if s.trim().is_empty() {
        return vec![];
    }
    let re = regex::Regex::new(r"(?i)\s+and\s+").unwrap();
    re.split(s)
        .map(|a| {
            let a = a.trim();
            // "Family, Given" -> "Given Family"
            match a.split_once(',') {
                Some((fam, giv)) if !giv.trim().is_empty() => format!("{} {}", giv.trim(), fam.trim()),
                _ => a.trim_end_matches(',').to_string(),
            }
        })
        .filter(|a| !a.is_empty() && a.to_lowercase() != "others")
        .collect()
}

fn split_list(s: &str) -> Vec<String> {
    s.split([',', ';'])
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

fn month_num(m: &str) -> String {
    let m = m.trim().to_lowercase();
    let names = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    if let Some(i) = names.iter().position(|n| m.starts_with(n)) {
        return format!("{:02}", i + 1);
    }
    m.parse::<u32>().ok().filter(|n| (1..=12).contains(n)).map(|n| format!("{n:02}")).unwrap_or_default()
}

/// Splits at `sep` where it isn't escaped with a backslash, and undoes the escapes Zotero and
/// JabRef write (`\:`, `\;`, `\\`) in each part.
fn split_escaped(s: &str, sep: char) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some(&n) if n == sep || n == '\\' || n == ':' || n == ';' => {
                    // keep it escaped for the next split, unless it is this split's separator
                    if n == sep {
                        cur.push(n);
                    } else {
                        cur.push('\\');
                        cur.push(n);
                    }
                    chars.next();
                }
                _ => cur.push(c),
            }
        } else if c == sep {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

fn unescape_path(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.peek(), Some(':') | Some(';') | Some('\\')) {
            out.push(chars.next().unwrap());
        } else {
            out.push(c);
        }
    }
    out
}

/// A Windows path: "C:\…" or "C:/…".
fn windows_path(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// Pulls PDF paths out of a file field as Zotero ("desc:/path.pdf:application/pdf", on Windows
/// "desc:C\:\\Users\\…\\x.pdf:application/pdf"), Mendeley (":C\:/Users/…/x.pdf:pdf"), JabRef
/// (":C\:\\…\\x.pdf:PDF") and BibDesk write it, several separated by ";", or a plain path
/// ("C:\Users\…\x.pdf", "/Users/…/x.pdf", "file:///…"). Windows paths stay as they are (drive and
/// backslashes); the importer finds them on this device by their last folders.
pub fn pdf_paths(v: &str) -> Vec<String> {
    let mut out = vec![];
    for item in split_escaped(v, ';') {
        let item = item.trim();
        let item = item.strip_prefix("file://").unwrap_or(item);
        // "file:///C:/Users/…"
        let item = if item.starts_with('/') && windows_path(&item[1..]) { &item[1..] } else { item };
        if item.is_empty() {
            continue;
        }
        let plain = unescape_path(item);
        let path = if windows_path(&plain) && !plain.contains("\\:") && split_escaped(item, ':').len() == 2 {
            // a plain Windows path: its only colon is the drive's
            Some(plain)
        } else {
            // "description:path:type": the colons that aren't escaped separate the parts; a
            // drive letter cut off by an unescaped colon ("C:\Users…" written as is) joins its path
            let raw = split_escaped(item, ':');
            let mut segs: Vec<String> = vec![];
            for s in raw {
                let joins = segs.last().is_some_and(|l: &String| l.len() == 1 && l.chars().all(|c| c.is_ascii_alphabetic()))
                    && (s.starts_with('\\') || s.starts_with('/'));
                if joins {
                    let d = segs.pop().unwrap();
                    segs.push(format!("{d}:{s}"));
                } else {
                    segs.push(s);
                }
            }
            let segs: Vec<String> = segs.iter().map(|s| unescape_path(s)).collect();
            segs.iter()
                .find(|s| s.to_lowercase().ends_with(".pdf"))
                .cloned()
                .or_else(|| (plain.to_lowercase().ends_with(".pdf")).then(|| plain.clone()))
        };
        let Some(p) = path else { continue };
        let p = p.trim().replace("%20", " ");
        if p.is_empty() {
            continue;
        }
        let p = if p.starts_with('/') || p.starts_with('~') || windows_path(&p) { p } else { format!("/{p}") };
        out.push(p);
    }
    out
}

#[cfg(test)]
mod file_field_tests {
    use super::*;

    fn files(bib: &str) -> Vec<String> {
        parse_bibtex(bib).remove(0).files
    }

    #[test]
    fn zotero_windows() {
        // Zotero's Better BibTeX / built-in export on Windows
        let bib = r"@article{a, title={T}, file = {Full Text PDF:C\:\\Users\\Anna\\Zotero\\storage\\AB12CD34\\Smith - 2020 - Title.pdf:application/pdf;Snapshot:C\:\\Users\\Anna\\Zotero\\storage\\AB12CD34\\page.html:text/html}}";
        assert_eq!(files(bib), vec![r"C:\Users\Anna\Zotero\storage\AB12CD34\Smith - 2020 - Title.pdf"]);
        // the "Export Files" option: relative paths
        assert_eq!(files(r"@article{a, title={T}, file = {Smith 2020:files/12/Smith 2020.pdf:application/pdf}}"), vec!["/files/12/Smith 2020.pdf"]);
    }

    #[test]
    fn zotero_mac_and_linux() {
        let bib = "@article{a, title={T}, file = {Full Text:/Users/me/Zotero/storage/AB12/paper.pdf:application/pdf}}";
        assert_eq!(files(bib), vec!["/Users/me/Zotero/storage/AB12/paper.pdf"]);
    }

    #[test]
    fn jabref_windows() {
        let bib = r"@article{a, title={T}, file = {:C\:\\Users\\bob\\Documents\\papers\\x.pdf:PDF;:D\:\\other\\y.PDF:PDF}}";
        assert_eq!(files(bib), vec![r"C:\Users\bob\Documents\papers\x.pdf", r"D:\other\y.PDF"]);
    }

    #[test]
    fn mendeley_windows() {
        let bib = r"@article{a, title={T}, file = {:C$\backslash$:/Users/c/AppData/Local/Mendeley Ltd./Mendeley Desktop/Downloaded/x.pdf:pdf}}";
        // Mendeley's own escaping of the colon ($\backslash$:) is also written as \: by newer versions
        let newer = r"@article{a, title={T}, file = {:C\:/Users/c/AppData/Local/Mendeley Ltd./Mendeley Desktop/Downloaded/x.pdf:pdf}}";
        assert_eq!(files(newer), vec!["C:/Users/c/AppData/Local/Mendeley Ltd./Mendeley Desktop/Downloaded/x.pdf"]);
        assert_eq!(files(bib).len(), 1);
        assert!(files(bib)[0].ends_with("/Mendeley Desktop/Downloaded/x.pdf"), "{:?}", files(bib));
    }

    #[test]
    fn plain_windows_paths() {
        assert_eq!(files(r"@article{a, title={T}, file = {C:\Users\x\Zotero\storage\AB12\x.pdf}}"), vec![r"C:\Users\x\Zotero\storage\AB12\x.pdf"]);
        assert_eq!(files(r"@article{a, title={T}, pdf = {file:///C:/Users/x/x.pdf}}"), vec!["C:/Users/x/x.pdf"]);
    }

    #[test]
    fn mac_paths_as_before() {
        assert_eq!(pdf_paths(":Users/me/x.pdf:pdf"), vec!["/Users/me/x.pdf"]);
        assert_eq!(pdf_paths("file:///Users/me/My%20Paper.pdf"), vec!["/Users/me/My Paper.pdf"]);
        assert_eq!(pdf_paths("desc:/a/b.pdf:application/pdf;desc:/a/c.html:text/html"), vec!["/a/b.pdf"]);
    }
}

// ---------------------------------------------------------------- RIS

pub fn parse_ris(text: &str) -> Vec<ImportEntry> {
    let mut out = vec![];
    let mut cur: Vec<(String, String)> = vec![];
    let mut last_tag = String::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        let tagged = line.len() >= 6 && line.as_bytes()[2] == b' ' && line.as_bytes()[3] == b' ' && line.as_bytes()[4] == b'-'
            && line[..2].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if tagged {
            let tag = line[..2].to_string();
            let val = line[6.min(line.len())..].trim().to_string();
            if tag == "ER" {
                if !cur.is_empty() {
                    out.push(entry_from_ris(&cur));
                }
                cur.clear();
                continue;
            }
            last_tag = tag.clone();
            cur.push((tag, val));
        } else if !line.trim().is_empty() {
            // continuation line (long abstracts)
            if let Some(l) = cur.last_mut() {
                if l.0 == last_tag {
                    l.1.push(' ');
                    l.1.push_str(line.trim());
                }
            }
        }
    }
    if !cur.is_empty() {
        out.push(entry_from_ris(&cur));
    }
    keywords_as_tags(out, zotero_ris(text))
}

fn entry_from_ris(f: &[(String, String)]) -> ImportEntry {
    let get = |ks: &[&str]| f.iter().find(|(n, _)| ks.contains(&n.as_str())).map(|(_, v)| v.clone()).unwrap_or_default();
    let all = |ks: &[&str]| f.iter().filter(|(n, _)| ks.contains(&n.as_str())).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    let authors = all(&["AU", "A1"])
        .into_iter()
        .map(|a| match a.split_once(',') {
            Some((fam, giv)) if !giv.trim().is_empty() => format!("{} {}", giv.trim(), fam.trim()),
            _ => a,
        })
        .collect();
    let py = get(&["PY", "Y1", "DA"]);
    let date = py.split('/').filter(|x| !x.is_empty()).take(3).collect::<Vec<_>>().join("-");
    let sp = get(&["SP"]);
    let ep = get(&["EP"]);
    let pages = if ep.is_empty() { sp } else { format!("{sp}-{ep}") };
    let doi = crate::metadata::doi_in(&get(&["DO", "DI"])).unwrap_or_default();
    let mut files = vec![];
    for v in all(&["L1", "L4", "UR"]) {
        if v.to_lowercase().ends_with(".pdf") && !v.starts_with("http") {
            files.extend(pdf_paths(&v));
        }
    }
    let work_type = match get(&["TY"]).as_str() {
        "JOUR" | "JFULL" | "MGZN" | "NEWS" => "journal-article",
        "CPAPER" | "CONF" => "proceedings-article",
        "CHAP" => "book-chapter",
        "BOOK" | "EDBOOK" => "book",
        "RPRT" => "report",
        "THES" => "dissertation",
        "DATA" => "dataset",
        "STAND" => "standard",
        "ELEC" | "WEB" => "webpage",
        "BLOG" => "post-weblog",
        _ => "",
    };
    ImportEntry {
        meta: PaperMeta {
            title: get(&["TI", "T1", "CT"]),
            authors,
            date,
            work_type: work_type.into(),
            series: get(&["T3"]),
            journal: get(&["JO", "T2", "JF", "JA", "BT"]),
            volume: get(&["VL"]),
            issue: get(&["IS"]),
            pages,
            publisher: get(&["PB"]),
            doi,
            url: all(&["UR"]).into_iter().find(|u| u.starts_with("http")).unwrap_or_default(),
            abstract_text: get(&["AB", "N2"]),
            keywords: all(&["KW"]),
            // RIS's access date (Y2), as Zotero and EndNote write it for web pages
            accessed: if crate::worktype::is_web(work_type) { crate::webmeta::iso_date(&get(&["Y2"])) } else { String::new() },
            ..Default::default()
        },
        files,
        tags: vec![],
        note: get(&["N1"]),
        added: 0,
    }
}

/// Whether an export is RIS (else BibTeX), as `parse_any` tells them apart.
pub fn is_ris(text: &str) -> bool {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    t.starts_with("TY  -") || t.contains("\nTY  -")
}

/// Parses an export file, picking the format from its content.
pub fn parse_any(text: &str) -> Vec<ImportEntry> {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if is_ris(t) {
        parse_ris(t)
    } else {
        parse_bibtex(t)
    }
}

#[cfg(test)]
mod escaped_brace_tests {
    use super::*;

    fn titles(bib: &str) -> Vec<String> {
        parse_bibtex_raw(bib).iter().map(|e| e.get("title")).collect()
    }

    #[test]
    fn an_extra_escaped_open_brace_does_not_take_the_next_entries() {
        // the issue's example: `a` used to swallow `b` and `c`
        let bib = "@article{a, title = {First paper title}, abstract = {A set \\{x, y}}\n\n@article{b, title = {Second paper title}}\n\n@article{c, title = {Third paper title}}\n";
        let e = parse_bibtex_raw(bib);
        assert_eq!(e.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c"]);
        assert_eq!(titles(bib), vec!["First paper title", "Second paper title", "Third paper title"]);
        assert!(e[0].get("abstract").starts_with("A set"), "{:?}", e[0].get("abstract"));
        assert_eq!(e[0].raw, "@article{a, title = {First paper title}, abstract = {A set \\{x, y}}");
        assert_eq!(e[0].get_raw("title").as_deref(), Some("First paper title"));
        assert_eq!(bibtex_entry_lines(bib), 3);
        assert_eq!(parse_bibtex(bib).len(), 3);
    }

    #[test]
    fn an_extra_escaped_close_brace_keeps_the_later_fields() {
        let bib = "@article{a,\n  abstract = {The set x, y\\}},\n  title = {Kept title},\n  year = {2020}\n}\n@article{b,\n  title = {Next}\n}\n";
        let e = parse_bibtex_raw(bib);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].get("title"), "Kept title");
        assert_eq!(e[0].get("year"), "2020");
        assert_eq!(e[0].get_raw("title").as_deref(), Some("Kept title"));
        assert_eq!(e[1].get("title"), "Next");
    }

    #[test]
    fn an_entry_that_never_closes_ends_before_the_next() {
        let bib = "@article{a,\n  title = {Unfinished},\n  abstract = {cut off here\n\n@article{b,\n  title = {Still read}\n}\n";
        let e = parse_bibtex_raw(bib);
        assert_eq!(e.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
        assert_eq!(e[0].get("title"), "Unfinished");
        assert_eq!(e[0].raw, "@article{a,\n  title = {Unfinished},\n  abstract = {cut off here");
        assert_eq!(e[0].get_raw("title").as_deref(), Some("Unfinished"));
        assert_eq!(e[1].get("title"), "Still read");
        // an unescaped extra brace the same way
        let bib = "@article{a, title = {T}, note = {x {y}\n@article{b, title = {B}}\n";
        assert_eq!(titles(bib), vec!["T", "B"]);
    }

    #[test]
    fn valid_files_read_as_before() {
        // nested braces, escaped braces that balance, a (…) entry, @string and #, a comment
        // between entries, two entries on one line, and a value with a line starting "@word{"
        let bib = r#"@string{jn = "Journal of Tests"}
% exported by hand
@article{a,
  title = {{The {DNA} of {\"o}ld} models \{x\}},
  journal = jn # { Letters},
  abstract = {Sets \{a, b\} and {nested {deep}} text}
}
not an entry, just text
@book(b, title = {Round (brackets)}, year = 2001)
@misc{c, title={C}} @misc{d, title={D}}
@misc{e, title = {E}, note = {see
@misc{f, title = {inside}}
}}
@comment{jabref-meta: databaseType:bibtex;}
"#;
        let e = parse_bibtex_raw(bib);
        assert_eq!(e.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c", "d", "e"]);
        assert!(e.iter().all(|e| !e.escapes && !e.unclosed));
        assert_eq!(e[0].get("journal"), "Journal of Tests Letters");
        assert_eq!(e[0].get_raw("title").as_deref(), Some(r#"{The {DNA} of {\"o}ld} models \{x\}"#));
        assert_eq!(e[0].get_raw("abstract").as_deref(), Some(r"Sets \{a, b\} and {nested {deep}} text"));
        assert_eq!(e[1].get("title"), "Round (brackets)");
        assert_eq!(e[1].get("year"), "2001");
        assert_eq!(e[3].raw, "@misc{d, title={D}}");
        assert!(e[4].get("note").contains("inside"));
        assert_eq!(bibtex_entry_lines(bib), 5);
    }
}
