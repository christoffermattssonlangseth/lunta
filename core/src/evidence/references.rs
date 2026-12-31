//! **Reading lists and reference imports** (lunta-mcp's `reconcile_reading_list` and
//! `import_references`).
//!
//! - [`Library::reconcile_reading_list`]: a list a supervisor hands out (DOIs, PubMed IDs, arXiv
//!   ids, titles or whole references) against the library, or one collection: which are there,
//!   which are missing, where the library has another version (the preprint of an assigned
//!   paper, or the published version of an assigned preprint), and which match more than one
//!   paper. Local only. Only the papers on the list are named, never anything else in the library.
//! - [`plan_import`]: what importing a reference list (pasted, BibTeX or RIS) would do, before it is
//!   done: each reference found in the library first; else by the details the file gives; else, for
//!   a pasted reference without them, looked up (`lookup`, Crossref in the server: the reference's
//!   own text is sent, nothing else). Duplicates in the list are counted once.

use crate::checks::{self, refcheck};
use crate::evidence::bibsync::KeyPaper;
use crate::evidence::manuscript::ReferenceMatcher;
use crate::model::*;
use crate::{metadata, Library};
use serde::Serialize;
use std::collections::HashMap;

/// An item of a reading list: its identifiers, title or the reference as written.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct ListItem {
    /// As given.
    pub input: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doi: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pmid: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pmcid: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub arxiv: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub year: String,
}

fn arxiv_id(s: &str) -> Option<String> {
    super::re!(r"(?i)(?:arxiv[:./\s]*(?:abs/|pdf/)?)?\b(\d{4}\.\d{4,5})(?:v\d+)?\b").captures(s).map(|c| c[1].to_string())
}

impl ListItem {
    /// One line of a list: a DOI, "PMID: 123" or a bare PubMed number, a PMCID, an arXiv id, or
    /// a reference (its DOI or arXiv id taken out of it when it has one).
    pub fn parse(s: &str) -> ListItem {
        let t = s.trim();
        let mut it = ListItem { input: t.to_string(), ..Default::default() };
        if let Some(d) = metadata::doi_in(t) {
            it.doi = metadata::normalize_doi(&d);
        } else if let Some(c) = super::re!(r"(?i)\bPMC\s*(\d{4,9})\b").captures(t) {
            it.pmcid = format!("PMC{}", &c[1]);
        } else if let Some(c) = super::re!(r"(?i)^(?:pmid:?\s*)?(\d{5,9})$|(?i)\bpmid:?\s*(\d{5,9})\b").captures(t) {
            it.pmid = c.get(1).or(c.get(2)).unwrap().as_str().to_string();
        } else if t.to_lowercase().contains("arxiv") || super::re!(r"^\d{4}\.\d{4,5}(v\d+)?$").is_match(t) {
            it.arxiv = arxiv_id(t).unwrap_or_default();
        }
        it
    }

    /// An item given as fields (a JSON object).
    pub fn from_fields(doi: &str, pmid: &str, pmcid: &str, arxiv: &str, title: &str, year: &str) -> ListItem {
        let input = [doi, pmid, pmcid, arxiv, title].iter().find(|s| !s.trim().is_empty()).map(|s| s.trim().to_string()).unwrap_or_default();
        ListItem {
            input,
            doi: metadata::normalize_doi(doi),
            pmid: pmid.trim().trim_start_matches(|c: char| !c.is_ascii_digit()).to_string(),
            pmcid: pmcid.trim().to_uppercase(),
            arxiv: arxiv_id(arxiv).unwrap_or_else(|| arxiv.trim().to_string()),
            title: title.trim().to_string(),
            year: year.trim().to_string(),
        }
    }

    fn has_id(&self) -> bool {
        !(self.doi.is_empty() && self.pmid.is_empty() && self.pmcid.is_empty() && self.arxiv.is_empty())
    }
}

