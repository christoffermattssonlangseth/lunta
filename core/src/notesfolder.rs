//! A notes folder kept up to date: one Markdown file per paper (for Obsidian, Logseq, a Git
//! repository), with the paper's details as YAML front matter, its summary, its highlights in
//! reading order (with their page or section and notes) and its notes, each with its
//! `lunta://` link. Rewritten when the paper changes, on this or another device.
//!
//! The researcher's own writing is never touched:
//! - Lunta writes only files that carry its `lunta-id:` line in their front matter (it puts it
//!   there when it makes the file). A Markdown file without one is someone else's and is left as
//!   it is, even if it has the name Lunta would give the paper (the paper's file then gets
//!   another name).
//! - Everything from the `## My notes` line to the end of the file is kept exactly as it is;
//!   Lunta only rewrites what comes before it. A file of Lunta's whose `## My notes` line was
//!   taken out is left alone (and reported), since Lunta can't tell its part from the reader's.
//! - A paper's file keeps its name once made (links in the vault point at it), even when the
//!   paper's citation key changes; files of papers deleted from the library are left in place.

use crate::model::*;
use crate::outline::{md_escape, paper_link, OutlineItem};
use crate::Library;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// The line from which the file is the reader's own.
pub const MY_NOTES: &str = "## My notes";
/// The front matter key that marks a file as Lunta's (the paper's id).
const ID_KEY: &str = "lunta-id:";

/// What `Library::update_notes_folder` did.
#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct NotesFolderReport {
    /// Files made or rewritten.
    pub written: u32,
    /// Papers whose file was already up to date.
    pub unchanged: u32,
    /// Lunta's files it left alone because their "## My notes" line is gone (file names).
    pub skipped: Vec<String>,
    /// Why the folder couldn't be written ("" when all went well).
    pub problem: String,
}

/// A paper's summary, as the notes file gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotesSummary {
    pub text: String,
    /// The model that wrote it ("Apple Intelligence", "Qwen3 4B").
    pub model: String,
}

fn yaml(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("\"{}\"", one.replace('\\', "\\\\").replace('"', "\\\""))
}

fn yaml_list(out: &mut String, key: &str, items: &[String]) {
    let items: Vec<&String> = items.iter().filter(|i| !i.trim().is_empty()).collect();
    if items.is_empty() {
        out.push_str(&format!("{key}: []\n"));
        return;
    }
    out.push_str(&format!("{key}:\n"));
    for i in items {
        out.push_str(&format!("  - {}\n", yaml(i)));
    }
}

/// A note or quote as Markdown lines: each line escaped (so none is a heading, and none can be
/// the "## My notes" line), blank lines kept as paragraph breaks.
fn md_lines(s: &str, prefix: &str) -> String {
    let lines: Vec<String> = s.trim().lines().map(|l| md_escape(l)).collect();
    let mut out = String::new();
    let mut blank = false;
    for l in lines {
        if l.is_empty() {
            blank = true;
            continue;
        }
        if blank && !out.is_empty() {
            out.push_str(prefix.trim_end());
            out.push('\n');
        }
        blank = false;
        out.push_str(prefix);
        out.push_str(&l);
        out.push('\n');
    }
    out
}

fn highlight_link(paper: &str, annotation: &str) -> String {
    let a: String = annotation.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    format!("{}&highlight={a}", paper_link(paper))
}

