//! The folders the user lets `lunta-mcp` read files from for an AI agent (manuscripts, the .bib
//! files a .tex manuscript names, later a typeset PDF), set in Connect AI Agents… and kept on this
//! computer beside the other handoff files (agent_home.rs): `agent-folders.json` in
//! `handoff_dir()`, `{"folders": ["/Users/…/Papers/Grant 2027", …]}`. Not synced: a folder is a
//! place on one computer. A Linux server without the app sets them with `lunta-mcp folders add
//! <folder>`, or `LUNTA_AGENT_FOLDERS` (folders separated as in PATH) in the MCP client's settings.
//!
//! Every path an agent passes is made canonical (`..` and symbolic links resolved) before it is
//! compared, so it must really be inside an approved folder; the library's own folder (and Lunta's
//! handoff and agent cache folders) are always refused, even inside an approved one: an agent
//! reads papers through Lunta's tools, which leave out the ones kept away from AI. With no folder
//! approved, nothing is read from a path (pasted text still works).
//!
//! This limits what Lunta reads on an agent's behalf. It is not a sandbox: an agent with its own
//! shell or file tools reads files with those, outside Lunta. Later: intersect these with the
//! folders an MCP client offers (MCP roots).
use crate::agent_home;
use std::path::{Component, Path, PathBuf};

/// Extra approved folders from the environment (headless servers), separated as in PATH.
pub const ENV: &str = "LUNTA_AGENT_FOLDERS";

pub fn folders_file() -> PathBuf {
    agent_home::handoff_dir().join("agent-folders.json")
}

/// The folders in `file` (absolute paths only; a missing or broken file is no folders).
pub fn read_list(file: &Path) -> Vec<PathBuf> {
    let Ok(t) = std::fs::read_to_string(file) else { return vec![] };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { return vec![] };
    v.get("folders")
        .and_then(|f| f.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).map(PathBuf::from).filter(|p| p.is_absolute()).collect())
        .unwrap_or_default()
}

fn write_list(file: &Path, list: &[PathBuf]) -> Result<(), String> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let v = serde_json::json!({ "folders": list.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>() });
    let tmp = file.with_extension("json.new");
    std::fs::write(&tmp, serde_json::to_string_pretty(&v).unwrap()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file).map_err(|e| e.to_string())
}

/// The approved folders: Connect AI Agents' list, then any from `LUNTA_AGENT_FOLDERS`.
pub fn approved_folders() -> Vec<PathBuf> {
    let mut v = read_list(&folders_file());
    if let Some(e) = std::env::var_os(ENV) {
        for p in std::env::split_paths(&e) {
            if p.is_absolute() && !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

/// The folders always refused: the library, and Lunta's own handoff and agent cache folders.
pub fn always_refused(library_root: &Path) -> Vec<PathBuf> {
    vec![library_root.to_path_buf(), agent_home::handoff_dir(), agent_home::agent_cache_dir()]
}

/// Only full paths count as refused folders: an empty one (no library known) would be around everything.
fn usable(refused: &[PathBuf]) -> impl Iterator<Item = &PathBuf> {
    refused.iter().filter(|p| p.is_absolute())
}

/// Adds `dir` to the list in `file` (made canonical, as it is compared), refusing the library's
/// folder or one inside it (`refused`), and a whole disk. The list after.
pub fn add_folder(file: &Path, dir: &Path, refused: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    if !dir.is_absolute() {
        return Err(format!("{}: give the folder's full path", dir.display()));
    }
    let c = std::fs::canonicalize(dir).map_err(|e| format!("can't open {}: {e}", dir.display()))?;
    if !c.is_dir() {
        return Err(format!("{} isn't a folder", dir.display()));
    }
    if c.parent().is_none() {
        return Err(format!("{} is a whole disk; choose the folder your manuscripts are in", dir.display()));
    }
    for r in usable(refused) {
        if is_inside(&c, &canonical_or_lexical(r), true) || is_inside(&lexical(dir), &lexical(r), true) {
            return Err(format!(
                "{} is inside Lunta's own folders (the library, or its settings for agents); agents read the library's papers through Lunta, not as files",
                dir.display()
            ));
        }
    }
    let c = display_path(c);
    let mut list = read_list(file);
    if !list.iter().any(|p| p == &c || std::fs::canonicalize(p).ok().map(display_path).as_ref() == Some(&c)) {
        list.push(c);
    }
    write_list(file, &list)?;
    Ok(list)
}

/// Takes `dir` out of the list in `file` (as written, or the same folder by another path); the list after.
pub fn remove_folder(file: &Path, dir: &Path) -> Result<Vec<PathBuf>, String> {
    let c = std::fs::canonicalize(dir).ok().map(display_path);
    let mut list = read_list(file);
    list.retain(|p| p != dir && c.as_ref().is_none_or(|c| p != c));
    write_list(file, &list)?;
    Ok(list)
}

/// Windows' canonical paths start `\\?\C:\`; kept as `C:\` for showing and storing (made
/// canonical again when compared).
fn display_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.chars().nth(1) == Some(':') => PathBuf::from(rest),
        _ => p,
    }
}

/// `..` and `.` taken out without asking the disk (for paths that may not exist).
fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

fn canonical_or_lexical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| lexical(p))
}

