//! **A manuscript's bibliography and its citation keys** (lunta-mcp's `sync_bibliography` and
//! `audit_cite_keys`), for an agent writing with the researcher in a LaTeX, Quarto or Markdown
//! repository.
//!
//! - [`Library::sync_bibliography`]: the .bib (or CSL-JSON) text for the keys a draft cites, with
//!   the library's fixed keys, and what needs the writer's eye: keys with no paper (and the papers
//!   they may mean), entries of the project's .bib that differ from the library's record, entries
//!   no longer cited, and cited papers that were retracted. Nothing is written anywhere: the agent
//!   writes the file in its own workspace.
//! - [`Library::audit_cite_keys`]: which paper each key means, the library's and the .bib's
//!   identities compared independently (a library key that the project's .bib gives to another
//!   DOI is a conflict, never resolved here), keys neither knows, and two keys for one work.
//!
//! Local only: the library and the text given, no network. Papers kept away from AI aren't
//! there for an agent: their keys read as unknown.

use crate::checks::{self, NoticeLevel};
use crate::evidence::manuscript::{self, CiteRef, Format};
use crate::import::{parse_bibtex_raw, RawBibEntry};
use crate::model::*;
use crate::{metadata, Library};
use serde::Serialize;
use std::collections::HashSet;

/// A library paper, as these reports name it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyPaper {
    pub id: String,
    pub cite_key: String,
    pub title: String,
    /// "Smith et al. 2019"
    pub label: String,
    pub doi: String,
}

impl KeyPaper {
    pub fn of(p: &Paper) -> Self {
        KeyPaper { id: p.id.clone(), cite_key: p.cite_key.clone(), title: p.meta.title.clone(), label: crate::outline::author_year(&p.meta), doi: p.meta.doi.clone() }
    }
}

/// A paper a key with no paper may mean, and why.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyCandidate {
    pub paper: KeyPaper,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct MissingKey {
    pub key: String,
    /// The project's .bib has an entry for it (kept in the bibliography as written).
    pub in_file: bool,
    pub candidates: Vec<KeyCandidate>,
}

/// A field of the project's .bib entry that differs from the library's record.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ChangedField {
    pub key: String,
    pub field: String,
    pub in_file: String,
    pub in_library: String,
}

/// A cited paper with an editorial notice (Lunta's checks).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FlaggedKey {
    pub key: String,
    pub paper_id: String,
    pub title: String,
    /// "retracted", "concern" or "corrected"
    pub status: String,
    pub headline: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct BibSync {
    /// "bibtex" or "csl-json"
    pub format: String,
    /// The entries for the cited keys: the library's, then the project file's own entries for
    /// keys the library doesn't have (so writing this over the file loses none of them).
    pub bibliography: String,
    /// Cited keys with a library paper (its entry is the library's).
    pub from_library: Vec<String>,
    /// Cited keys with no library paper whose entry is the project file's, as written.
    pub kept_from_file: Vec<String>,
    pub missing: Vec<MissingKey>,
    pub changed: Vec<ChangedField>,
    /// Keys in the project's .bib that the draft doesn't cite (still in the file; left out here).
    pub unused: Vec<String>,
    pub retracted: Vec<FlaggedKey>,
    /// Expressions of concern and corrections.
    pub other_notices: Vec<FlaggedKey>,
    /// Cited keys not fixed yet in the library (they could still change when details are
    /// edited): `Library::fix_cite_keys` fixes them; this doesn't.
    pub keys_not_fixed: Vec<String>,
}

/// What a .bib entry says the work is.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FileEntry {
    pub title: String,
    pub doi: String,
    pub year: String,
    pub first_author: String,
}