/// The part of a paper's notes file that Lunta writes: front matter, details, summary,
/// highlights and notes, up to and including the "## My notes" line. `items` are the paper's
/// highlights and notes in reading order (`Library::outline_items`: no model explanations).
pub fn render_notes(p: &Paper, items: &[OutlineItem], summary: Option<&NotesSummary>) -> String {
    let m = &p.meta;
    let mut out = String::from("---\n");
    out += &format!("title: {}\n", yaml(&m.title));
    yaml_list(&mut out, "authors", &m.authors);
    let year = m.year();
    if year.chars().all(|c| c.is_ascii_digit()) && year.len() == 4 {
        out += &format!("year: {year}\n");
    }
    if !m.doi.trim().is_empty() {
        out += &format!("doi: {}\n", yaml(&m.doi));
    }
    if !p.cite_key.is_empty() {
        out += &format!("citekey: {}\n", yaml(&p.cite_key));
    }
    yaml_list(&mut out, "tags", &p.tags);
    out += &format!("lunta: {}\n", yaml(&paper_link(&p.id)));
    out += &format!("{ID_KEY} {}\n", yaml(&p.id));
    out += "---\n\n";

    let title = if m.title.trim().is_empty() { "Untitled".to_string() } else { m.title.clone() };
    out += &format!("# {}\n\n", md_escape(&title));
    let cite = crate::export::citation(p, CitationStyle::Apa);
    let cite = cite.split_whitespace().collect::<Vec<_>>().join(" ");
    if !cite.is_empty() {
        out += &format!("{cite}\n\n");
    }
    out += &format!("[Open in Lunta]({})\n\n", paper_link(&p.id));

    if let Some(s) = summary.filter(|s| !s.text.trim().is_empty()) {
        out += "## Summary\n\n";
        let who = s.model.trim();
        out += &format!("*Written by {}; check it against the paper.*\n\n", if who.is_empty() { "a language model".to_string() } else { format!("{who}, a language model") });
        out += &md_lines(&s.text, "");
        out += "\n";
    }

    let (highlights, notes): (Vec<&OutlineItem>, Vec<&OutlineItem>) = items.iter().partition(|i| !i.quote.trim().is_empty());
    if !highlights.is_empty() {
        out += "## Highlights\n\n";
        let mut section: Option<&str> = None;
        for h in highlights {
            if section != Some(h.section.as_str()) {
                if !h.section.trim().is_empty() {
                    out += &format!("### {}\n\n", md_escape(&h.section));
                }
                section = Some(h.section.as_str());
            }
            out += &md_lines(&h.quote, "> ");
            if !h.context.trim().is_empty() {
                out += &md_lines(&h.context, "> ");
            }
            out += &format!("> [Open]({})\n\n", highlight_link(&p.id, &h.annotation_id));
            if !h.note.trim().is_empty() {
                out += &md_lines(&h.note, "");
                out += "\n";
            }
        }
    }
    if !notes.is_empty() {
        out += "## Notes\n\n";
        for n in notes {
            out += &md_lines(&n.note, "");
            out += &format!("[Open]({})\n\n", highlight_link(&p.id, &n.annotation_id));
        }
    }
    out += MY_NOTES;
    out += "\n";
    out
}

/// The paper id in a notes file's front matter, if Lunta wrote the file.
pub fn notes_file_id(text: &str) -> Option<String> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    for line in rest.lines() {
        let line = line.trim_end();
        if line == "---" {
            break;
        }
        if let Some(v) = line.strip_prefix(ID_KEY) {
            let v = v.trim().trim_matches('"').trim();
            return (!v.is_empty()).then(|| v.to_string());
        }
    }
    None
}

/// Where the reader's own part starts: the byte offset just after the "## My notes" line.
fn my_notes_start(text: &str) -> Option<usize> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_end() == MY_NOTES {
            return Some(at + line.len());
        }
        at += line.len();
    }
    None
}

/// The text to write for a paper whose fresh part is `fresh` (`render_notes`), given the file
/// as it is (`existing`, None if there is none). None: leave the file alone (it isn't Lunta's,
/// or its "## My notes" line was taken out). The reader's part (after "## My notes") is kept
/// byte for byte; a new file gets an empty one.
pub fn merge_notes(existing: Option<&str>, fresh: &str) -> Option<String> {
    let Some(old) = existing else {
        return Some(format!("{fresh}\n"));
    };
    notes_file_id(old)?;
    let mine = &old[my_notes_start(old)?..];
    let mut out = fresh.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(mine);
    Some(out)
}