/// Whether `p` is `dir` or inside it, by whole components; `fold_case` compares them as the
/// Mac's and Windows' disks usually do (used where saying yes is the careful answer).
fn is_inside(p: &Path, dir: &Path, fold_case: bool) -> bool {
    let fold = fold_case && cfg!(any(target_os = "macos", windows));
    let key = |c: Component| {
        let s = c.as_os_str().to_string_lossy().to_string();
        if fold { s.to_lowercase() } else { s }
    };
    let mut pc = p.components();
    for d in dir.components() {
        match pc.next() {
            Some(x) if key(x) == key(d) => {}
            _ => return false,
        }
    }
    true
}

/// The paths an agent may have read for it: built once per request from the approved and
/// always-refused folders.
pub struct Scope {
    /// each approved folder as written and as canonical
    approved: Vec<(PathBuf, Option<PathBuf>)>,
    /// each refused folder canonical (or, when it doesn't exist now, as written without `..`)
    refused: Vec<PathBuf>,
}

impl Scope {
    pub fn new(approved: &[PathBuf], refused: &[PathBuf]) -> Scope {
        let mut r = vec![];
        for p in usable(refused) {
            r.push(lexical(p));
            if let Ok(c) = std::fs::canonicalize(p) {
                r.push(c);
            }
        }
        Scope { approved: approved.iter().filter(|p| p.is_absolute()).map(|p| (lexical(p), std::fs::canonicalize(p).ok())).collect(), refused: r }
    }

    /// The approved folders and the always-refused ones for the library at `library_root`.
    pub fn for_agent(library_root: &Path) -> Scope {
        Scope::new(&approved_folders(), &always_refused(library_root))
    }

    pub fn has_folders(&self) -> bool {
        !self.approved.is_empty()
    }