impl FileEntry {
    fn of(e: &RawBibEntry) -> Self {
        let first = e.get("author").split(" and ").next().map(|a| crate::family_name(a.trim().to_string())).unwrap_or_default();
        FileEntry { title: clean(&e.get("title")), doi: metadata::normalize_doi(&e.get("doi")), year: entry_year(e), first_author: first }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyMatch {
    pub key: String,
    pub paper: KeyPaper,
    /// "citation key and DOI", "citation key and title", "citation key (no .bib entry)"
    pub by: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyConflict {
    pub key: String,
    /// The library's paper with this key.
    pub library: KeyPaper,
    /// The project's .bib entry with this key.
    pub file: FileEntry,
    /// The library paper the .bib entry describes, if the library has it (under another key).
    pub file_in_library: Option<KeyPaper>,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyMissing {
    pub key: String,
    pub file: Option<FileEntry>,
    /// The work the .bib entry describes, in the library under another key.
    pub in_library_as: Option<KeyPaper>,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyDuplicate {
    pub keys: Vec<String>,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct KeyAudit {
    pub matched: Vec<KeyMatch>,
    pub conflicts: Vec<KeyConflict>,
    pub missing: Vec<KeyMissing>,
    pub duplicates: Vec<KeyDuplicate>,
}

/// The citation keys a manuscript cites (LaTeX `\cite{…}`, Pandoc `[@key]`), in order, each
/// once (case aside). `format` None: told from the text.
pub fn cited_keys(text: &str, format: Option<Format>) -> Vec<String> {
    let m = manuscript::parse(text, format.unwrap_or_else(|| Format::guess(text)));
    let keys = m.claims.iter().flat_map(|c| c.cites.iter()).filter_map(|r| match r {
        CiteRef::Key(k) => Some(k.clone()),
        _ => None,
    });
    unique(keys)
}

fn unique(keys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    keys.into_iter().map(|k| k.trim().to_string()).filter(|k| !k.is_empty() && seen.insert(k.to_lowercase())).collect()
}

fn clean(s: &str) -> String {
    s.replace(['{', '}'], "").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn entry_year(e: &RawBibEntry) -> String {
    let y = e.get("year");
    if !y.trim().is_empty() {
        return y.trim().chars().take(4).collect();
    }
    e.get("date").trim().chars().take(4).collect()
}

fn entry_for<'a>(entries: &'a [RawBibEntry], key: &str) -> Option<&'a RawBibEntry> {
    entries.iter().find(|e| e.key.eq_ignore_ascii_case(key))
}

fn pages(s: &str) -> String {
    s.replace("--", "-").replace(['–', '—'], "-").replace(' ', "")
}

/// Whether a .bib entry and a library record are one work, and if not, why.
fn same_work(p: &PaperMeta, e: &RawBibEntry) -> std::result::Result<&'static str, String> {
    let (pd, ed) = (metadata::normalize_doi(&p.doi), metadata::normalize_doi(&e.get("doi")));
    if !pd.is_empty() && !ed.is_empty() {
        return if pd == ed { Ok("citation key and DOI") } else { Err(format!("the .bib entry's DOI is {ed}, the library paper's {pd}")) };
    }
    let et = clean(&e.get("title"));
    if et.is_empty() || p.title.trim().is_empty() {
        return Ok("citation key (no title to compare)");
    }
    if checks::same_title(&p.title, &et) || checks::title_similarity(&p.title, &et) >= 0.85 {
        Ok("citation key and title")
    } else {
        Err(format!("the titles differ: “{et}” in the .bib, “{}” in the library", p.title))
    }
}

/// The fields of a .bib entry that differ from the library's record (only where both have one).
fn changed_fields(key: &str, p: &PaperMeta, e: &RawBibEntry) -> Vec<ChangedField> {
    let mut out = vec![];
    let mut push = |field: &str, file: String, lib: String| out.push(ChangedField { key: key.to_string(), field: field.into(), in_file: file, in_library: lib });
    let et = clean(&e.get("title"));
    if !et.is_empty() && !p.title.is_empty() && checks::title_words(&et) != checks::title_words(&p.title) {
        push("title", et, p.title.clone());
    }
    let ea: Vec<String> = e.get("author").split(" and ").map(|a| a.trim()).filter(|a| !a.is_empty() && *a != "others").map(checks::family_key).collect();
    let pa: Vec<String> = p.authors.iter().map(|a| checks::family_key(a)).collect();
    // a list cut short with "and others" agrees with the start of the record's
    let cut = e.get("author").to_lowercase().trim_end().ends_with("and others");
    let authors_differ = !ea.is_empty() && !pa.is_empty() && if cut { !pa.starts_with(&ea) } else { ea != pa };
    if authors_differ {
        push("author", e.get("author"), p.authors.join(" and "));
    }
    let ey = entry_year(e);
    if !ey.is_empty() && !p.year().is_empty() && ey != p.year() {
        push("year", ey, p.year());
    }
    let (pd, ed) = (metadata::normalize_doi(&p.doi), metadata::normalize_doi(&e.get("doi")));
    if !pd.is_empty() && !ed.is_empty() && pd != ed {
        push("doi", ed, pd);
    }
    let ej = clean(&e.get(if e.get("journal").is_empty() { "booktitle" } else { "journal" }));
    if !ej.is_empty() && !p.journal.is_empty() && !checks::same_venue(&ej, &p.journal) {
        push("journal", ej, p.journal.clone());
    }
    for (field, lib) in [("volume", &p.volume), ("number", &p.issue)] {
        let f = e.get(field).trim().to_string();
        if !f.is_empty() && !lib.trim().is_empty() && f != lib.trim() {
            push(field, f, lib.trim().to_string());
        }
    }
    let ep = e.get("pages");
    if !ep.trim().is_empty() && !p.pages.trim().is_empty() && pages(&ep) != pages(&p.pages) {
        push("pages", ep.trim().to_string(), p.pages.trim().to_string());
    }
    out
}

impl Library {
    /// The library paper with this citation key (case aside), if any.
    fn paper_for_key(&self, key: &str) -> Option<Paper> {
        self.papers_for_keys(&[key.to_string()], "").into_iter().next().filter(|i| !i.is_empty()).and_then(|id| self.paper(id))
    }

    /// The papers a key with no paper may mean: the work its .bib entry describes (by DOI or
    /// title), then the library's papers by the author and year the key spells
    /// ("smith2019deep"), best first.
    fn key_candidates(&self, key: &str, entry: Option<&RawBibEntry>) -> Vec<KeyCandidate> {
        let mut out: Vec<KeyCandidate> = vec![];
        if let Some(p) = entry.and_then(|e| self.find_cited(e.get("doi"), clean(&e.get("title")))) {
            out.push(KeyCandidate { paper: KeyPaper::of(&p), why: "the .bib entry's DOI or title (the library has it under another key)".into() });
        }
        let cite = crate::placeholders::key_cite(key);
        if !cite.surnames.is_empty() && !cite.year.is_empty() {
            for c in self.suggest_citation(cite, false).candidates.into_iter().filter(|c| !c.paper_id.is_empty() && c.confidence >= 0.4) {
                if out.len() >= 3 {
                    break;
                }
                if out.iter().any(|o| o.paper.id == c.paper_id) {
                    continue;
                }
                if let Some(p) = self.paper(c.paper_id.clone()) {
                    out.push(KeyCandidate { paper: KeyPaper::of(&p), why: format!("the author and year in the key (fit {:.0}%)", c.confidence * 100.0) });
                }
            }
        }
        out
    }

    /// The bibliography for the keys a draft cites (see the module's notes). `bib`: the project's
    /// .bib text ("" when there is none); `csl`: CSL-JSON instead of BibTeX. Writes nothing: the
    /// keys are as they are now, those not fixed yet listed in `keys_not_fixed`.
    pub fn sync_bibliography(&self, keys: &[String], bib: &str, csl: bool) -> BibSync {
        let keys = unique(keys.iter().cloned());
        let entries = if bib.trim().is_empty() { vec![] } else { parse_bibtex_raw(bib) };
        let mut out = BibSync { format: if csl { "csl-json" } else { "bibtex" }.into(), ..Default::default() };
        let mut ids: Vec<String> = vec![];
        let mut kept: Vec<&RawBibEntry> = vec![];
        for key in &keys {
            let entry = entry_for(&entries, key);
            match self.paper_for_key(key) {
                Some(p) => {
                    if let Some(e) = entry {
                        out.changed.extend(changed_fields(key, &p.meta, e));
                    }
                    if let Some(u) = self.paper_updates(p.id.clone()) {
                        let status = match checks::updates_level(u.clone()) {
                            NoticeLevel::Retracted => Some("retracted"),
                            NoticeLevel::Concern => Some("concern"),
                            NoticeLevel::Corrected => Some("corrected"),
                            NoticeLevel::None => None,
                        };
                        if let Some(s) = status {
                            let f = FlaggedKey { key: key.clone(), paper_id: p.id.clone(), title: p.meta.title.clone(), status: s.into(), headline: checks::updates_headline(u) };
                            if s == "retracted" { out.retracted.push(f) } else { out.other_notices.push(f) }
                        }
                    }
                    if !ids.contains(&p.id) {
                        ids.push(p.id.clone());
                    }
                    out.from_library.push(key.clone());
                }
                None => {
                    if let Some(e) = entry {
                        kept.push(e);
                        out.kept_from_file.push(key.clone());
                    }
                    out.missing.push(MissingKey { key: key.clone(), in_file: entry.is_some(), candidates: self.key_candidates(key, entry) });
                }
            }
        }
        let cited: HashSet<String> = keys.iter().map(|k| k.to_lowercase()).collect();
        out.unused = unique(entries.iter().filter(|e| !cited.contains(&e.key.to_lowercase())).map(|e| e.key.clone()));
        let unfixed = self.unfixed_cite_keys(&ids);
        out.keys_not_fixed = ids.iter().filter(|i| unfixed.contains(i)).filter_map(|i| self.paper(i.clone())).map(|p| p.cite_key).collect();
        out.bibliography = if csl {
            let mut items: Vec<serde_json::Value> = ids.iter().filter_map(|i| self.paper(i.clone())).map(|p| crate::csl::csl_json(&p, &p.cite_key)).collect();
            for e in &kept {
                let meta = crate::import::entry_from_bib(&e.kind, &e.fields).meta;
                items.push(crate::csl::csl_json(&crate::cited_paper(&e.key, meta), &e.key));
            }
            serde_json::to_string_pretty(&items).unwrap_or_default()
        } else {
            let mut s = if ids.is_empty() { String::new() } else { self.bibtex_preview(ids) };
            for e in &kept {
                if !s.is_empty() && !s.ends_with("\n\n") {
                    s.push_str(if s.ends_with('\n') { "\n" } else { "\n\n" });
                }
                s.push_str(e.raw.trim());
                s.push('\n');
            }
            s
        };
        out
    }

    /// Which paper each key means (see the module's notes). `keys` empty: every key of `bib`.
    pub fn audit_cite_keys(&self, keys: &[String], bib: &str) -> KeyAudit {
        let entries = if bib.trim().is_empty() { vec![] } else { parse_bibtex_raw(bib) };
        let keys = if keys.is_empty() { unique(entries.iter().map(|e| e.key.clone())) } else { unique(keys.iter().cloned()) };
        let mut out = KeyAudit::default();
        // the work each key means, for keys meaning one work: library id, else the .bib's DOI
        let mut identity: Vec<(String, String, String)> = vec![];
        for key in &keys {
            let entry = entry_for(&entries, key);
            let file_in_library = entry.and_then(|e| self.find_cited(e.get("doi"), clean(&e.get("title"))));
            match (self.paper_for_key(key), entry) {
                (Some(p), None) => {
                    identity.push((key.clone(), format!("paper:{}", p.id), p.meta.title.clone()));
                    out.matched.push(KeyMatch { key: key.clone(), paper: KeyPaper::of(&p), by: if bib.trim().is_empty() { "citation key" } else { "citation key (the .bib has no entry for it)" }.into() });
                }
                (Some(p), Some(e)) => match same_work(&p.meta, e) {
                    Ok(by) => {
                        identity.push((key.clone(), format!("paper:{}", p.id), p.meta.title.clone()));
                        out.matched.push(KeyMatch { key: key.clone(), paper: KeyPaper::of(&p), by: by.into() });
                    }
                    Err(why) => out.conflicts.push(KeyConflict {
                        key: key.clone(),
                        library: KeyPaper::of(&p),
                        file: FileEntry::of(e),
                        file_in_library: file_in_library.filter(|o| o.id != p.id).map(|o| KeyPaper::of(&o)),
                        why: format!("{why}: the library's key and the project's .bib mean different works; ask which is meant"),
                    }),
                },
                (None, Some(e)) => {
                    let f = FileEntry::of(e);
                    match &file_in_library {
                        Some(o) => identity.push((key.clone(), format!("paper:{}", o.id), o.meta.title.clone())),
                        None if !f.doi.is_empty() => identity.push((key.clone(), format!("doi:{}", f.doi), f.title.clone())),
                        None => {}
                    }
                    let why = match &file_in_library {
                        Some(o) => format!("no library paper has this key; the .bib entry's work is in the library as {}", o.cite_key),
                        None => "no library paper has this key, and the .bib entry's work isn't in the library".into(),
                    };
                    out.missing.push(KeyMissing { key: key.clone(), file: Some(f), in_library_as: file_in_library.map(|o| KeyPaper::of(&o)), why });
                }
                (None, None) => out.missing.push(KeyMissing {
                    key: key.clone(),
                    file: None,
                    in_library_as: None,
                    why: if bib.trim().is_empty() { "no library paper has this key (pass the .bib to compare)".into() } else { "neither the library nor the .bib has this key".into() },
                }),
            }
        }
        // the .bib gives one key two entries
        for key in &keys {
            let n = entries.iter().filter(|e| e.key.eq_ignore_ascii_case(key)).count();
            if n > 1 {
                out.duplicates.push(KeyDuplicate { keys: vec![key.clone()], why: format!("the .bib has {n} entries with this key (BibTeX uses the first)") });
            }
        }
        // two keys, one work
        let mut done: HashSet<String> = HashSet::new();
        for (i, (_, id, title)) in identity.iter().enumerate() {
            if !done.insert(id.clone()) {
                continue;
            }
            let same: Vec<String> = identity[i..].iter().filter(|(_, x, _)| x == id).map(|(k, _, _)| k.clone()).collect();
            if same.len() > 1 {
                let what = if let Some(d) = id.strip_prefix("doi:") { format!("DOI {d}") } else { format!("“{title}”") };
                out.duplicates.push(KeyDuplicate { keys: same, why: format!("these keys are one work ({what}): the bibliography would list it twice") });
            }
        }
        out
    }
}