/// A file name for the paper: its citation key (else its id), without characters a file
/// system or Obsidian link would trip on.
pub fn notes_file_name(p: &Paper) -> String {
    let base = if p.cite_key.trim().is_empty() { p.id.as_str() } else { p.cite_key.as_str() };
    let clean: String = base
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '+') { c } else { '-' })
        .collect();
    let clean = clean.trim_matches(|c| c == '.' || c == '-').to_string();
    format!("{}.md", if clean.is_empty() { "paper".to_string() } else { clean })
}

/// Per folder: paper id -> the hash of what its file was last written (or found up to date)
/// from, and the file's name, so a change rewrites only the papers it touched.
fn written() -> &'static Mutex<HashMap<String, HashMap<String, (u64, String)>>> {
    static W: OnceLock<Mutex<HashMap<String, HashMap<String, (u64, String)>>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

/// What a paper's file is made from, without reading its reading view (for the sections): its
/// details, tags, key, files and annotations.
fn fingerprint(p: &Paper, annotations: &[Annotation]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{p:?}{annotations:?}").hash(&mut h);
    h.finish()
}

/// The Markdown files in the folder that Lunta wrote: paper id -> file name.
fn existing_files(dir: &Path) -> std::io::Result<(BTreeMap<String, String>, std::collections::HashSet<String>)> {
    let mut ours = BTreeMap::new();
    let mut names = std::collections::HashSet::new();
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        if !name.to_lowercase().ends_with(".md") {
            continue;
        }
        names.insert(name.to_lowercase());
        // the front matter is at the start: a few KB tell
        let head = {
            use std::io::Read;
            let mut buf = vec![0u8; 8192];
            let n = std::fs::File::open(e.path()).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
            String::from_utf8_lossy(&buf[..n]).to_string()
        };
        if let Some(id) = notes_file_id(&head) {
            ours.entry(id).or_insert(name);
        }
    }
    Ok((ours, names))
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    // hidden, and not .md, so a notes app doesn't pick it up
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.lunta-tmp"));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[uniffi::export]
impl Library {
    /// The notes file Lunta would write for a paper, with an empty "## My notes" section (None
    /// for a paper not in the library).
    pub fn paper_notes_markdown(&self, id: String) -> Option<String> {
        let _ = self.cite_keys(vec![id.clone()]);
        let p = self.paper(id.clone())?;
        let items = self.outline_items(vec![id.clone()]);
        let summary = self.notes_summary(&id);
        Some(format!("{}\n", render_notes(&p, &items, summary.as_ref())))
    }