    /// `path` made canonical, if it is inside an approved folder and not in a refused one; read
    /// the file at the path returned. A path outside every approved folder is refused the same
    /// way whether or not it exists, so the answer says nothing about the rest of the disk.
    pub fn check(&self, path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute() {
            return Err(format!("{}: give the file's absolute path", path.display()));
        }
        if self.approved.is_empty() {
            return Err(format!(
                "Lunta reads files for agents only from folders the user has approved, and none is approved yet. {}",
                how_to_approve()
            ));
        }
        let lex = lexical(path);
        let refused_msg = || {
            format!(
                "{} is in Lunta's own library folder (or its settings), which agents can't read as files. Read papers with read_paper, read_section or search_papers instead.",
                path.display()
            )
        };
        if self.refused.iter().any(|r| is_inside(&lex, r, true)) {
            return Err(refused_msg());
        }
        let not_approved = || format!("{} isn't in a folder the user has approved for agents. {}", path.display(), how_to_approve());
        let canon = match std::fs::canonicalize(path) {
            Ok(c) => c,
            Err(e) => {
                let named = self.approved.iter().any(|(l, c)| is_inside(&lex, l, false) || c.as_ref().is_some_and(|c| is_inside(&lex, c, false)));
                return Err(if named { format!("can't read {}: {e}", path.display()) } else { not_approved() });
            }
        };
        if self.refused.iter().any(|r| is_inside(&canon, r, true)) {
            return Err(refused_msg());
        }
        // where the file really is must be inside a folder as it really is now
        if !self.approved.iter().any(|(_, c)| c.as_ref().is_some_and(|c| is_inside(&canon, c, false))) {
            return Err(not_approved());
        }
        Ok(canon)
    }
}

/// `path` made canonical, for a file the user's agent brings into the library (attach_pdf): the
/// file as it really is (links and `..` resolved) must be inside the user's `home` folder or an
/// approved folder, and never in a refused one (the library: a paper's files, those kept away from
/// AI too, are not copied into another paper; Lunta's own folders). A link to a file outside is
/// refused like the file itself. Read the file at the path returned.
pub fn check_own_file(path: &Path, home: &Path, approved: &[PathBuf], refused: &[PathBuf]) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!("{}: give the file's absolute path", path.display()));
    }
    let refused_msg = || {
        format!(
            "{} is in Lunta's own library folder (or its settings): a paper's files aren't attached to another paper. Attach a PDF from elsewhere in your home folder.",
            path.display()
        )
    };
    let refused: Vec<PathBuf> = usable(refused).flat_map(|r| [Some(lexical(r)), std::fs::canonicalize(r).ok()]).flatten().collect();
    let lex = lexical(path);
    if refused.iter().any(|r| is_inside(&lex, r, true)) {
        return Err(refused_msg());
    }
    // a home that is a whole disk (no HOME set: the temporary folder's disk) allows nothing by itself
    let homes: Vec<PathBuf> = [home.to_path_buf()]
        .into_iter()
        .filter(|h| h.is_absolute() && h.parent().is_some())
        .filter_map(|h| std::fs::canonicalize(h).ok())
        .filter(|h| h.parent().is_some())
        .collect();
    let folders: Vec<PathBuf> = approved.iter().filter(|p| p.is_absolute()).filter_map(|p| std::fs::canonicalize(p).ok()).collect();
    let allowed: Vec<PathBuf> = homes.into_iter().chain(folders).collect();
    let outside = || {
        format!(
            "{} isn't in your home folder (or is a link to a file outside it), so Lunta doesn't attach it. Save the PDF in your home folder (Downloads, say) and attach it from there.",
            path.display()
        )
    };
    let canon = match std::fs::canonicalize(path) {
        Ok(c) => c,
        // missing outside: the same answer as present outside, so it says nothing about the rest of the disk
        Err(e) if allowed.iter().any(|d| is_inside(&lex, d, false)) || home_named(&lex, home) => return Err(format!("can't read {}: {e}", path.display())),
        Err(_) => return Err(outside()),
    };
    if refused.iter().any(|r| is_inside(&canon, r, true)) {
        return Err(refused_msg());
    }
    if !allowed.iter().any(|d| is_inside(&canon, d, false)) {
        return Err(outside());
    }
    Ok(canon)
}

/// `p` is written as a path inside `home` (as given, not resolved).
fn home_named(p: &Path, home: &Path) -> bool {
    home.is_absolute() && home.parent().is_some() && is_inside(p, &lexical(home), false)
}

