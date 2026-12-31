//! **Tidy the Library**: suggestions to approve, one by one or all at once. Lunta proposes, the
//! researcher decides: nothing here changes the library until a suggestion is applied, and then
//! through the change log like any other edit (synced; tags, folders and DOIs can be undone with
//! the `TidyChange` an apply returns).
//!
//! - [`duplicates`]: papers in the library twice (same DOI; same title, first author and year,
//!   allowing small differences; a preprint and its published version). `merge_papers` folds them
//!   into one. A preprint whose published version is *not* in the library is pointed to the
//!   checks' "Switch to the Published Version" (`use_published_version`), not duplicated here.
//! - Missing details: no DOI ([`doi`]: arXiv's own, else Crossref with the title, year and
//!   first-author guard), no PDF (the apps' Find PDF), no reading view (Make Missing Reading Views).
//! - [`groups`]: topics to make into tags or folders (the on-device model when there is one, else
//!   shared terms and journals), and existing tags for untagged papers.
//!
//! The prompts and heuristics are here so every app proposes the same: the Apple apps give
//! `ModelPrompt` to their model and hand the answer back (`tidy_groups_from_answer`); the
//! desktop and Android apps can do the same with `AiEngine` (or `tidy_topics_with_model`).

pub mod doi;
pub mod duplicates;
pub mod groups;
pub(crate) mod text;
#[cfg(test)]
mod tests;

use crate::checks::net::Net;
use crate::checks::refcheck::{say, with_live_net};
use crate::model::*;
use crate::store::OpKind;
use crate::{Library, ProgressListener};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// A paper whose details look wrong, and how (`detail_problems`).
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct DetailIssue {
    pub paper_id: String,
    pub problems: Vec<String>,
}

/// What looks wrong with a paper's details, as Tidy's Details list says it (the Apple apps'
/// `LibraryModel.problems`, Cleanup.swift): "no title", "title looks wrong", "title is the journal
/// name", "title is a file name", "no authors", "authors look wrong", "no year". Empty: nothing.
pub fn detail_problems(m: &PaperMeta) -> Vec<String> {
    let mut out: Vec<&str> = vec![];
    let title = m.title.trim();
    let bad_author = |a: &String| {
        let t = a.trim();
        t.chars().count() < 3 || t.chars().all(|c| c.is_numeric() || c.is_ascii_punctuation() || c == ' ')
    };
    let bad_authors = m.authors.is_empty() || m.authors.iter().any(bad_author);
    if title.is_empty() {
        out.push("no title");
    } else if title.chars().count() < 16 && title.split_whitespace().count() <= 2 && bad_authors {
        // a one- or two-word title is fine ("Hyperagents") unless the authors are wrong too
        out.push("title looks wrong");
    } else if !m.journal.is_empty() && title.to_lowercase() == m.journal.trim().to_lowercase() {
        out.push("title is the journal name");
    } else if title.to_lowercase().ends_with(".pdf") || regex::Regex::new(r"^[\w-]+_\d+").unwrap().is_match(title) {
        out.push("title is a file name");
    }
    if m.authors.is_empty() {
        out.push("no authors");
    } else if m.authors.iter().any(bad_author) {
        out.push("authors look wrong");
    }
    if m.date.trim().is_empty() {
        out.push("no year");
    }
    out.into_iter().map(String::from).collect()
}

/// Why papers look like one.
#[derive(uniffi::Enum, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateReason {
    SameDoi,
    PreprintAndPublished,
    SimilarTitle,
}

/// Papers that look like one paper.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DuplicateGroup {
    /// The ids, sorted, joined by "+": what "Not Duplicates" dismisses.
    pub key: String,
    /// The papers, the one to keep first.
    pub paper_ids: Vec<String>,
    pub reason: DuplicateReason,
    /// "Same DOI", "Same title, authors and year", "A preprint and its published version".
    pub reason_text: String,
    /// The paper to keep: the published version, else the most complete.
    pub keep: String,
    /// What merging does, for under the group.
    pub note: String,
}

/// A preprint whose published version the checks found (not in the library): offered "Switch
/// to the Published Version".
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PublishedSuggestion {
    pub paper_id: String,
    pub version: crate::checks::PublishedVersion,
}

/// Papers missing something, by what they miss (dismissed ones left out).
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MissingDetails {
    /// No DOI (not books or theses without one, nor papers whose "no DOI" was dismissed).
    pub no_doi: Vec<String>,
    /// No PDF.
    pub no_pdf: Vec<String>,
    /// A PDF but no reading view.
    pub no_reading_view: Vec<String>,
    /// Preprints with a published version to switch to.
    pub published: Vec<PublishedSuggestion>,
}

/// A DOI found for a paper that has none.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DoiSuggestion {
    pub paper_id: String,
    pub doi: String,
    /// The record it comes from (its title, authors, journal, year to show; empty fields of the
    /// paper are filled from it).
    pub found: PaperMeta,
    /// "Crossref" or "arXiv".
    pub source: String,
    /// Another paper in the library already has this DOI (then it's a duplicate to merge).
    pub duplicate_of: Option<String>,
}

#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DoiReport {
    pub suggestions: Vec<DoiSuggestion>,
    /// Papers nothing was plainly found for.
    pub not_found: Vec<String>,
    /// Services that couldn't be asked.
    pub errors: Vec<String>,
}

/// A tag or folder to make: its name and the papers it would hold.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GroupProposal {
    /// "Spatial transcriptomics" (the researcher may rename it before creating it).
    pub name: String,
    pub paper_ids: Vec<String>,
    /// Why: "“spatial transcriptomic” in their titles, keywords or abstracts", "papers in this
    /// journal", "proposed by the on-device model".
    pub why: String,
    pub by_model: bool,
}