    /// Keeps the notes folder `dir` up to date: one Markdown file per paper of the library (or
    /// of the folder `collection`, not its subfolders), made or rewritten (atomically, only when
    /// the text changed) as described in this module. Files of papers that left the library, and
    /// files Lunta didn't write, are never touched. Blocking (call it off the main thread);
    /// fast when little changed: papers whose details, highlights and notes are as they were
    /// at the last call for this folder are not looked at again.
    pub fn update_notes_folder(&self, dir: String, collection: Option<String>) -> NotesFolderReport {
        let mut report = NotesFolderReport::default();
        let root = Path::new(&dir);
        if let Err(e) = std::fs::create_dir_all(root) {
            report.problem = e.to_string();
            return report;
        }
        if let Some(c) = &collection {
            if !self.collections().iter().any(|x| &x.id == c) {
                return report; // not there (deleted, or not synced yet): leave the files
            }
        }
        let filter = PaperFilter { collection: collection.clone(), ..Default::default() };
        let ids: Vec<String> = self.full_papers(filter.clone(), SortKey::Added).into_iter().map(|p| p.id).collect();
        if ids.is_empty() {
            return report; // an empty library (still opening, or syncing to a new device)
        }
        let _ = self.cite_keys(ids.clone());
        let papers = self.full_papers(filter, SortKey::Added);
        let done = written().lock().unwrap().get(&dir).cloned().unwrap_or_default();
        let mut todo = vec![];
        let mut seen: HashMap<String, (u64, String)> = HashMap::new();
        for p in papers {
            let f = fingerprint(&p, &self.annotations(p.id.clone()));
            // as it was, and its file still there (not deleted by the reader)
            match done.get(&p.id) {
                Some((g, name)) if *g == f && root.join(name).exists() => {
                    report.unchanged += 1;
                    seen.insert(p.id.clone(), (f, name.clone()));
                    continue;
                }
                _ => {}
            }
            todo.push((p, f));
        }
        if !todo.is_empty() {
            let (mut ours, mut names) = match existing_files(root) {
                Ok(x) => x,
                Err(e) => {
                    report.problem = e.to_string();
                    return report;
                }
            };
            for (p, f) in todo {
                let items = self.outline_items(vec![p.id.clone()]);
                let summary = self.notes_summary(&p.id);
                let name = match ours.get(&p.id) {
                    Some(n) => n.clone(),
                    None => {
                        // a new file: the key's name, or with -2, -3… after it if that is taken
                        let base = notes_file_name(&p);
                        let stem = base.trim_end_matches(".md").to_string();
                        let mut name = base;
                        let mut n = 2;
                        while names.contains(&name.to_lowercase()) {
                            name = format!("{stem}-{n}.md");
                            n += 1;
                        }
                        names.insert(name.to_lowercase());
                        ours.insert(p.id.clone(), name.clone());
                        name
                    }
                };
                let path = root.join(&name);
                let old = std::fs::read_to_string(&path).ok();
                let fresh = render_notes(&p, &items, summary.as_ref());
                match merge_notes(old.as_deref(), &fresh) {
                    None => report.skipped.push(name),
                    Some(text) if old.as_deref() == Some(text.as_str()) => {
                        report.unchanged += 1;
                        seen.insert(p.id.clone(), (f, name));
                    }
                    Some(text) => match write_atomic(&path, &text) {
                        Ok(()) => {
                            report.written += 1;
                            seen.insert(p.id.clone(), (f, name));
                        }
                        Err(e) => report.problem = format!("{name}: {e}"),
                    },
                }
            }
        }
        written().lock().unwrap().insert(dir, seen);
        report
    }
}

