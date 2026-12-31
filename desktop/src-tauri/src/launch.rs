//! Files and links opened from outside Lunta. A second launch can arrive before the first
//! window has loaded, or while the user is still choosing a library.

use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, Url};

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Action {
    Open { id: String, highlight: String, find: String },
    Cite { doi: String, arxiv: String, reference: String },
    File { path: String },
}

fn link(url: &Url) -> Option<Action> {
    if url.scheme() != "lunta" || !matches!(url.path(), "" | "/") || !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let get = |key: &str| url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    match url.host_str()?.to_ascii_lowercase().as_str() {
        "open" => {
            let id = get("id");
            (!id.is_empty()).then(|| Action::Open { id, highlight: get("highlight"), find: get("find").chars().take(200).collect() })
        }
        "cite" => {
            // cite_paper can add a paper. Don't let a web link stand in for its DOI.
            let doi = get("doi");
            let arxiv = get("arxiv");
            let reference = get("ref");
            if !doi.is_empty() && (!doi.starts_with("10.") || !doi.contains('/')) {
                return None;
            }
            if !arxiv.is_empty() && !regex::Regex::new(r"(?i)^(\d{4}\.\d{4,5}|[a-z.-]+/\d{7})(v\d+)?$").unwrap().is_match(&arxiv) {
                return None;
            }
            (!doi.is_empty() || !arxiv.is_empty() || !reference.is_empty()).then_some(Action::Cite { doi, arxiv, reference })
        }
        _ => None,
    }
}

/// Both argv lists include the executable. Relative paths belong to the process that sent them.
fn actions(argv: &[String], cwd: &Path) -> Vec<Action> {
    argv.iter().skip(1).filter_map(|arg| {
        if arg.starts_with('-') {
            return None;
        }
        let path = if Path::new(arg).is_absolute() {
            arg.into()
        } else if let Ok(url) = Url::parse(arg) {
            if url.scheme() != "file" {
                return link(&url);
            }
            url.to_file_path().ok()?
        } else {
            cwd.join(arg)
        };
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pdf" | "bib" | "ris" => Some(Action::File { path: path.to_str()?.to_string() }),
            _ => None,
        }
    }).collect()
}

pub struct Pending(Mutex<Vec<Action>>);

impl Pending {
    pub fn new() -> Self {
        let args: Vec<_> = std::env::args_os().map(|s| s.to_string_lossy().into_owned()).collect();
        Self(Mutex::new(actions(&args, &std::env::current_dir().unwrap_or_default())))
    }
}

#[tauri::command]
pub fn take_launches(pending: State<'_, Pending>) -> Vec<Action> {
    std::mem::take(&mut *pending.0.lock().unwrap())
}

fn receive(app: &AppHandle, actions: Vec<Action>) {
    if !actions.is_empty() {
        app.state::<Pending>().0.lock().unwrap().extend(actions);
        let _ = app.emit_to("main", "launch", ());
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn forward(app: &AppHandle, args: Vec<String>, cwd: String) {
    receive(app, actions(&args, Path::new(&cwd)));
}

#[cfg(any(windows, target_os = "linux"))]
pub fn listen(app: &AppHandle) {
    use tauri_plugin_deep_link::DeepLinkExt;

    // An AppImage may have no desktop entry, and can move between launches.
    #[cfg(target_os = "linux")]
    if app.env().appimage.is_some() {
        if let Err(e) = app.deep_link().register_all() {
            eprintln!("Couldn't register lunta:// links: {e}");
        }
    }
    // Single-instance forwards argv itself. Leave its optional deep-link feature off so
    // the same citation doesn't also arrive here as a URL event.
    let handle = app.clone();
    app.deep_link().on_open_url(move |event| {
        receive(&handle, event.urls().iter().filter_map(link).collect());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Vec<Action> {
        actions(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), Path::new("work"))
    }

    #[test]
    fn open_at_highlight_or_passage() {
        assert_eq!(parse(&["app", "lunta://open?id=p", "lunta://open/?highlight=h-1&id=p&find=R%26D%20%C3%A5%2B"]), vec![
            Action::Open { id: "p".into(), highlight: "".into(), find: "".into() },
            Action::Open { id: "p".into(), highlight: "h-1".into(), find: "R&D å+".into() },
        ]);
        let long = format!("lunta://open?id=p&find={}", "å".repeat(220));
        assert!(matches!(&parse(&["app", &long])[..], [Action::Open { find, .. }] if find == &"å".repeat(200)));
    }

    #[test]
    fn files_and_citations_in_order() {
        let file = |name: &str| Action::File { path: Path::new("work").join(name).display().to_string() };
        let cite = |doi: &str, arxiv: &str, reference: &str| Action::Cite { doi: doi.into(), arxiv: arxiv.into(), reference: reference.into() };
        assert_eq!(parse(&["app.pdf", "Two words.PDF", "lunta://cite?doi=10.1038%2Fx", "a.bib", "lunta://cite?arxiv=2101.01234",
            "b.Ris", "lunta://cite?ref=A%20%26%20B"]), vec![
            file("Two words.PDF"), cite("10.1038/x", "", ""), file("a.bib"), cite("", "2101.01234", ""), file("b.Ris"), cite("", "", "A & B"),
        ]);
    }

    #[test]
    fn absolute_path_and_file_url() {
        let path = if cfg!(windows) { r"C:\A B.pdf" } else { "/tmp/A B.pdf" };
        let url = Url::from_file_path(path).unwrap();
        assert_eq!(parse(&["app", path, url.as_str()]), vec![Action::File { path: path.into() }, Action::File { path: path.into() }]);
    }

    #[test]
    fn ignores_flags_unrelated_urls_and_incomplete_links() {
        assert!(parse(&["app", "--output=a.pdf", "x.zip", "https://example.org/a.pdf", "lunta://localhost/epub/a.pdf",
            "lunta://open?find=text", "lunta://open?id=%20", "lunta://cite?ref=", "lunta://cite?doi=https://example.org",
            "lunta://other?id=a", "lunta://user@open?id=a"]).is_empty());
    }
}