/// An existing tag for an untagged paper.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TagSuggestion {
    pub paper_id: String,
    pub tag: String,
    /// "shares “cortex”, “interneuron” with 6 papers tagged Neuroscience".
    pub because: String,
    pub score: f64,
}

/// What to give a model: the instructions, the prompt, how long the answer may be, and the
/// paper (or highlight) ids the prompt's numbers stand for.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ModelPrompt {
    pub instructions: String,
    pub prompt: String,
    pub max_tokens: u32,
    /// Number n in the prompt is ids[n - 1].
    pub ids: Vec<String>,
}

/// Everything Tidy Library suggests that needs no network (DOIs are looked up on request).
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TidyReport {
    pub duplicates: Vec<DuplicateGroup>,
    pub missing: MissingDetails,
    /// Topics found without a model (the apps ask the model when there is one).
    pub topics: Vec<GroupProposal>,
    pub tag_suggestions: Vec<TagSuggestion>,
    /// Papers in the library.
    pub papers: u32,
}

#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TagMark {
    pub paper_id: String,
    pub tag: String,
}

#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FolderMark {
    pub collection: String,
    pub paper_id: String,
}

#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MetaBefore {
    pub paper_id: String,
    pub meta: PaperMeta,
    /// The DOI the change set (undo only restores the paper while it still has it).
    pub doi_set: String,
}

/// What an apply did, to undo it.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TidyChange {
    /// "Added the tag Spatial transcriptomics to 34 papers."
    pub summary: String,
    pub tags: Vec<TagMark>,
    pub members: Vec<FolderMark>,
    pub created_folders: Vec<String>,
    pub metas: Vec<MetaBefore>,
}

/// The answer without a thinking trace (Qwen3's `<think>…</think>`).
pub(crate) fn without_thinking(raw: &str) -> String {
    match (raw.find("<think>"), raw.find("</think>")) {
        (Some(_), Some(end)) => raw[end + "</think>".len()..].trim_start().to_string(),
        (Some(_), None) => String::new(),
        _ => raw.to_string(),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Works that often have no DOI and needn't be nagged about: books, theses, standards, reports
/// without a publisher's DOI… only articles, conference papers, chapters and preprints are listed.
fn wants_doi(m: &PaperMeta) -> bool {
    use crate::worktype::Kind;
    matches!(crate::worktype::kind(m), Kind::Article | Kind::Conference | Kind::Chapter | Kind::Preprint | Kind::Other) && !m.title.trim().is_empty()
}

/// The two files have the same bytes.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) if x.len() == y.len() => match (std::fs::read(a), std::fs::read(b)) {
            (Ok(d), Ok(e)) => d == e,
            _ => false,
        },
        _ => false,
    }
}

/// Why a file to copy into the paper kept can't be: its path (from the paper's folder) in each.
enum CopyProblem {
    /// iCloud hasn't downloaded it, or it is only in the Google Drive folder (synced on demand).
    NotHere(String),
    /// A symbolic link: what it points to may be anywhere, so it isn't followed.
    Link(String),
    /// It can't be read or written, or the copy read back isn't the same.
    Failed(String, String),
}

/// Copies `from` (a file or a folder in a paper's folder, `rel` its path there) to `to`, which
/// doesn't exist yet, and reads every copied file back to compare it. Hidden files in folders
/// are left out, as before, but an iCloud placeholder (".name.icloud") stops the copy: that
/// file isn't on this device. Links are never followed.
fn copy_checked(from: &std::path::Path, to: &std::path::Path, rel: &str) -> std::result::Result<(), CopyProblem> {
    let failed = |e: std::io::Error| CopyProblem::Failed(rel.to_string(), e.to_string());
    let m = std::fs::symlink_metadata(from).map_err(failed)?;
    if m.file_type().is_symlink() {
        return Err(CopyProblem::Link(rel.to_string()));
    }
    if m.is_dir() {
        std::fs::create_dir(to).map_err(failed)?;
        let mut entries: Vec<std::fs::DirEntry> = std::fs::read_dir(from).map_err(failed)?.collect::<std::io::Result<_>>().map_err(failed)?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(real) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) {
                return Err(CopyProblem::NotHere(format!("{rel}/{real}")));
            }
            if name.starts_with('.') {
                continue;
            }
            copy_checked(&e.path(), &to.join(&name), &format!("{rel}/{name}"))?;
        }
        return Ok(());
    }
    if !m.is_file() {
        return Err(CopyProblem::Failed(rel.to_string(), "not a file".into()));
    }
    std::fs::copy(from, to).map_err(failed)?;
    if !same_file(from, to) {
        return Err(CopyProblem::Failed(rel.to_string(), "the copy isn't the same as the file".into()));
    }
    Ok(())
}