/// How the user approves a folder, on this system.
pub fn how_to_approve() -> &'static str {
    if cfg!(target_os = "macos") {
        "Ask the user to add the folder in Lunta › Connect AI Agents… › Manuscript Folders (Add Folder…), or to run `lunta-mcp folders add <folder>`; or pass the file's text instead."
    } else {
        "Ask the user to add the folder in Lunta's Settings › Connect AI Agents… › Manuscript Folders (Add Folder…), or to run `lunta-mcp folders add <folder>`; or pass the file's text instead."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("lunta-agent-folders-{name}-{t}"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A file in an approved folder is read (at its canonical path); one outside, a `..` escape
    /// and a missing file outside are all refused alike; with no folders, a clear first-use error.
    #[test]
    fn only_approved_folders_are_read() {
        let d = tmp("scope");
        let ok = d.join("approved");
        let out = d.join("elsewhere");
        std::fs::create_dir_all(ok.join("sub")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(ok.join("sub/draft.md"), "x").unwrap();
        std::fs::write(out.join("secret.md"), "x").unwrap();
        let lib = d.join("lib");
        let s = Scope::new(std::slice::from_ref(&ok), std::slice::from_ref(&lib));

        let c = s.check(&ok.join("sub/draft.md")).unwrap();
        assert_eq!(c, std::fs::canonicalize(ok.join("sub/draft.md")).unwrap());
        assert!(s.check(&ok.join("sub/../sub/draft.md")).is_ok());

        let e = s.check(&out.join("secret.md")).unwrap_err();
        assert!(e.contains("isn't in a folder the user has approved"), "{e}");
        assert!(e.contains("Connect AI Agents"), "{e}");
        let e = s.check(&ok.join("sub/../../elsewhere/secret.md")).unwrap_err();
        assert!(e.contains("isn't in a folder the user has approved"), "{e}");
        // missing outside: the same answer as present outside
        let e = s.check(&out.join("nothing-here.md")).unwrap_err();
        assert!(e.contains("isn't in a folder the user has approved"), "{e}");
        // missing inside: says it can't be read
        assert!(s.check(&ok.join("gone.md")).unwrap_err().starts_with("can't read"));
        assert!(s.check(Path::new("draft.md")).unwrap_err().contains("absolute"));
        // a folder whose name only starts like the approved one
        std::fs::create_dir_all(d.join("approved-not")).unwrap();
        std::fs::write(d.join("approved-not/x.md"), "x").unwrap();
        assert!(s.check(&d.join("approved-not/x.md")).is_err());

        let none = Scope::new(&[], std::slice::from_ref(&lib));
        assert!(!none.has_folders());
        let e = none.check(&ok.join("sub/draft.md")).unwrap_err();
        assert!(e.contains("none is approved yet") && e.contains("lunta-mcp folders add"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The library's folder is refused even inside an approved folder, by its own path, a `..`
    /// way round, or a symbolic link into it.
    #[test]
    fn the_library_is_always_refused() {
        let d = tmp("lib");
        let lib = d.join("Library");
        std::fs::create_dir_all(lib.join("papers/p1")).unwrap();
        std::fs::write(lib.join("papers/p1/fulltext.txt"), "x").unwrap();
        std::fs::write(d.join("draft.md"), "x").unwrap();
        let s = Scope::new(std::slice::from_ref(&d), std::slice::from_ref(&lib));
        assert!(s.check(&d.join("draft.md")).is_ok());
        let e = s.check(&lib.join("papers/p1/fulltext.txt")).unwrap_err();
        assert!(e.contains("library folder"), "{e}");
        assert!(s.check(&d.join("x/../Library/papers/p1/fulltext.txt")).unwrap_err().contains("library folder"));
        #[cfg(target_os = "macos")]
        assert!(s.check(&d.join("LIBRARY/papers/p1/fulltext.txt")).unwrap_err().contains("library folder"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(lib.join("papers/p1/fulltext.txt"), d.join("innocent.txt")).unwrap();
            std::os::unix::fs::symlink(&lib, d.join("shortcut")).unwrap();
            assert!(s.check(&d.join("innocent.txt")).unwrap_err().contains("library folder"));
            assert!(s.check(&d.join("shortcut/papers/p1/fulltext.txt")).unwrap_err().contains("library folder"));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A symbolic link inside an approved folder that points out of it is refused; an approved
    /// folder reached through a link (as /tmp is /private/tmp on a Mac) works by either path.
    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_followed_before_the_check() {
        let d = tmp("links");
        let ok = d.join("approved");
        let out = d.join("elsewhere");
        std::fs::create_dir_all(&ok).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("secret.md"), "x").unwrap();
        std::fs::write(ok.join("draft.md"), "x").unwrap();
        std::os::unix::fs::symlink(out.join("secret.md"), ok.join("link.md")).unwrap();
        std::os::unix::fs::symlink(&out, ok.join("dirlink")).unwrap();
        std::os::unix::fs::symlink(&ok, d.join("alias")).unwrap();
        let s = Scope::new(std::slice::from_ref(&ok), &[d.join("lib")]);
        assert!(s.check(&ok.join("link.md")).unwrap_err().contains("isn't in a folder"));
        assert!(s.check(&ok.join("dirlink/secret.md")).unwrap_err().contains("isn't in a folder"));
        assert!(s.check(&d.join("alias/draft.md")).is_ok());
        // approved by its link: files are compared where they really are
        let s = Scope::new(&[d.join("alias")], &[d.join("lib")]);
        assert!(s.check(&ok.join("draft.md")).is_ok());
        assert!(s.check(&d.join("alias/link.md")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Adding and removing folders in the list: canonical, once each, never the library (or a
    /// folder inside it) or a whole disk, a missing folder refused.
    #[test]
    fn the_list_of_folders() {
        let d = tmp("list");
        let f = d.join("handoff/agent-folders.json");
        let lib = d.join("Library");
        let a = d.join("Grant");
        std::fs::create_dir_all(lib.join("papers")).unwrap();
        std::fs::create_dir_all(&a).unwrap();
        assert!(read_list(&f).is_empty());
        let refused = vec![lib.clone()];
        let l = add_folder(&f, &a, &refused).unwrap();
        assert_eq!(l, vec![display_path(std::fs::canonicalize(&a).unwrap())]);
        assert_eq!(add_folder(&f, &d.join("Grant/."), &refused).unwrap().len(), 1, "added once");
        assert!(add_folder(&f, &lib, &refused).unwrap_err().contains("Lunta's own folders"));
        assert!(add_folder(&f, &lib.join("papers"), &refused).unwrap_err().contains("Lunta's own folders"));
        assert!(add_folder(&f, &d.join("missing"), &refused).unwrap_err().starts_with("can't open"));
        assert!(add_folder(&f, Path::new("Grant"), &refused).is_err());
        #[cfg(unix)]
        assert!(add_folder(&f, Path::new("/"), &refused).unwrap_err().contains("whole disk"));
        // a folder around the library may be approved; the library inside it still isn't read
        add_folder(&f, &d, &refused).unwrap();
        assert_eq!(read_list(&f).len(), 2);
        let s = Scope::new(&read_list(&f), &refused);
        std::fs::write(lib.join("papers/x.txt"), "x").unwrap();
        assert!(s.check(&lib.join("papers/x.txt")).unwrap_err().contains("library folder"));
        // removed by the path as given
        assert_eq!(remove_folder(&f, &a).unwrap().len(), 1);
        assert_eq!(remove_folder(&f, &d).unwrap().len(), 0);
        // a broken file is no folders
        std::fs::write(&f, "not json").unwrap();
        assert!(read_list(&f).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// No library known (an app that hasn't opened one): nothing extra refused, not everything.
    #[test]
    fn an_empty_library_path_refuses_nothing_extra() {
        let d = tmp("empty");
        std::fs::write(d.join("draft.md"), "x").unwrap();
        let s = Scope::new(std::slice::from_ref(&d), &[PathBuf::new()]);
        assert!(s.check(&d.join("draft.md")).is_ok());
        let f = d.join("list.json");
        assert!(add_folder(&f, &d, &[PathBuf::new()]).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn inside_is_by_whole_components() {
        assert!(is_inside(Path::new("/a/b/c"), Path::new("/a/b"), false));
        assert!(is_inside(Path::new("/a/b"), Path::new("/a/b"), false));
        assert!(!is_inside(Path::new("/a/bc"), Path::new("/a/b"), false));
        assert!(!is_inside(Path::new("/a"), Path::new("/a/b"), false));
        assert_eq!(lexical(Path::new("/a/b/../../c/./d")), PathBuf::from("/c/d"));
        assert_eq!(lexical(Path::new("/../x")), PathBuf::from("/x"));
    }

    /// attach_pdf's files: inside the home folder (or an approved folder) where they really are,
    /// never in the library, and not through a link to somewhere else.
    #[test]
    fn own_files_are_in_the_home_folder_only() {
        let d = tmp("own");
        let home = d.join("home");
        let lib = home.join("Lunta Library");
        let out = d.join("elsewhere");
        let approved = d.join("approved");
        for x in [home.join("Downloads"), lib.join("papers/p1"), out.clone(), approved.clone()] {
            std::fs::create_dir_all(x).unwrap();
        }
        for f in [home.join("Downloads/smith.pdf"), lib.join("papers/p1/paper.pdf"), out.join("secret.pdf"), approved.join("a.pdf")] {
            std::fs::write(f, "%PDF-1.4\n%%EOF\n").unwrap();
        }
        let refused = vec![lib.clone()];
        let check = |p: &Path| check_own_file(p, &home, &[], &refused);

        let c = check(&home.join("Downloads/smith.pdf")).unwrap();
        assert_eq!(c, std::fs::canonicalize(home.join("Downloads/smith.pdf")).unwrap());
        assert!(check(&home.join("Downloads/../Downloads/smith.pdf")).is_ok());

        for bad in [out.join("secret.pdf"), out.join("none.pdf"), home.join("../elsewhere/secret.pdf"), approved.join("a.pdf")] {
            let e = check(&bad).unwrap_err();
            assert!(e.contains("isn't in your home folder"), "{}: {e}", bad.display());
        }
        // missing inside: says it can't be read
        assert!(check(&home.join("Downloads/none.pdf")).unwrap_err().starts_with("can't read"));
        assert!(check(&lib.join("papers/p1/paper.pdf")).unwrap_err().contains("library folder"));
        assert!(check(&home.join("Downloads/../Lunta Library/papers/p1/paper.pdf")).unwrap_err().contains("library folder"));
        assert!(check(Path::new("smith.pdf")).unwrap_err().contains("absolute"));
        // an approved folder outside the home folder
        assert!(check_own_file(&approved.join("a.pdf"), &home, std::slice::from_ref(&approved), &refused).is_ok());
        // a home that is a whole disk allows nothing
        assert!(check_own_file(&out.join("secret.pdf"), Path::new("/"), &[], &refused).unwrap_err().contains("isn't in your home folder"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(out.join("secret.pdf"), home.join("Downloads/link.pdf")).unwrap();
            std::os::unix::fs::symlink(lib.join("papers/p1/paper.pdf"), home.join("Downloads/lib.pdf")).unwrap();
            std::os::unix::fs::symlink(&lib, home.join("shortcut")).unwrap();
            assert!(check(&home.join("Downloads/link.pdf")).unwrap_err().contains("isn't in your home folder"));
            assert!(check(&home.join("Downloads/lib.pdf")).unwrap_err().contains("library folder"));
            assert!(check(&home.join("shortcut/papers/p1/paper.pdf")).unwrap_err().contains("library folder"));
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