impl Library {
    /// The paper's newest whole-paper summary, with the model that wrote it.
    fn notes_summary(&self, id: &str) -> Option<NotesSummary> {
        self.annotations(id.to_string())
            .into_iter()
            .filter(crate::summary::is_paper_summary)
            .max_by_key(|a| a.created)
            .map(|a| NotesSummary { text: a.note, model: a.color })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn lib() -> (tempfile::TempDir, Arc<Library>) {
        let d = tempfile::tempdir().unwrap();
        let l = Library::open(d.path().join("lib").to_string_lossy().into(), d.path().join("cache").to_string_lossy().into(), "test".into()).unwrap();
        (d, l)
    }

    fn meta() -> PaperMeta {
        PaperMeta {
            title: "Iron rims in \"chronic\" lesions".into(),
            authors: vec!["Anna Smith".into(), "Bo Lee".into()],
            date: "2021-03".into(),
            journal: "Brain".into(),
            doi: "10.1000/xyz".into(),
            ..Default::default()
        }
    }

    fn ann(paper: &str, quote: &str, note: &str, position: &str) -> Annotation {
        Annotation {
            id: String::new(),
            paper_id: paper.into(),
            kind: if quote.is_empty() { AnnotationKind::Note } else { AnnotationKind::Highlight },
            color: "yellow".into(),
            location: "epub".into(),
            position: position.into(),
            quote: quote.into(),
            prefix: String::new(),
            suffix: String::new(),
            note: note.into(),
            created: 0,
            modified: 0,
            spans: String::new(),
        }
    }

    #[test]
    fn notes_file_has_front_matter_highlights_and_notes() {
        let (_d, l) = lib();
        let p = l.add_paper(meta(), None, None, None).unwrap();
        l.set_tag(p.id.clone(), "to read".into(), true).unwrap();
        l.save_annotation(ann(&p.id, "Later quote", "", "200")).unwrap();
        let first = l.save_annotation(ann(&p.id, "Rims hold *iron*", "My thought\n## not a heading", "10")).unwrap();
        l.save_annotation(ann(&p.id, "", "A note on the paper", "")).unwrap();
        // a model's explanation of a passage is left out; a summary is marked as the model's
        let mut ex = ann(&p.id, "Rims hold iron", "It means…", "10");
        ex.kind = AnnotationKind::Explanation;
        ex.color = "Qwen3 4B".into();
        l.save_annotation(ex).unwrap();
        let mut sum = ann(&p.id, "", "The paper shows rims.", "");
        sum.kind = AnnotationKind::Explanation;
        sum.color = "Apple Intelligence".into();
        l.save_annotation(sum).unwrap();

        let md = l.paper_notes_markdown(p.id.clone()).unwrap();
        let key = l.paper(p.id.clone()).unwrap().cite_key;
        assert!(md.starts_with("---\ntitle: \"Iron rims in \\\"chronic\\\" lesions\"\nauthors:\n  - \"Anna Smith\"\n  - \"Bo Lee\"\nyear: 2021\ndoi: \"10.1000/xyz\"\n"), "{md}");
        assert!(md.contains(&format!("citekey: \"{key}\"\n")), "{md}");
        assert!(md.contains("tags:\n  - \"to read\"\n"), "{md}");
        assert!(md.contains(&format!("lunta: \"lunta://open?id={}\"\nlunta-id: \"{}\"\n---\n", p.id, p.id)), "{md}");
        assert!(md.contains("## Summary\n\n*Written by Apple Intelligence, a language model; check it against the paper.*\n\nThe paper shows rims.\n"), "{md}");
        assert!(!md.contains("It means"), "{md}");
        // highlights in reading order, each with its link and note; the note can't make a heading
        let a = md.find("> Rims hold \\*iron\\*").unwrap();
        let b = md.find("> Later quote").unwrap();
        assert!(a < b, "{md}");
        assert!(md.contains(&format!("> [Open](lunta://open?id={}&highlight={})\n\nMy thought\n\\#\\# not a heading\n", p.id, first.id)), "{md}");
        assert!(md.contains("## Notes\n\nA note on the paper\n[Open]("), "{md}");
        assert!(md.ends_with("\n## My notes\n\n"), "{md}");
        assert_eq!(md.matches(MY_NOTES).count(), 1);
    }

    #[test]
    fn merge_keeps_my_notes_and_others_files() {
        let fresh = "---\nlunta-id: \"p1\"\n---\n\n# New\n\n## My notes\n";
        // a new file: an empty section of the reader's
        assert_eq!(merge_notes(None, fresh).unwrap(), format!("{fresh}\n"));
        // the reader's part is kept byte for byte, Lunta's part replaced
        let old = "---\nlunta-id: \"p1\"\n---\n\n# Old\n\n## My notes\nmine\n\n## More of mine\n[[link]]";
        let merged = merge_notes(Some(old), fresh).unwrap();
        assert_eq!(merged, "---\nlunta-id: \"p1\"\n---\n\n# New\n\n## My notes\nmine\n\n## More of mine\n[[link]]");
        // not Lunta's file: left alone
        assert_eq!(merge_notes(Some("# My own page\n\n## My notes\nx"), fresh), None);
        // Lunta's, but the reader took out the line: left alone
        assert_eq!(merge_notes(Some("---\nlunta-id: \"p1\"\n---\n\n# Old\nmine"), fresh), None);
        assert_eq!(notes_file_id("---\ntitle: \"x\"\nlunta-id: \"abc\"\n---\nlunta-id: \"no\""), Some("abc".into()));
        assert_eq!(notes_file_id("title: x\nlunta-id: abc"), None);
    }

    #[test]
    fn notes_folder_writes_updates_and_keeps_names() {
        let (d, l) = lib();
        let dir = d.path().join("vault");
        let dirs = dir.to_string_lossy().to_string();
        let p = l.add_paper(meta(), None, None, None).unwrap();
        let key = l.paper(p.id.clone()).unwrap().cite_key;
        // a page of the reader's own with the paper's name: kept, the paper's file gets another
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{key}.md")), "my page").unwrap();

        let r = l.update_notes_folder(dirs.clone(), None);
        assert_eq!((r.written, r.unchanged, r.problem.as_str()), (1, 0, ""));
        assert_eq!(std::fs::read_to_string(dir.join(format!("{key}.md"))).unwrap(), "my page");
        let file = dir.join(format!("{key}-2.md"));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.ends_with("## My notes\n\n"));

        // the reader writes below the line; a new highlight rewrites Lunta's part only
        std::fs::write(&file, format!("{text}Read with [[Jones 2020]].\n")).unwrap();
        assert_eq!(l.update_notes_folder(dirs.clone(), None), NotesFolderReport { unchanged: 1, ..Default::default() });
        l.save_annotation(ann(&p.id, "New finding", "", "5")).unwrap();
        let r = l.update_notes_folder(dirs.clone(), None);
        assert_eq!(r.written, 1);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("> New finding\n") && text.ends_with("## My notes\n\nRead with [[Jones 2020]].\n"), "{text}");