/// True if `p` is a symbolic link.
fn is_link(p: &std::path::Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

fn dismissed_file(cache: &std::path::Path) -> PathBuf {
    cache.join("tidy").join("dismissed.json")
}

impl Library {
    fn all_papers(&self) -> Vec<Paper> {
        self.full_papers(PaperFilter::default(), SortKey::Added)
    }

    /// The papers whose details look wrong (`detail_problems`), newest first: (id, problems).
    pub fn detail_issues(&self) -> Vec<DetailIssue> {
        self.all_papers()
            .into_iter()
            .filter_map(|p| {
                let problems = detail_problems(&p.meta);
                (!problems.is_empty()).then(|| DetailIssue { paper_id: p.id, problems })
            })
            .collect()
    }

    fn dismissed(&self) -> BTreeSet<String> {
        let f = dismissed_file(&self.inner.lock().unwrap().cache);
        std::fs::read_to_string(f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn folder_names(&self) -> Vec<String> {
        self.collections().into_iter().map(|c| c.name).collect()
    }

    /// Looks up DOIs with `net` (the services, or recorded answers in tests).
    pub(crate) fn find_dois_with(&self, net: &dyn Net, ids: &[String], progress: &dyn Fn(String)) -> DoiReport {
        let papers: Vec<Paper> = if ids.is_empty() {
            let m = self.missing_details(&self.all_papers(), &self.dismissed());
            self.collect(m.no_doi)
        } else {
            self.collect(ids.to_vec())
        };
        let mut r = DoiReport::default();
        // (nothing is looked up for a paper added without online lookups)
        let todo: Vec<&Paper> = papers.iter().filter(|p| p.meta.doi.trim().is_empty() && !p.no_lookups).collect();
        for (n, p) in todo.iter().enumerate() {
            progress(format!("Looking up DOIs ({} of {})…", n + 1, todo.len()));
            match doi::find(net, &p.id, &p.meta) {
                Ok(Some(mut s)) => {
                    s.duplicate_of = self.doi_match(&s.doi, true).map(|x| x.id).filter(|x| x != &p.id);
                    r.suggestions.push(s);
                }
                Ok(None) => r.not_found.push(p.id.clone()),
                Err(e) => {
                    let m = e.to_string();
                    if !r.errors.contains(&m) {
                        r.errors.push(m);
                    }
                    r.not_found.push(p.id.clone());
                }
            }
        }
        r
    }

    fn missing_details(&self, papers: &[Paper], dismissed: &BTreeSet<String>) -> MissingDetails {
        let doi_of: BTreeSet<String> = papers.iter().map(|p| crate::metadata::normalize_doi(&p.meta.doi)).filter(|d| !d.is_empty()).collect();
        let updates = self.all_paper_updates();
        let mut m = MissingDetails::default();
        for p in papers {
            if p.no_lookups {
                // nothing is looked up for it (a DOI, a PDF, its published version); its reading
                // view is made from its own PDF
                if p.has_pdf && !p.has_epub && !dismissed.contains(&format!("epub:{}", p.id)) {
                    m.no_reading_view.push(p.id.clone());
                }
                continue;
            }
            if p.meta.doi.trim().is_empty() && wants_doi(&p.meta) && !dismissed.contains(&format!("doi:{}", p.id)) {
                m.no_doi.push(p.id.clone());
            }
            if !p.has_pdf && !dismissed.contains(&format!("pdf:{}", p.id)) {
                m.no_pdf.push(p.id.clone());
            }
            if p.has_pdf && !p.has_epub && !dismissed.contains(&format!("epub:{}", p.id)) {
                m.no_reading_view.push(p.id.clone());
            }
            if let Some(v) = updates.get(&p.id).and_then(|u| u.published.clone()) {
                // the published version already in the library is a duplicate to merge instead
                if !doi_of.contains(&crate::metadata::normalize_doi(&v.doi)) {
                    m.published.push(PublishedSuggestion { paper_id: p.id.clone(), version: v });
                }
            }
        }
        m
    }

    /// Merging needs every paper protected alike: kept away from AI, or added without online
    /// lookups, all or none of them. Else the kept paper would get the highlights, notes and files
    /// of a paper protected otherwise (a confidential manuscript's, in an unprotected paper).
    fn same_protection(&self, keep: &str, others: &[String]) -> Result<()> {
        let g = self.inner.lock().unwrap();
        let of = |id: &str| g.state.papers.get(id).map(|p| p.protection());
        let Some(want) = of(keep) else { return Err(CoreError::NotFound(keep.to_string())) };
        for o in others {
            if let Some(have) = of(o).filter(|h| *h != want) {
                let title = |id: &str| g.state.papers.get(id).map(|p| p.meta.title.clone()).unwrap_or_default();
                let (prot, plain) = if have.0 || have.1 { (o.as_str(), keep) } else { (keep, o.as_str()) };
                let what = match (g.state.papers[prot].keep_from_ai, g.state.papers[prot].no_lookups) {
                    (true, true) => "is kept away from AI and was added without online lookups",
                    (true, false) => "is kept away from AI",
                    _ => "was added without online lookups",
                };
                return Err(CoreError::Invalid(format!(
                    "These papers can't be merged: “{}” {what}, and “{}” isn't protected the same way. Merging would give its \
                     highlights, notes and files to a paper without that protection. Keep them as they are, or turn Keep Away \
                     from AI on or off for both first.",
                    title(prot),
                    title(plain)
                )));
            }
        }
        Ok(())
    }

    /// The files `merge_papers` copies into `keep`'s folder: (the other paper, file name), or why
    /// the merge can't be done. Each other copy in turn: a file (or folder) the kept paper
    /// lacks, also one given by an earlier copy, is copied, except narration made from a reading
    /// view other than the one kept, and Pencil drawings (`ink-page-N.drawing`, made on a page of
    /// the PDF) unless the PDFs are the same file; a drawing for a page the kept paper has one
    /// for too is refused unless the two are the same (they can't be merged here: PencilKit's).
    fn merge_files_plan(&self, keep: &str, others: &[String]) -> Result<Vec<(String, String)>> {
        const PDF: &str = "paper.pdf";
        const EPUB: &str = "book.epub";
        let is_ink = |n: &str| n.starts_with("ink-page-") && n.ends_with(".drawing");
        let is_narration = |n: &str| n == FileKind::Audio.file_name() || n == FileKind::AudioIndex.file_name();
        let g = self.inner.lock().unwrap();
        let title = |id: &str| g.state.papers.get(id).map(|p| p.meta.title.clone()).unwrap_or_default();
        let not_here = |id: &str, name: &str| {
            CoreError::Invalid(format!(
                "“{}” has a file that isn't on this device yet ({name}). Open the paper so it is downloaded, then merge again.",
                title(id)
            ))
        };
        // file name -> (the paper whose folder it is in now, on this device)
        let mut have: BTreeMap<String, (String, bool)> =
            g.store.paper_files(keep).into_iter().map(|(n, local)| (n, (keep.to_string(), local))).collect();
        let mut copies: Vec<(String, String)> = vec![];
        for o in others {
            let theirs = g.store.paper_files(o);
            let pdf_taken = theirs.contains_key(PDF) && !have.contains_key(PDF);
            let epub_taken = theirs.contains_key(EPUB) && !have.contains_key(EPUB);
            let mut take: Vec<String> = vec![];
            for name in theirs.keys() {
                let ink_page = is_ink(name);
                if ink_page && have.contains_key(name) {
                    // the same page drawn on in both: fine only if it is the same drawing
                    let (from, mine_local) = &have[name];
                    if !*mine_local {
                        return Err(not_here(from, name));
                    }
                    if !theirs[name] {
                        return Err(not_here(o, name));
                    }
                    if !same_file(&g.store.paper_dir(from).join(name), &g.store.paper_dir(o).join(name)) {
                        return Err(CoreError::Invalid(format!(
                            "“{}” and the paper kept both have Pencil drawings on page {}. Merging can't combine them yet: keep that copy instead, or remove one of the drawings, then merge again.",
                            title(o),
                            name.trim_start_matches("ink-page-").trim_end_matches(".drawing")
                        )));
                    }
                    continue;
                }
                let wanted = if is_narration(name) { epub_taken && !have.contains_key(name) } else { !have.contains_key(name) };
                if wanted {
                    take.push(name.clone());
                }
            }
            if take.iter().any(|n| is_ink(n)) {
                // drawings are made on a page of the PDF: they belong on the same PDF only
                let same_pdf = pdf_taken
                    || match (have.get(PDF), theirs.get(PDF)) {
                        (None, None) => true,
                        (Some((from, mine_local)), Some(their_local)) => {
                            if !*their_local {
                                return Err(not_here(o, PDF));
                            }
                            if !*mine_local {
                                return Err(not_here(from, PDF));
                            }
                            same_file(&g.store.paper_dir(from).join(PDF), &g.store.paper_dir(o).join(PDF))
                        }
                        _ => false,
                    };
                if !same_pdf {
                    return Err(CoreError::Invalid(format!(
                        "“{}” has Pencil drawings made on another PDF than the paper kept, and they would land on the wrong pages. Keep that copy instead, then merge again.",
                        title(o)
                    )));
                }
            }
            for n in &take {
                if !theirs[n] {
                    return Err(not_here(o, n));
                }
            }
            for n in take {
                have.insert(n.clone(), (o.clone(), true));
                copies.push((o.clone(), n));
            }
        }
        Ok(copies)
    }

    /// Copies the files `merge_files_plan` chose into `keep`'s folder, all of them or none: each
    /// into a hidden staging folder there first (".merge-<uuid>", which no sync or file list
    /// takes), read back and compared, then moved to its name by renaming it (in the same folder:
    /// it is there whole or not at all). Nothing is copied, and an error says why, if any file is
    /// not on this device, can't be read or copied, or is a link (to anywhere: links aren't
    /// followed), or a paper's folder is. Staging left by a merge that was cut short goes first,
    /// and a file already moved to its name is one `merge_files_plan` no longer chooses, so
    /// merging again finishes the job.
    fn copy_merged_files(&self, keep: &str, copies: &[(String, String)]) -> Result<()> {
        let g = self.inner.lock().unwrap();
        let title = |id: &str| g.state.papers.get(id).map(|p| p.meta.title.clone()).unwrap_or_default();
        let dir = g.store.paper_dir(keep);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.filter_map(|e| e.ok()) {
                if e.file_name().to_string_lossy().starts_with(".merge-") {
                    let p = e.path();
                    let _ = if is_link(&p) || !p.is_dir() { std::fs::remove_file(&p) } else { std::fs::remove_dir_all(&p) };
                }
            }
        }
        if copies.is_empty() {
            return Ok(());
        }
        for id in std::iter::once(keep).chain(copies.iter().map(|(from, _)| from.as_str())) {
            if is_link(&g.store.paper_dir(id)) {
                return Err(CoreError::Invalid(format!(
                    "The folder of “{}” is a link to another place, so Lunta doesn't copy files into or out of it. Nothing was merged.",
                    title(id)
                )));
            }
        }
        // a folder with a file only in the Google Drive folder (synced on demand)
        for (from, name) in copies {
            let prefix = format!("papers/{from}/{name}/");
            let base = g.store.paper_dir(from);
            if let Some(r) = g.store.remote.iter().find(|r| r.starts_with(&prefix) && !base.join(&r[format!("papers/{from}/").len()..]).exists()) {
                return Err(CoreError::Invalid(format!(
                    "“{}” has a file that isn't on this device yet ({}). Open the paper so it is downloaded, then merge again.",
                    title(from),
                    &r[format!("papers/{from}/").len()..]
                )));
            }
        }
        std::fs::create_dir_all(&dir)?;
        let stage = dir.join(format!(".merge-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&stage)?;
        let staged = (|| {
            for (from, name) in copies {
                copy_checked(&g.store.paper_dir(from).join(name), &stage.join(name), name).map_err(|p| (from.clone(), p))?;
            }
            Ok::<(), (String, CopyProblem)>(())
        })();
        if let Err((from, problem)) = staged {
            let _ = std::fs::remove_dir_all(&stage);
            let t = title(&from);
            return Err(CoreError::Invalid(match problem {
                CopyProblem::NotHere(n) => format!("“{t}” has a file that isn't on this device yet ({n}). Open the paper so it is downloaded, then merge again."),
                CopyProblem::Link(n) => format!("“{t}” has a link to a file or folder elsewhere ({n}). Lunta doesn't copy links: move what it points to into the paper's folder, or remove the link, then merge again. Nothing was merged."),
                CopyProblem::Failed(n, why) => format!("Lunta couldn't copy a file of “{t}” ({n}: {why}). Nothing was merged."),
            }));
        }
        let mut result = Ok(());
        for (_, name) in copies {
            let to = dir.join(name);
            if std::fs::symlink_metadata(&to).is_ok() {
                // appeared meanwhile (synced from another device): kept, and this copy dropped
                continue;
            }
            if let Err(e) = std::fs::rename(stage.join(name), &to) {
                result = Err(CoreError::from(e));
                break;
            }
        }
        let _ = std::fs::remove_dir_all(&stage);
        result
    }

    /// Writes ops without replaying the log after each (tags, memberships, folders: they don't
    /// touch citation keys), then replays once.
    fn write_batch(&self, ops: Vec<OpKind>) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        {
            let mut g = self.inner.lock().unwrap();
            for op in ops {
                g.store.append(op)?;
            }
            g.state = g.store.replay()?;
        }
        self.reindex_quick()?;
        Ok(())
    }
}

#[uniffi::export]
impl Library {
    /// Everything Tidy Library suggests without going online: duplicates, papers missing a DOI,
    /// a PDF or a reading view, preprints with a published version, topics (found without a
    /// model) and existing tags for untagged papers.
    pub fn tidy_report(&self) -> TidyReport {
        let papers = self.all_papers();
        let dismissed = self.dismissed();
        let updates = self.all_paper_updates();
        let tags = self.tags();
        let folders = self.folder_names();
        let dismissed_topics = |g: &GroupProposal| dismissed.contains(&format!("topic:{}", text::name_key(&g.name)));
        TidyReport {
            duplicates: duplicates::find(&papers, &updates, &dismissed),
            missing: self.missing_details(&papers, &dismissed),
            topics: groups::topics(&papers, &tags, &folders).into_iter().filter(|g| !dismissed_topics(g)).collect(),
            tag_suggestions: groups::tag_suggestions(&papers, &dismissed),
            papers: papers.len() as u32,
        }
    }

    /// The duplicate groups only (fast; after a merge).
    pub fn tidy_duplicates(&self) -> Vec<DuplicateGroup> {
        duplicates::find(&self.all_papers(), &self.all_paper_updates(), &self.dismissed())
    }

    /// Don't suggest this again (on this device): a duplicate group's key ("Not Duplicates"),
    /// "doi:<id>" (has no DOI), "pdf:<id>", "epub:<id>", "tag:<id>:<tag>", "topic:<name>".
    pub fn tidy_dismiss(&self, key: String) -> Result<()> {
        // a topic's name as written ("Spatial Transcriptomics") is kept as compared
        let key = match key.strip_prefix("topic:") {
            Some(name) => format!("topic:{}", text::name_key(name)),
            None => key,
        };
        let mut d = self.dismissed();
        d.insert(key);
        let f = dismissed_file(&self.inner.lock().unwrap().cache);
        std::fs::create_dir_all(f.parent().unwrap())?;
        std::fs::write(f, serde_json::to_string(&d).unwrap_or_default())?;
        Ok(())
    }

    /// Suggests every dismissed suggestion again.
    pub fn tidy_reset_dismissed(&self) -> Result<()> {
        let f = dismissed_file(&self.inner.lock().unwrap().cache);
        let _ = std::fs::remove_file(f);
        Ok(())
    }

    /// Merges papers into `keep`: its details' empty fields filled from the others', their tags,
    /// folders, star, read and Must Read state, highlights and notes (those it has already
    /// aside: merging a copy put back from Recently Deleted again doesn't double them) with their
    /// spaced-review schedules, software versions and contribution statement (when `keep` has
    /// none), and every
    /// file in their folders it lacks (a PDF, reading view, full text, narration with the
    /// reading view it was made from, Pencil drawings made on the same PDF, anything else); a
    /// fixed citation key of another paper is kept when `keep`'s isn't fixed (a manuscript may
    /// cite it). Then the others go to Recently Deleted, as they were (`restore_paper`).
    ///
    /// Nothing is changed, and an error says why, when a file to copy is not on this device yet
    /// (iCloud, or a Google Drive library synced on demand: open the paper to download it), can't
    /// be read or copied, or is a link (`copy_merged_files`: the files are copied whole or not at
    /// all, before the logs are written, and the others stay in the library until then, so
    /// merging again after a failure or a quit finishes it), when another has Pencil drawings
    /// made on a PDF other than the one kept, or when both have different drawings on the same
    /// page. Nor when they aren't all protected alike (`same_protection`).
    pub fn merge_papers(&self, keep: String, others: Vec<String>) -> Result<Paper> {
        let keeper = self.paper(keep.clone()).ok_or_else(|| CoreError::NotFound(keep.clone()))?;
        let mut list: Vec<String> = vec![];
        for o in others {
            if o != keep && !list.contains(&o) && self.paper(o.clone()).is_some() {
                list.push(o);
            }
        }
        let others = list;
        // a paper whose folder is a link to somewhere else: its files can't be seen (the store
        // doesn't follow it), so merging would quietly leave them out; refuse instead
        for id in std::iter::once(&keep).chain(others.iter()) {
            let linked = {
                let g = self.inner.lock().unwrap();
                g.store.checked_dir(id).is_err() && is_link(&g.store.root.join("papers").join(id))
            };
            if linked {
                let t = self.paper(id.clone()).map(|p| p.meta.title).unwrap_or_default();
                return Err(CoreError::Invalid(format!(
                    "The folder of “{t}” is a link to another place, so Lunta doesn't copy files into or out of it. Nothing was merged."
                )));
            }
        }
        self.same_protection(&keep, &others)?;
        // before anything is written: what to copy, or why the merge can't be done
        let copies = self.merge_files_plan(&keep, &others)?;
        let mut meta = keeper.meta.clone();
        let mut ops: Vec<OpKind> = vec![];
        let mut key_to_keep: Option<String> = None;
        let (mut starred, mut read, mut must_read) = (keeper.starred, keeper.read, keeper.must_read);
        let (mut software, mut contribution) = (false, false);
        // the highlights and notes the kept paper has (and is given), as compared
        let same = |a: &Annotation| (format!("{:?}", a.kind), a.location.clone(), a.position.clone(), a.quote.clone(), a.note.clone());
        let mut have: BTreeSet<(String, String, String, String, String)> = self.annotations(keep.clone()).iter().map(same).collect();
        // where each of the others' highlights goes (its copy, or the kept paper's own one like it), for their links
        let mut kept_ids: std::collections::HashMap<(String, String, String, String, String), String> =
            self.annotations(keep.clone()).into_iter().map(|a| (same(&a), a.id)).collect();
        let mut moved: std::collections::HashMap<String, String> = Default::default();
        // the copies made (old id, new id): they keep who wrote them (`AnnotationsMerged`)
        let mut merged: Vec<(String, String)> = vec![];
        for o in &others {
            let Some(p) = self.paper(o.clone()) else { continue };
            crate::merge_meta(&mut meta, &p.meta);
            for t in p.tags.iter().filter(|t| !keeper.tags.contains(t)) {
                ops.push(OpKind::Tag { paper: keep.clone(), tag: t.clone(), present: true });
            }
            for c in p.collections.iter().filter(|c| !keeper.collections.contains(c)) {
                ops.push(OpKind::Member { collection: c.clone(), paper: keep.clone(), present: true });
            }
            if p.starred && !starred {
                starred = true;
                ops.push(OpKind::SetStarred { paper: keep.clone(), starred: true });
            }
            if p.read && !read {
                read = true;
                ops.push(OpKind::SetRead { paper: keep.clone(), read: true });
            }
            if p.must_read && !must_read && !read {
                must_read = true;
                ops.push(OpKind::SetMustRead { paper: keep.clone(), must_read: true });
            }
            let now = now_ms();
            for mut a in self.annotations(p.id.clone()) {
                if !have.insert(same(&a)) {
                    if let Some(k) = kept_ids.get(&same(&a)) {
                        moved.insert(a.id.clone(), k.clone());
                    }
                    continue;
                }
                let old_id = std::mem::replace(&mut a.id, uuid::Uuid::new_v4().to_string());
                moved.insert(old_id.clone(), a.id.clone());
                merged.push((old_id, a.id.clone()));
                kept_ids.insert(same(&a), a.id.clone());
                a.paper_id = keep.clone();
                a.modified = now;
                ops.push(OpKind::AnnotationUpsert { annotation: a });
            }
            let g = self.inner.lock().unwrap();
            if key_to_keep.is_none() && !g.state.fixed_keys.contains(&keep) && g.state.fixed_keys.contains(&p.id) {
                key_to_keep = g.state.cite_keys.get(&p.id).cloned();
            }
            // software versions and a contribution statement: the kept paper's, else the first other's
            if !g.state.software.contains_key(&keep) && !software {
                if let Some(entries) = g.state.software.get(&p.id) {
                    software = true;
                    ops.push(OpKind::SetSoftware { paper: keep.clone(), entries: entries.clone() });
                }
            }
            if !g.state.contributions.contains_key(&keep) && !contribution {
                if let Some(text) = g.state.contributions.get(&p.id) {
                    contribution = true;
                    ops.push(OpKind::SetContribution { paper: keep.clone(), text: text.clone() });
                }
            }
        }
        // spaced review: each highlight's schedule goes with it (the kept paper's own stays)
        {
            let g = self.inner.lock().unwrap();
            let mut given: BTreeSet<&String> = BTreeSet::new();
            for (old, new) in &moved {
                let Some((_, state)) = g.state.reviews.get(old) else { continue };
                if g.state.reviews.contains_key(new) || !given.insert(new) {
                    continue;
                }
                ops.push(OpKind::SetReview { paper: keep.clone(), annotation: new.clone(), state: state.clone() });
            }
        }
        // the date added: the earliest of them (a paper imported twice was first added then)
        if let Some(first) = others.iter().filter_map(|o| self.paper(o.clone())).map(|p| p.added).filter(|a| *a > 0).min() {
            if first < keeper.added {
                ops.push(OpKind::SetAdded { paper: keep.clone(), added: first });
            }
        }
        if !merged.is_empty() {
            ops.push(OpKind::AnnotationsMerged { paper: keep.clone(), copies: merged });
        }
        // links of the others' highlights move with them (one that would join a highlight to itself goes)
        {
            let g = self.inner.lock().unwrap();
            let paper_of = |id: &str| if moved.contains_key(id) { Some(keep.clone()) } else { None };
            for l in g.state.links.values() {
                if !moved.contains_key(&l.from_highlight) && !moved.contains_key(&l.to_highlight) {
                    continue;
                }
                let mut n = l.clone();
                if let Some(id) = moved.get(&l.from_highlight) {
                    n.from_highlight = id.clone();
                    n.from_paper = paper_of(&l.from_highlight).unwrap_or(n.from_paper);
                }
                if let Some(id) = moved.get(&l.to_highlight) {
                    n.to_highlight = id.clone();
                    n.to_paper = paper_of(&l.to_highlight).unwrap_or(n.to_paper);
                }
                if n.from_highlight == n.to_highlight {
                    ops.push(OpKind::LinkDelete { id: n.id });
                } else {
                    n.modified = now_ms();
                    ops.push(OpKind::LinkUpsert { link: n });
                }
            }
        }
        // checked again right before anything is copied, with every log read again: Keep Away
        // from AI may have been turned on for one of them on another device meanwhile
        self.refresh()?;
        self.same_protection(&keep, &others)?;
        // every file, whole, in the kept paper's folder before anything is written in the logs
        self.copy_merged_files(&keep, &copies)?;
        self.write_batch(ops)?;
        {
            let mut g = self.inner.lock().unwrap();
            if meta != keeper.meta {
                g.write(OpKind::SetMeta { paper: keep.clone(), meta })?;
            }
            // to Recently Deleted (first, so a key of theirs is free for the kept paper)
            for o in &others {
                if g.state.papers.contains_key(o) {
                    g.write(OpKind::SetTrashed { paper: o.clone(), trashed: true })?;
                }
            }
        }
        if let Some(k) = key_to_keep {
            let _ = self.set_cite_key(keep.clone(), k);
        } else if software {
            // the software versions' keys start with the paper's (`set_software_versions`)
            self.inner.lock().unwrap().fix_keys(std::slice::from_ref(&keep))?;
        }
        self.reindex()?;
        self.paper(keep.clone()).ok_or(CoreError::NotFound(keep))
    }

    /// Looks up a DOI for papers that have none (`ids`; empty: every paper listed as missing
    /// one): arXiv's own DOI, else Crossref, taken only when title, year and first author agree.
    /// Nothing is changed: apply the suggestions the researcher approves with
    /// `apply_doi_suggestions`. Blocking (about a second a paper).
    pub fn find_missing_dois(&self, ids: Vec<String>, progress: Option<Arc<dyn ProgressListener>>) -> DoiReport {
        let cache = self.inner.lock().unwrap().cache.to_string_lossy().to_string();
        with_live_net(&cache, Duration::from_secs(7 * 24 * 3600), |net| self.find_dois_with(net, &ids, &say(&progress)))
    }

    /// Sets the approved DOIs (and fills details the papers lack from the records found).
    pub fn apply_doi_suggestions(&self, suggestions: Vec<DoiSuggestion>) -> Result<TidyChange> {
        let mut ch = TidyChange::default();
        {
            let mut g = self.inner.lock().unwrap();
            for s in &suggestions {
                let Some(p) = g.state.papers.get(&s.paper_id) else { continue };
                if !p.meta.doi.trim().is_empty() {
                    continue;
                }
                let before = p.meta.clone();
                let after = doi::with_doi(&before, s);
                g.write(OpKind::SetMeta { paper: s.paper_id.clone(), meta: after })?;
                ch.metas.push(MetaBefore { paper_id: s.paper_id.clone(), meta: before, doi_set: s.doi.clone() });
            }
        }
        self.reindex()?;
        ch.summary = format!("Added a DOI to {}.", plural(ch.metas.len(), "paper", "papers"));
        Ok(ch)
    }

    /// Topics found without a model (shared terms, journals): at most ten, each with its papers.
    pub fn tidy_topics(&self) -> Vec<GroupProposal> {
        groups::topics(&self.all_papers(), &self.tags(), &self.folder_names())
    }

    /// The model's prompt for topics: the latest `max_papers` papers' titles, numbered (about
    /// 60 fit Apple's on-device model; 150 the open model). Give the answer to
    /// `tidy_groups_from_answer`.
    pub fn tidy_topic_prompt(&self, max_papers: u32) -> ModelPrompt {
        // papers kept away from AI, and tags or folders only they use, never go to the model
        let papers: Vec<_> = self.all_papers().into_iter().filter(|p| !p.keep_from_ai).collect();
        groups::topic_prompt(&papers, &self.own_names(), &[], max_papers as usize)
    }

    /// The topics in the model's answer to `tidy_topic_prompt` (only papers from the prompt;
    /// names already used left out).
    pub fn tidy_groups_from_answer(&self, prompt: ModelPrompt, answer: String) -> Vec<GroupProposal> {
        let dismissed = self.dismissed();
        groups::parse_topics(&prompt, &answer, &self.tags(), &self.folder_names())
            .into_iter()
            .filter(|g| !dismissed.contains(&format!("topic:{}", text::name_key(&g.name))))
            .collect()
    }

    /// Makes the ticked topics into tags (or folders, `as_folders`) on their papers. A folder
    /// with the name is reused.
    pub fn create_groups(&self, proposals: Vec<GroupProposal>, as_folders: bool) -> Result<TidyChange> {
        let mut ch = TidyChange::default();
        let mut ops = vec![];
        let existing = self.collections();
        let mut counts: Vec<String> = vec![];
        for g in &proposals {
            let name = g.name.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() {
                continue;
            }
            let mut n = 0;
            if as_folders {
                let id = match existing.iter().find(|c| c.name.eq_ignore_ascii_case(&name) && c.parent.is_none()) {
                    Some(c) => c.id.clone(),
                    None => {
                        let id = uuid::Uuid::new_v4().to_string();
                        ops.push(OpKind::CollectionUpsert { id: id.clone(), name: name.clone(), parent: None });
                        ch.created_folders.push(id.clone());
                        id
                    }
                };
                for pid in &g.paper_ids {
                    if self.paper(pid.clone()).is_some_and(|p| !p.collections.contains(&id)) {
                        ops.push(OpKind::Member { collection: id.clone(), paper: pid.clone(), present: true });
                        ch.members.push(FolderMark { collection: id.clone(), paper_id: pid.clone() });
                        n += 1;
                    }
                }
            } else {
                for pid in &g.paper_ids {
                    if self.paper(pid.clone()).is_some_and(|p| !p.tags.contains(&name)) {
                        ops.push(OpKind::Tag { paper: pid.clone(), tag: name.clone(), present: true });
                        ch.tags.push(TagMark { paper_id: pid.clone(), tag: name.clone() });
                        n += 1;
                    }
                }
            }
            counts.push(format!("{name} ({n})"));
        }
        self.write_batch(ops)?;
        ch.summary = match (as_folders, counts.len()) {
            (_, 0) => "Nothing to add.".into(),
            (true, 1) => format!("Made the folder {}.", counts[0]),
            (true, _) => format!("Made {} folders: {}.", counts.len(), counts.join(", ")),
            (false, 1) => format!("Added the tag {}.", counts[0]),
            (false, _) => format!("Added {} tags: {}.", counts.len(), counts.join(", ")),
        };
        Ok(ch)
    }

    /// Existing tags for untagged papers (at most two each, with why).
    pub fn tidy_tag_suggestions(&self) -> Vec<TagSuggestion> {
        groups::tag_suggestions(&self.all_papers(), &self.dismissed())
    }

    /// Adds the approved tags.
    pub fn apply_tag_suggestions(&self, suggestions: Vec<TagSuggestion>) -> Result<TidyChange> {
        let mut ch = TidyChange::default();
        let mut ops = vec![];
        for s in &suggestions {
            if self.paper(s.paper_id.clone()).is_some_and(|p| !p.tags.contains(&s.tag)) && !ch.tags.iter().any(|t| t.paper_id == s.paper_id && t.tag == s.tag) {
                ops.push(OpKind::Tag { paper: s.paper_id.clone(), tag: s.tag.clone(), present: true });
                ch.tags.push(TagMark { paper_id: s.paper_id.clone(), tag: s.tag.clone() });
            }
        }
        self.write_batch(ops)?;
        let papers: BTreeSet<&String> = ch.tags.iter().map(|t| &t.paper_id).collect();
        ch.summary = format!("Tagged {}.", plural(papers.len(), "paper", "papers"));
        Ok(ch)
    }

    /// Undoes an apply: the tags and folder memberships it added are taken away, folders it made
    /// are deleted (unless other papers were put in them since), DOIs it set are taken back
    /// (unless the paper's DOI was changed since).
    pub fn undo_tidy_change(&self, change: TidyChange) -> Result<()> {
        let mut ops = vec![];
        for t in &change.tags {
            ops.push(OpKind::Tag { paper: t.paper_id.clone(), tag: t.tag.clone(), present: false });
        }
        for m in &change.members {
            ops.push(OpKind::Member { collection: m.collection.clone(), paper: m.paper_id.clone(), present: false });
        }
        let ours: BTreeSet<(&String, &String)> = change.members.iter().map(|m| (&m.collection, &m.paper_id)).collect();
        for f in &change.created_folders {
            let others = self.full_papers(PaperFilter { collection: Some(f.clone()), ..Default::default() }, SortKey::Added).into_iter().any(|p| !ours.contains(&(f, &p.id)));
            if !others {
                ops.push(OpKind::CollectionDelete { id: f.clone() });
            }
        }
        self.write_batch(ops)?;
        {
            let mut g = self.inner.lock().unwrap();
            for m in &change.metas {
                let now = g.state.papers.get(&m.paper_id).map(|p| crate::metadata::normalize_doi(&p.meta.doi));
                if now.as_deref() == Some(crate::metadata::normalize_doi(&m.doi_set).as_str()) {
                    g.write(OpKind::SetMeta { paper: m.paper_id.clone(), meta: m.meta.clone() })?;
                }
            }
        }
        if !change.metas.is_empty() {
            self.reindex()?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- with the open model

#[cfg(feature = "llm")]
#[uniffi::export]
impl Library {
    /// Topics from the open model (desktop, Android): `tidy_topic_prompt` answered by `engine`
    /// and read with `tidy_groups_from_answer`. Empty when the model gives nothing usable (then
    /// show `tidy_topics`). Blocking.
    pub fn tidy_topics_with_model(&self, engine: Arc<crate::llm::AiEngine>, max_papers: u32) -> Vec<GroupProposal> {
        let p = self.tidy_topic_prompt(max_papers);
        match engine.plain_answer(&p.instructions, &p.prompt, p.max_tokens) {
            Ok(a) => self.tidy_groups_from_answer(p, a),
            Err(_) => vec![],
        }
    }
}