/// The library's papers an item means (more than one: duplicates in the library, or a title
/// several papers have).
fn matches_of(papers: &[Paper], m: &ReferenceMatcher, it: &ListItem) -> Vec<Paper> {
    let low = |s: &str| s.trim().to_lowercase();
    let by = |f: &dyn Fn(&Paper) -> bool| papers.iter().filter(|p| f(*p)).cloned().collect::<Vec<_>>();
    if !it.doi.is_empty() {
        let found = by(&|p| metadata::normalize_doi(&p.meta.doi) == it.doi);
        if !found.is_empty() {
            return found;
        }
    }
    if !it.pmid.is_empty() {
        let found = by(&|p| p.meta.pmid.trim() == it.pmid);
        if !found.is_empty() {
            return found;
        }
    }
    if !it.pmcid.is_empty() {
        let found = by(&|p| low(&p.meta.pmcid) == low(&it.pmcid));
        if !found.is_empty() {
            return found;
        }
    }
    if !it.arxiv.is_empty() {
        let found = by(&|p| arxiv_id(&p.meta.arxiv).is_some_and(|a| a == it.arxiv) || p.meta.doi.to_lowercase().contains(&format!("arxiv.{}", it.arxiv)));
        if !found.is_empty() {
            return found;
        }
    }
    if !it.title.is_empty() {
        let fits = |p: &Paper| it.year.is_empty() || p.meta.year().is_empty() || p.meta.year() == it.year;
        // a title alone: papers whose DOIs differ from the item's aren't it
        return by(&|p| checks::same_title(&p.meta.title, &it.title) && fits(p) && (it.doi.is_empty() || p.meta.doi.is_empty()));
    }
    if !it.has_id() {
        if let Some((id, _)) = m.find(&it.input) {
            return by(&|p| p.id == id);
        }
    }
    vec![]
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ListPresent {
    pub item: ListItem,
    pub paper: KeyPaper,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ListAlternate {
    pub item: ListItem,
    pub paper: KeyPaper,
    /// "preprint of the assigned paper", "published version of the assigned preprint", "another
    /// version (same title, another DOI)"
    pub relation: String,
    /// With a collection: whether this version is in it.
    pub in_collection: Option<bool>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ListAmbiguous {
    pub item: ListItem,
    pub papers: Vec<KeyPaper>,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct ReadingListCheck {
    /// The collection checked against ("" for the whole library).
    pub collection: String,
    pub items: usize,
    /// In the collection (or the library, without one).
    pub present: Vec<ListPresent>,
    /// In the library but not in the collection.
    pub not_in_collection: Vec<ListPresent>,
    pub missing: Vec<ListItem>,
    pub alternate_versions: Vec<ListAlternate>,
    pub ambiguous: Vec<ListAmbiguous>,
}

impl Library {
    /// A reading list against the library or the collection `collection` (an id); see the
    /// module's notes.
    pub fn reconcile_reading_list(&self, items: &[ListItem], collection: Option<&PaperCollection>) -> ReadingListCheck {
        let papers = self.full_papers(PaperFilter::default(), SortKey::Added);
        let matcher = ReferenceMatcher::new(self);
        let updates = self.all_paper_updates();
        let in_coll = |p: &Paper| collection.map(|c| p.collections.contains(&c.id));
        let mut out = ReadingListCheck { collection: collection.map(|c| c.name.clone()).unwrap_or_default(), items: items.len(), ..Default::default() };
        for it in items {
            let found = matches_of(&papers, &matcher, it);
            match found.len() {
                1 => {
                    let p = &found[0];
                    let x = ListPresent { item: it.clone(), paper: KeyPaper::of(p) };
                    if in_coll(p) == Some(false) { out.not_in_collection.push(x) } else { out.present.push(x) }
                    continue;
                }
                n if n > 1 => {
                    // one of them in the collection: that's the one
                    if let Some(c) = collection {
                        let inside: Vec<&Paper> = found.iter().filter(|p| p.collections.contains(&c.id)).collect();
                        if inside.len() == 1 {
                            out.present.push(ListPresent { item: it.clone(), paper: KeyPaper::of(inside[0]) });
                            continue;
                        }
                    }
                    out.ambiguous.push(ListAmbiguous {
                        item: it.clone(),
                        papers: found.iter().map(KeyPaper::of).collect(),
                        why: if it.has_id() { format!("{n} papers in the library have this identifier (duplicates: Tidy Up can merge them)") } else { format!("{n} papers in the library have this title") },
                    });
                    continue;
                }
                _ => {}
            }
            // another version: the checks link a preprint to its published version
            let mut alt: Vec<(Paper, &str)> = vec![];
            if !it.doi.is_empty() {
                for p in &papers {
                    let Some(u) = updates.get(&p.id) else { continue };
                    let is = |v: &Option<crate::checks::PublishedVersion>| v.as_ref().is_some_and(|v| metadata::normalize_doi(&v.doi) == it.doi);
                    if is(&u.published) || is(&u.linked) {
                        alt.push((p.clone(), "preprint of the assigned paper"));
                    } else if u.preprint.as_ref().is_some_and(|m| metadata::normalize_doi(&m.doi) == it.doi) {
                        alt.push((p.clone(), "published version of the assigned preprint"));
                    }
                }
            }
            if alt.is_empty() && !it.title.is_empty() {
                for p in papers.iter().filter(|p| checks::same_title(&p.meta.title, &it.title)) {
                    alt.push((p.clone(), "another version (the same title, another DOI)"));
                }
            }
            if alt.is_empty() {
                out.missing.push(it.clone());
            }
            for (p, relation) in alt {
                out.alternate_versions.push(ListAlternate { item: it.clone(), paper: KeyPaper::of(&p), relation: relation.into(), in_collection: in_coll(&p) });
            }
        }
        out
    }
}

// ---------------------------------------------------------------- importing a reference list

/// A reference that would be added, with the details it would be added with.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PlannedAdd {
    pub input: String,
    pub title: String,
    pub authors: String,
    pub year: String,
    pub doi: String,
    /// "the file's details", "the DOI in the reference", "Crossref"
    pub found_by: String,
    #[serde(skip)]
    pub meta: PaperMeta,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct AlreadyThere {
    pub input: String,
    pub paper: KeyPaper,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct NotFoundRef {
    pub input: String,
    pub why: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct DuplicateRef {
    pub input: String,
    /// The reference earlier in the list that is the same work.
    pub same_as: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct ImportPlan {
    /// References in the list, and the ones this plan covers (`offset`.., at most `limit`).
    pub total: usize,
    pub offset: usize,
    pub next_offset: Option<usize>,
    pub would_add: Vec<PlannedAdd>,
    pub already_in_library: Vec<AlreadyThere>,
    pub not_found: Vec<NotFoundRef>,
    pub duplicates_merged: Vec<DuplicateRef>,
    /// How many references were looked up outside the library.
    pub looked_up: usize,
}

fn short_authors(a: &[String]) -> String {
    match a.len() {
        0 => String::new(),
        1 => a[0].clone(),
        2 => format!("{} and {}", a[0], a[1]),
        _ => format!("{} et al.", a[0]),
    }
}

fn work_key(m: &PaperMeta) -> String {
    let d = metadata::normalize_doi(&m.doi);
    if !d.is_empty() {
        return format!("doi:{d}");
    }
    let t = checks::title_words(&m.title).concat();
    if t.len() >= 12 { format!("title:{t}") } else { String::new() }
}

/// A pasted reference looked up outside the library: its details (None: no clear match).
pub type Lookup<'a> = &'a dyn Fn(&str) -> std::result::Result<Option<PaperMeta>, String>;

/// What importing `text` (a pasted list, BibTeX or RIS) would do, for references `offset`.. (at
/// most `limit`); see the module's notes. Nothing is changed.
pub fn plan_import(lib: &Library, text: &str, offset: usize, limit: usize, lookup: Lookup) -> ImportPlan {
    let refs = refcheck::parse_input(text);
    let total = refs.len();
    let offset = offset.min(total);
    let end = (offset + limit).min(total);
    let mut plan = ImportPlan { total, offset, next_offset: (end < total).then_some(end), ..Default::default() };
    let matcher = ReferenceMatcher::new(lib);
    let mut seen: HashMap<String, String> = HashMap::new();
    let in_library = |m: &PaperMeta| -> Option<Paper> {
        let id = lib.match_cited_papers(vec![m.clone()]).pop().map(|c| c.paper_id).filter(|i| !i.is_empty())?;
        lib.paper(id)
    };
    for r in &refs[offset..end] {
        let input = r.text.trim().to_string();
        let mut dup = |m: &PaperMeta, plan: &mut ImportPlan| -> bool {
            let k = work_key(m);
            if k.is_empty() {
                return false;
            }
            if let Some(first) = seen.get(&k) {
                plan.duplicates_merged.push(DuplicateRef { input: input.clone(), same_as: first.clone() });
                return true;
            }
            seen.insert(k, input.clone());
            false
        };
        // the details the file gives
        if let Some(meta) = r.meta.as_ref().filter(|m| !m.title.trim().is_empty() || !m.doi.trim().is_empty()) {
            if dup(meta, &mut plan) {
                continue;
            }
            match in_library(meta) {
                Some(p) => plan.already_in_library.push(AlreadyThere { input, paper: KeyPaper::of(&p) }),
                None => plan.would_add.push(PlannedAdd {
                    input,
                    title: meta.title.clone(),
                    authors: short_authors(&meta.authors),
                    year: meta.year(),
                    doi: meta.doi.clone(),
                    found_by: "the file's details".into(),
                    meta: meta.clone(),
                }),
            }
            continue;
        }
        if input.split_whitespace().count() < 2 && metadata::doi_in(&input).is_none() {
            plan.not_found.push(NotFoundRef { input, why: "not a reference (too short)".into() });
            continue;
        }
        // a pasted reference: in the library by its DOI or its title, first author and year
        if let Some((id, _)) = matcher.find(&input) {
            if let Some(p) = lib.paper(id) {
                if !dup(&p.meta, &mut plan) {
                    plan.already_in_library.push(AlreadyThere { input, paper: KeyPaper::of(&p) });
                }
                continue;
            }
        }
        plan.looked_up += 1;
        match lookup(&input) {
            Ok(Some(meta)) => {
                if dup(&meta, &mut plan) {
                    continue;
                }
                match in_library(&meta) {
                    Some(p) => plan.already_in_library.push(AlreadyThere { input, paper: KeyPaper::of(&p) }),
                    None => {
                        let by = if metadata::doi_in(&input).is_some() { "the DOI in the reference" } else { "Crossref" };
                        plan.would_add.push(PlannedAdd { title: meta.title.clone(), authors: short_authors(&meta.authors), year: meta.year(), doi: meta.doi.clone(), found_by: by.into(), meta, input });
                    }
                }
            }
            Ok(None) => plan.not_found.push(NotFoundRef { input, why: "no clear match on Crossref: add it by its DOI".into() }),
            Err(e) => plan.not_found.push(NotFoundRef { input, why: format!("couldn't be looked up: {e}") }),
        }
    }
    plan
}