        // a new citation key: the file keeps its name, with the new key inside
        l.set_cite_key(p.id.clone(), "Smith2021rims".into()).unwrap();
        assert_eq!(l.update_notes_folder(dirs.clone(), None).written, 1);
        assert!(std::fs::read_to_string(&file).unwrap().contains("citekey: \"Smith2021rims\""));
        assert!(!dir.join("Smith2021rims.md").exists());

        // the reader took out the line: reported, not written
        std::fs::write(&file, "---\nlunta-id: \"".to_string() + &p.id + "\"\n---\nall mine").unwrap();
        l.set_tag(p.id.clone(), "x".into(), true).unwrap();
        let r = l.update_notes_folder(dirs.clone(), None);
        assert_eq!(r.skipped, vec![format!("{key}-2.md")]);
        assert!(std::fs::read_to_string(&file).unwrap().ends_with("all mine"));

        // a file the reader deleted is made again, named after the key it has now; a deleted
        // paper's file stays; no temporary files are left
        std::fs::remove_file(&file).unwrap();
        l.update_notes_folder(dirs.clone(), None);
        let file = dir.join("Smith2021rims.md");
        assert!(file.exists());
        l.delete_paper(p.id.clone()).unwrap();
        l.update_notes_folder(dirs.clone(), None);
        assert!(file.exists());
        assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("lunta-tmp")));
    }

    #[test]
    fn notes_file_names_are_safe() {
        let p = Paper {
            id: "abc".into(),
            meta: PaperMeta::default(),
            added: 0,
            modified: 0,
            has_pdf: false,
            has_epub: false,
            has_audio: false,
            read: false,
            starred: false,
            must_read: false,
            collections: vec![],
            tags: vec![],
            annotation_count: 0,
            cite_key: "a/b:c".into(),
            keep_from_ai: false, no_lookups: false,
        };
        assert_eq!(notes_file_name(&p), "a-b-c.md");
        assert_eq!(notes_file_name(&Paper { cite_key: String::new(), ..p.clone() }), "abc.md");
        assert_eq!(notes_file_name(&Paper { cite_key: "..".into(), ..p }), "paper.md");
    }
}
