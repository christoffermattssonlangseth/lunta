//! Local endpoint for the Lunta browser extension, on 127.0.0.1:47480 only: the same protocol as
//! Lunta for Mac (apple/Mac/ExtensionServer.swift), so the Chrome extension works with Lunta on
//! Windows and Linux.
//!
//!   GET  /status?doi=…&title=…   → {"inLibrary":bool,"id":…,"hasPdf":bool,"hasReadingView":bool,"title":…}
//!   GET /folders, /tags → [{id, name, path}], [name]
//!   POST /save   {doi,pmid,title,authors,journal,date,url,abstract,folder?,tags?,note?} → status
//!   POST /lookup {items:[{doi?,pmid?,title?}]} → {results:[status]}
//!   POST /save-many {items:[meta],folder?,tags?} → {results:[status or {error}]} (up to 50)
//!   POST /pdf?id=…   (body: PDF bytes)                          → status JSON
//!   POST /pdf?name=… (no id: add / match a standalone PDF)        → status JSON
//!   POST /fulltext[?dryRun=1]  {url, html, liveHtml?, doi?, title?, images:[{urls:[…], base64}],
//!                               imagesSkipped?, dryRun?}
//!        "Use this page's full text": the article page becomes the paper's reading view (see
//!        lunta_core::pagetext: highlights must still be found, the old reading view is backed up
//!        to <app data>/backups) → status JSON + {outcome, message, words, images, highlights,
//!        unmatched, backup?, notes, reader, dryRun}; 422 + {error} if the page can't be made
//!        into a reading view.
//!   GET/POST /cite/…   citing in Google Docs from the extension: the citation API (citeapi.rs)
//!   POST /pair/begin {browser}, POST /pair {code, browser} → {key}, GET /pair/status → {paired},
//!   POST /pair/forget: pairing (pairing.rs)
//!
//! Only the paired browser extension is answered: every request but /pair… must carry the key it
//! got when it paired (X-Lunta-Key; 401 {error, pair: true} without it), a request with a web
//! page's Origin is refused, and so is any Host but 127.0.0.1 / localhost on this port (a web
//! page's name pointed here, DNS rebinding).

use crate::{add, AppState};
use lunta_core::convert::{Options, PageImage};
use lunta_core::model::{Annotation, AnnotationKind, Paper, PaperMeta};
use lunta_core::pagetext::{self, PageSubmission};
use lunta_core::{BrowserPaperQuery, Library};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use crate::pairing::{self, Pairing};


pub const PORT: u16 = 47480;
/// Requests larger than this (a page with its figures) are dropped.
const MAX_REQUEST: usize = 300 * 1024 * 1024;

/// Starts the endpoint in the background. If the port is taken (e.g. another Lunta is running),
/// the extension talks to that one and this one does without.
pub fn start(app: AppHandle) {
    // a debug build may be given another port (to test beside the real app)
    let chosen: Option<u16> =
        if cfg!(debug_assertions) { std::env::var("LUNTA_EXTENSION_PORT").ok().and_then(|p| p.parse().ok()) } else { None };
    // on a Mac (where this app runs only for testing) the port is Lunta for Mac's
    if cfg!(target_os = "macos") && chosen.is_none() {
        return;
    }
    let port = chosen.unwrap_or(PORT);
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Lunta: the browser extension endpoint (127.0.0.1:{port}) is not available: {e}");
            return;
        }
    };
    let pair = pairings(&app);
    serve(listener, Arc::new(move || app_context(&app, port, pair.clone())));
}

static PAIRING: OnceLock<Arc<Pairing>> = OnceLock::new();

/// The browsers paired with this app (kept in the settings), shared by the endpoint and the window.
pub(crate) fn pairings(app: &AppHandle) -> Arc<Pairing> {
    PAIRING
        .get_or_init(|| {
            let state = app.state::<AppState>();
            let list = state.settings.lock().unwrap().extension_pairings.clone();
            let a = app.clone();
            Arc::new(Pairing::new(list, move |l: &[pairing::Paired]| {
                let state = a.state::<AppState>();
                let mut s = state.settings.lock().unwrap();
                s.extension_pairings = l.to_vec();
                let _ = crate::settings::save(&state.config_dir, &s);
            }))
        })
        .clone()
}

/// What a request works with: the open library, where backups go, and how the window hears of it.
pub(crate) struct Ctx {
    pub lib: Option<Arc<Library>>,
    pub backups: PathBuf,
    /// where journal styles (CSL) are kept, for citing
    pub csl_cache: PathBuf,
    /// (event, payload) to the window: "status" (progress), "extension" (the library changed)
    pub notify: Arc<dyn Fn(&str, &str) + Send + Sync>,
    /// a paper's reading view changed: forget where it was unpacked
    pub forget_book: Arc<dyn Fn(&str) + Send + Sync>,
    /// no network lookups (tests)
    pub offline: bool,
    /// the port this endpoint is on (the Host requests must name)
    pub port: u16,
    /// the paired browsers (pairing.rs)
    pub pairing: Arc<Pairing>,
}

fn app_context(app: &AppHandle, port: u16, pairing: Arc<Pairing>) -> Ctx {
    let state = app.state::<AppState>();
    let (a, b) = (app.clone(), app.clone());
    Ctx {
        lib: state.lib().ok(),
        backups: app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("Lunta")).join("backups"),
        csl_cache: app.path().app_cache_dir().unwrap_or_else(|_| std::env::temp_dir().join("Lunta")).join("citations"),
        notify: Arc::new(move |event: &str, payload: &str| {
            // the extension's "Open", and the code to pair it: bring the window to the front too
            if event == "open" || event == "extension-pairing" {
                if let Some(w) = a.get_webview_window("main") {
                    let _ = w.unminimize();
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            let _ = a.emit(event, payload.to_string());
        }),
        forget_book: Arc::new(move |id: &str| {
            b.state::<AppState>().books.lock().unwrap().remove(id);
        }),
        offline: false,
        port,
        pairing,
    }
}

/// Answers requests on `listener` (each on its own thread) until the app quits.
pub(crate) fn serve(listener: TcpListener, ctx: Arc<dyn Fn() -> Ctx + Send + Sync>) {
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let ctx = ctx.clone();
            std::thread::spawn(move || handle(&ctx(), conn));
        }
    });
}

// ---- HTTP plumbing ----

pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

fn handle(cx: &Ctx, mut conn: TcpStream) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(120)));
    let Some(req) = read_request(&mut conn) else { return };
    let (status, body) = route(cx, &req);
    let _ = respond(&mut conn, status, &body, req.headers.get("origin").map(String::as_str));
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Reads a request: the headers, then the full body (per Content-Length).
fn read_request(conn: &mut impl Read) -> Option<Request> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 1 << 16];
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        let n = conn.read(&mut chunk).ok()?;
        if n == 0 || buf.len() > 1 << 20 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let mut req = parse_head(&String::from_utf8_lossy(&buf[..head_end]))?;
    let len: usize = req.headers.get("content-length").and_then(|l| l.trim().parse().ok()).unwrap_or(0);
    if len > MAX_REQUEST {
        return None;
    }
    let mut body = buf.split_off(head_end + 4);
    while body.len() < len {
        let n = conn.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    req.body = body;
    Some(req)
}

pub(crate) fn parse_head(head: &str) -> Option<Request> {
    let mut lines = head.split("\r\n");
    let first: Vec<&str> = lines.next()?.split(' ').collect();
    if first.len() < 2 {
        return None;
    }
    let target = first[1];
    let (path, q) = target.split_once('?').unwrap_or((target, ""));
    let dec = |s: &str| percent_encoding::percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().to_string();
    let query = q
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (dec(k), dec(v))
        })
        .collect();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))
        .collect();
    Some(Request { method: first[0].to_string(), path: path.to_string(), query, headers, body: vec![] })
}

fn respond(conn: &mut TcpStream, status: u16, json: &Value, origin: Option<&str>) -> std::io::Result<()> {
    let body = serde_json::to_vec(json).unwrap_or_else(|_| b"{}".to_vec());
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        if status == 200 { "OK" } else { "Error" },
        body.len()
    );
    if let Some(o) = origin.filter(|o| o.starts_with("chrome-extension://") || o.starts_with("safari-web-extension://") || o.starts_with("moz-extension://")) {
        head += &format!("Access-Control-Allow-Origin: {o}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\n");
        head += "Access-Control-Allow-Headers: Content-Type, X-Margins-Client, X-Lunta-Key\r\nAccess-Control-Allow-Private-Network: true\r\n";
    }
    head += "\r\n";
    conn.write_all(head.as_bytes())?;
    conn.write_all(&body)?;
    conn.flush()
}

// ---- routes ----

/// Whether the request may use the endpoint: (status, error) if not. /pair… needs no key (it is
/// how the key is got); everything else needs the paired extension's.
pub(crate) fn gate(r: &Request, port: u16, pairing: &Pairing) -> Option<(u16, Value)> {
    let origin = r.headers.get("origin").map(String::as_str).unwrap_or("");
    // Pages with an http(s) Origin (or a sandboxed one, "null") are refused outright, and so is a
    // Host other than this computer's (a web page's own name made to point here)
    let from_web_page = !origin.is_empty() && !pairing::is_extension_origin(origin);
    if from_web_page || !pairing::host_allowed(r.headers.get("host").map(String::as_str), port) {
        return Some((403, json!({"error": "only the Lunta browser extension may use this endpoint"})));
    }
    if r.method == "OPTIONS" {
        return Some((200, json!({})));
    }
    if r.path == "/pair" || r.path.starts_with("/pair/") {
        return None;
    }
    let key = r.headers.get("x-lunta-key").map(String::as_str).unwrap_or("");
    if pairing.check(key, origin).is_none() {
        return Some((401, json!({"error": NOT_PAIRED, "pair": true})));
    }
    None
}

/// What an extension from before pairing (1.4.3) shows; the updated one says it with its own button.
pub(crate) const NOT_PAIRED: &str = "Lunta now pairs with the browser extension once. Update the Lunta extension (or reload it), then click Pair with Lunta.";

/// /pair…: the extension asks for a code to be shown, sends the code typed, checks or forgets its key.
fn pair_route(cx: &Ctx, r: &Request) -> (u16, Value) {
    let body: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    let browser = body.get("browser").and_then(Value::as_str).unwrap_or("");
    let origin = r.headers.get("origin").map(String::as_str).unwrap_or("");
    let key = r.headers.get("x-lunta-key").map(String::as_str).unwrap_or("");
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/pair/status") => (200, json!({"pairing": true, "paired": cx.pairing.check(key, origin).is_some()})),
        ("POST", "/pair/begin") => match cx.pairing.begin(browser, false) {
            Ok(shown) => {
                (cx.notify)("extension-pairing", &serde_json::to_string(&shown).unwrap_or_default());
                (200, json!({"ok": true, "expiresIn": shown.expires_in}))
            }
            Err(e) => (403, json!({"error": e.message(), "kind": "again"})),
        },
        ("POST", "/pair") => match cx.pairing.finish(body.get("code").and_then(Value::as_str).unwrap_or(""), browser, origin) {
            Ok((key, p)) => {
                (cx.notify)("extension-paired", &p.browser);
                (200, json!({"key": key, "id": p.id, "browser": p.browser}))
            }
            Err(e) => {
                if e == pairing::PairError::TooMany {
                    (cx.notify)("extension-pairing", "");
                }
                let again = matches!(e, pairing::PairError::TooMany | pairing::PairError::Locked);
                (403, json!({"error": e.message(), "kind": if again { "again" } else { "code" }}))
            }
        },
        ("POST", "/pair/forget") => match cx.pairing.check(key, origin) {
            Some(p) => {
                cx.pairing.unpair(&p.id);
                (cx.notify)("extension-paired", "");
                (200, json!({"ok": true}))
            }
            None => (200, json!({"ok": true})),
        },
        _ => (404, json!({"error": "not found"})),
    }
}

fn route(cx: &Ctx, r: &Request) -> (u16, Value) {
    // test hook, debug builds in scripted runs only (LUNTA_DEV_EVAL_DIR): the code shown, as on the Mac
    if cfg!(debug_assertions) && r.method == "GET" && r.path == "/debug/paircode" && std::env::var("LUNTA_DEV_EVAL_DIR").is_ok() {
        return (200, json!({"code": cx.pairing.shown().map(|s| s.code).unwrap_or_default()}));
    }
    if let Some(refused) = gate(r, cx.port, &cx.pairing) {
        return refused;
    }
    if r.path == "/pair" || r.path.starts_with("/pair/") {
        return pair_route(cx, r);
    }
    let Some(lib) = cx.lib.clone() else { return (503, json!({"error": "library not open"})) };
    if r.path.starts_with("/cite/") {
        let out = crate::citeapi::route(&lib, &cx.csl_cache.to_string_lossy(), &r.method, &r.path, &r.query, &r.body);
        if r.path == "/cite/add" && out.1.get("added").and_then(Value::as_bool) == Some(true) {
            changed(cx, "Added a paper you cited (Resolve Citations).");
        }
        return out;
    }
    let q = |k: &str| r.query.get(k).cloned().unwrap_or_default();
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/status") => {
            // (never a protected paper: kept away from AI or added without lookups, as find_paper)
            let p = find_page_paper(&lib, &q("doi"), &q("pmid"), &q("title")).or_else(|| {
                if q("url").is_empty() { None } else { lib.find_by_url(q("url")).filter(|p| !p.keep_from_ai && !p.no_lookups) }
            });
            (200, status(p.as_ref()))
        }
        // a web page or blog post (no paper on it): saved with the page as the browser has it
        ("POST", "/webpage") => {
            let Ok(Value::Object(j)) = serde_json::from_slice::<Value>(&r.body) else {
                return (400, json!({"error": "bad JSON"}));
            };
            let s = |k: &str| j.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            if !s("url").starts_with("http") {
                return (400, json!({"error": "Expected the page's address."}));
            }
            let html = Some(s("html")).filter(|h| !h.trim().is_empty());
            match add::add_web_page(&lib, &s("url"), html, &logger(cx)) {
                Ok(a) => {
                    changed(cx, "Saved a web page from the browser.");
                    let mut out = status(lib.paper(a.paper.id.clone()).as_ref());
                    out["message"] = json!(a.note.unwrap_or_else(|| "Saved as a web page, with a reading view.".into()));
                    (200, out)
                }
                Err(e) => {
                    (cx.notify)("status", "");
                    (422, json!({"error": e}))
                }
            }
        }
        ("GET", "/folders") => (200, folders(&lib)),
        ("GET", "/tags") => (200, json!(lib.tags())),
        ("POST", "/lookup" | "/save-many") => {
            let Ok(Value::Object(j)) = serde_json::from_slice::<Value>(&r.body) else {
                return (400, json!({"error": "bad JSON"}));
            };
            let Some(items) = j.get("items").and_then(Value::as_array).filter(|a| a.iter().all(Value::is_object)) else {
                return (400, json!({"error": "Expected a list of papers."}));
            };
            if r.path == "/lookup" {
                let queries = items.iter().map(|item| {
                    let s = |k: &str| item.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
                    BrowserPaperQuery { doi: s("doi"), pmid: s("pmid"), title: s("title") }
                }).collect();
                let results: Vec<_> = lib.lookup_browser_papers(queries).iter().map(|p| status(p.as_ref())).collect();
                return (200, json!({"results": results}));
            }
            if items.len() > 50 {
                return (400, json!({"error": "Save up to 50 papers at a time."}));
            }
            let mut results = Vec::new();
            for item in items {
                // Space out online lookups, including across successive requests from the panel.
                if !cx.offline {
                    std::thread::sleep(Duration::from_millis(350));
                }
                results.push(save_one(cx, &lib, item.as_object().unwrap(), &j, false).1);
            }
            (200, json!({"results": results}))
        }
        ("POST", "/save") => {
            let Ok(Value::Object(j)) = serde_json::from_slice::<Value>(&r.body) else {
                return (400, json!({"error": "bad JSON"}));
            };
            save_one(cx, &lib, &j, &j, true)
        }
        // the extension's "Open" (no lunta:// link, which browsers ask about on every site)
        ("POST", "/open") => {
            let id = q("id");
            if lib.paper(id.clone()).is_none() {
                return (404, json!({"error": "unknown paper"}));
            }
            (cx.notify)("open", &id);
            (200, json!({"ok": true}))
        }
        ("POST", "/findpdf") => {
            let id = q("id");
            let Some(p) = lib.paper(id.clone()) else { return (404, json!({"error": "unknown paper"})) };
            let p = if p.has_pdf { Some(p) } else { find_pdf(cx, &lib, &id) };
            if p.as_ref().is_some_and(|p| p.has_pdf) {
                changed(cx, "Found a free PDF.");
            }
            (200, status(p.as_ref()))
        }
        ("POST", "/pdf") => {
            if !r.body.starts_with(b"%PDF") {
                return (400, json!({"error": "not a PDF"}));
            }
            let id = q("id");
            if id.is_empty() {
                // a PDF on its own (e.g. open in Chrome's viewer): add it as a new paper or match it by DOI
                let mut name = q("name");
                if name.is_empty() {
                    name = "paper.pdf".into();
                }
                let p = add_pdf(&lib, &r.body, &name);
                if p.is_some() {
                    changed(cx, "PDF saved from the browser.");
                }
                return (if p.is_none() { 500 } else { 200 }, status(p.as_ref()));
            }
            if lib.paper(id.clone()).is_none() {
                return (404, json!({"error": "unknown paper"}));
            }
            // only if it has none: saving from the browser never replaces a PDF (and the highlights
            // made in it); Replace PDF… in the app does, after asking
            if let Err(e) = lib.add_missing_files(id.clone(), Some(r.body.clone()), None, None) {
                return (500, json!({"error": e.to_string()}));
            }
            changed(cx, "PDF saved from the browser.");
            if lib.paper(id.clone()).map_or(false, |p| !p.has_epub) {
                let (notify, lib, id) = (cx.notify.clone(), lib.clone(), id.clone());
                std::thread::spawn(move || {
                    let n = notify.clone();
                    let log = add::Logger(Arc::new(move |m: &str| n("status", m)));
                    if add::make_reading_view(&lib, &id, &log).is_ok() {
                        notify("extension", "Reading view made from the PDF.");
                    }
                });
            }
            (200, status(lib.paper(id).as_ref()))
        }
        ("POST", "/fulltext") => full_text(cx, &lib, r),
        _ => (404, json!({"error": "not found"})),
    }
}

fn status(p: Option<&Paper>) -> Value {
    match p {
        None => json!({"inLibrary": false}),
        Some(p) => json!({"inLibrary": true, "id": p.id, "title": p.meta.title, "hasPdf": p.has_pdf, "hasReadingView": p.has_epub}),
    }
}

/// The library changed: the window reloads and says why.
fn changed(cx: &Ctx, message: &str) {
    (cx.notify)("extension", message);
}

fn logger(cx: &Ctx) -> add::Logger {
    let n = cx.notify.clone();
    add::Logger(Arc::new(move |m: &str| n("status", m)))
}

fn folders(lib: &Library) -> Value {
    let list = lib.collections();
    let by_id: HashMap<_, _> = list.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut rows = Vec::new();
    for folder in &list {
        let mut names = Vec::new();
        let mut seen = HashSet::new();
        let mut next = Some(folder);
        while let Some(f) = next {
            if !seen.insert(&f.id) { break; }
            names.push(f.name.as_str());
            next = f.parent.as_deref().and_then(|id| by_id.get(id).copied());
        }
        names.reverse();
        rows.push(json!({"id": folder.id, "name": folder.name, "path": names.join(" › ")}));
    }
    rows.sort_by_cached_key(|f| f["path"].as_str().unwrap_or("").to_lowercase());
    Value::Array(rows)
}

// As /status, with the PMID before the title. Both identifier lookups exclude protected papers.
fn find_page_paper(lib: &Library, doi: &str, pmid: &str, title: &str) -> Option<Paper> {
    pagetext::find_paper(lib, doi, "")
        .or_else(|| if pmid.is_empty() { None } else { lib.find_by_input(format!("PMID: {pmid}")) })
        .or_else(|| pagetext::find_paper(lib, "", title))
}

fn save_one(cx: &Ctx, lib: &Library, meta: &Map<String, Value>, options: &Map<String, Value>, single: bool) -> (u16, Value) {
    let folder = options.get("folder").and_then(Value::as_str).unwrap_or("");
    if !folder.is_empty() && !lib.collections().iter().any(|f| f.id == folder) {
        return (422, json!({"error": "That folder is gone. Choose another folder."}));
    }
    let mut p = match save(cx, lib, meta) {
        Ok(p) => p,
        Err(why) => return (422, json!({"error": why})),
    };
    let organize = || -> lunta_core::model::Result<()> {
        if !folder.is_empty() {
            lib.set_membership(folder.into(), p.id.clone(), true)?;
        }
        if let Some(tags) = options.get("tags").and_then(Value::as_array) {
            for tag in tags.iter().filter_map(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) {
                lib.set_tag(p.id.clone(), tag.into(), true)?;
            }
        }
        let note = options.get("note").and_then(Value::as_str).unwrap_or("").trim();
        if single && !note.is_empty() {
            lib.save_annotation(Annotation {
                id: String::new(), paper_id: p.id.clone(), kind: AnnotationKind::Note, color: "yellow".into(),
                location: "paper".into(), position: String::new(), quote: String::new(), prefix: String::new(),
                suffix: String::new(), note: note.into(), created: 0, modified: 0, spans: String::new(),
            })?;
        }
        Ok(())
    };
    if let Err(e) = organize() {
        changed(cx, "Saved from the browser.");
        return (422, json!({"error": format!("The paper was saved, but Lunta couldn't file it: {e}")}));
    }
    if !p.has_pdf && meta.get("findPdf").and_then(Value::as_bool) == Some(true) {
        p = find_pdf(cx, lib, &p.id).unwrap_or(p);
    }
    changed(cx, "Saved from the browser.");
    (200, status(Some(&p)))
}

fn save(cx: &Ctx, lib: &Library, j: &Map<String, Value>) -> Result<Paper, String> {
    let s = |k: &str| j.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let (doi, title) = (s("doi"), s("title"));
    if let Some(p) = find_page_paper(lib, &doi, &s("pmid"), &title) {
        return Ok(p);
    }
    // why the lookups failed, for when the page doesn't say enough either
    let mut why = vec![];
    if !doi.is_empty() && !cx.offline {
        match add::add(lib, &doi, &logger(cx)) {
            Ok(_) => {
                if let Some(p) = lib.find_by_doi_to_add(doi.clone()) {
                    return Ok(p);
                }
            }
            Err(e) => why.push(e),
        }
    }
    // no DOI: the PubMed or PMC id (PubMed's pages), so the paper gets its details and can find a PDF
    // (arXiv's pages: the arXiv id, so it gets arXiv's details, its PDF and its source)
    let (pmid, pmcid, arxiv) = (s("pmid"), s("pmcid"), s("arxiv"));
    let arxiv_input = if arxiv.is_empty() { String::new() } else { format!("arXiv:{arxiv}") };
    if !cx.offline {
        let pmid_input = if pmid.is_empty() { String::new() } else { format!("PMID: {pmid}") };
        for input in [&pmcid, &pmid_input, &arxiv_input] {
            if !input.is_empty() {
                match add::add(lib, input, &logger(cx)) {
                    Ok(a) => return Ok(a.paper),
                    Err(e) => why.push(e),
                }
            }
        }
    }
    // no DOI (or lookup failed): save what the page told us (its date as ISO, its abstract without markup)
    let meta = lunta_core::clean_page_meta(PaperMeta {
        title,
        authors: j
            .get("authors")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        journal: s("journal"),
        date: s("date"),
        doi,
        pmid,
        pmcid,
        arxiv,
        url: s("url"),
        abstract_text: s("abstract"),
        ..Default::default()
    });
    if meta.title.is_empty() {
        let ids = [&meta.doi, &meta.pmcid, &meta.pmid, &arxiv_input].iter().filter(|x| !x.is_empty()).map(|x| x.as_str()).collect::<Vec<_>>().join(", ");
        return Err(if ids.is_empty() {
            "This page gives no title or DOI Lunta can read. Add the paper in Lunta by its DOI or link.".into()
        } else {
            format!(
                "Lunta couldn't look up {ids}{}, and the page gives no title to save it by.",
                why.first().map(|w| format!(" ({})", w.lines().next().unwrap_or(w).trim_end_matches('.'))).unwrap_or_default()
            )
        });
    }
    lib.add_paper(meta, None, None, None).map_err(|e| format!("Lunta couldn't save “{}”: {e}", s("title")))
}

/// Looks for a free, legal PDF of a paper (as File › Find PDF does) and makes its reading view if it
/// has none; the paper as it is afterwards.
fn find_pdf(cx: &Ctx, lib: &Library, id: &str) -> Option<Paper> {
    if !cx.offline {
        if let Ok(Some(_)) = lib.find_pdf(id.to_string()) {
            if lib.paper(id.to_string()).is_some_and(|p| !p.has_epub) {
                let _ = add::make_reading_view(lib, id, &logger(cx));
            }
            (cx.forget_book)(id);
        }
    }
    lib.paper(id.to_string())
}

/// A PDF on its own: matched to a paper by its DOI, else added (the converter reads it).
fn add_pdf(lib: &Library, data: &[u8], name: &str) -> Option<Paper> {
    let dir = std::env::temp_dir().join(format!("lunta-pdf-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).ok()?;
    let mut file_name: String = name.chars().filter(|c| !matches!(c, '/' | '\\' | ':' | '\0')).collect();
    if file_name.trim().is_empty() {
        file_name = "paper.pdf".into();
    }
    if !file_name.to_lowercase().ends_with(".pdf") {
        file_name += ".pdf";
    }
    let path = dir.join(file_name);
    let r = std::fs::write(&path, data).ok().and_then(|_| lib.add_from_pdf(path.to_string_lossy().to_string(), None).ok());
    let _ = std::fs::remove_dir_all(&dir);
    r.map(|a| a.paper)
}

fn pages_in_progress() -> &'static Mutex<HashSet<String>> {
    static P: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(HashSet::new()))
}

/// The JSON the extension posts to /fulltext. None if it has no page.
pub(crate) fn submission(body: &[u8]) -> Option<(PageSubmission, bool)> {
    let Ok(Value::Object(j)) = serde_json::from_slice::<Value>(body) else { return None };
    let s = |k: &str| j.get(k).and_then(Value::as_str).map(String::from);
    let html = s("html").filter(|h| !h.is_empty()).or_else(|| s("liveHtml").filter(|h| !h.is_empty()))?;
    let mut images = Vec::new();
    for i in j.get("images").and_then(Value::as_array).into_iter().flatten() {
        let Some(data) = i.get("base64").and_then(Value::as_str).and_then(base64_decode).filter(|d| !d.is_empty()) else {
            continue;
        };
        let mut urls: Vec<String> =
            i.get("urls").and_then(Value::as_array).into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect();
        if let Some(u) = i.get("url").and_then(Value::as_str) {
            urls.push(u.to_string());
        }
        images.push(PageImage { urls, data });
    }
    let sub = PageSubmission {
        paper_id: None,
        html,
        live_html: s("liveHtml"),
        url: s("url").unwrap_or_default(),
        doi: s("doi").unwrap_or_default(),
        title: s("title").unwrap_or_default(),
        images,
        images_skipped: j.get("imagesSkipped").and_then(Value::as_u64).unwrap_or(0) as u32,
    };
    Some((sub, j.get("dryRun").and_then(Value::as_bool).unwrap_or(false)))
}

fn full_text(cx: &Ctx, lib: &Library, r: &Request) -> (u16, Value) {
    let Some((sub, dry_in_body)) = submission(&r.body) else {
        return (400, json!({"error": "Expected JSON with the page's html."}));
    };
    let dry = dry_in_body || r.query.get("dryRun").map(String::as_str) == Some("1");
    let key = if sub.url.is_empty() { sub.doi.clone() } else { sub.url.clone() };
    if !pages_in_progress().lock().unwrap().insert(key.clone()) {
        return (409, json!({"error": "Lunta is already working on this page."}));
    }
    let host = url_host(&sub.url);
    (cx.notify)("status", &format!("Making a reading view from {host}…"));
    let log = logger(cx);
    let opts = Options { log: Some(Box::new(move |m: &str| log.say(m.trim()))), offline: cx.offline, doi: None, work_type: None, ..Default::default() };
    let result = pagetext::use_page_full_text(lib, &sub, &cx.backups, dry, &opts);
    pages_in_progress().lock().unwrap().remove(&key);
    match result {
        Ok(o) => {
            let mut j = match status(o.paper_id.as_ref().and_then(|id| lib.paper(id.clone())).as_ref()) {
                Value::Object(m) => m,
                _ => Map::new(),
            };
            j.extend(o.to_json());
            if !dry {
                if let Some(id) = &o.paper_id {
                    (cx.forget_book)(id);
                }
                changed(cx, &o.message);
            }
            (200, Value::Object(j))
        }
        Err(e) => {
            (cx.notify)("status", "");
            (422, json!({"error": e}))
        }
    }
}

fn url_host(u: &str) -> String {
    let rest = u.split("://").nth(1).unwrap_or("");
    let h = rest.split(['/', '?', '#']).next().unwrap_or("");
    if h.is_empty() {
        "the page".into()
    } else {
        h.to_string()
    }
}

/// Standard base64 (what the extension's `btoa` gives); None if malformed.
pub(crate) fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        match chunk.len() {
            4 => out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]),
            3 => out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8]),
            2 => out.push((n >> 16) as u8),
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(head: &str) -> Request {
        parse_head(head).unwrap()
    }

    fn paired() -> (Pairing, String) {
        let p = Pairing::new(vec![], |_: &[pairing::Paired]| {});
        let code = p.begin("Chrome", false).unwrap().code;
        let (key, _) = p.finish(&code, "Chrome", "chrome-extension://abc").unwrap();
        (p, key)
    }

    #[test]
    fn only_the_paired_extension_may_use_it() {
        let (p, key) = paired();
        let h = |extra: &str| format!("Host: 127.0.0.1:47480\r\nOrigin: chrome-extension://abc\r\n{extra}");
        let ok = req(&format!("GET /status?doi=10.1%2Fx&title=A+title HTTP/1.1\r\n{}", h(&format!("X-Lunta-Key: {key}"))));
        assert_eq!(ok.query["doi"], "10.1/x");
        assert_eq!(ok.query["title"], "A title");
        assert!(gate(&ok, PORT, &p).is_none());
        // the old fixed header alone (what any program on this computer could send): pair first
        let old = req(&format!("GET /status HTTP/1.1\r\n{}", h("X-Margins-Client: extension")));
        let (st, j) = gate(&old, PORT, &p).unwrap();
        assert_eq!((st, j["pair"].clone()), (401, json!(true)));
        // no Origin (curl) with the old header: the same
        assert_eq!(gate(&req("POST /save HTTP/1.1\r\nHost: 127.0.0.1:47480\r\nX-Margins-Client: extension"), PORT, &p).unwrap().0, 401);
        // no Origin with the key: fine (the key is what counts)
        assert!(gate(&req(&format!("GET /status HTTP/1.1\r\nHost: localhost:47480\r\nX-Lunta-Key: {key}")), PORT, &p).is_none());
        // a wrong key, another extension's Origin, a web page, another Host
        assert_eq!(gate(&req(&format!("GET /status HTTP/1.1\r\n{}", h("X-Lunta-Key: 00"))), PORT, &p).unwrap().0, 401);
        let other = format!("GET /status HTTP/1.1\r\nHost: 127.0.0.1:47480\r\nOrigin: chrome-extension://zzz\r\nX-Lunta-Key: {key}");
        assert_eq!(gate(&req(&other), PORT, &p).unwrap().0, 401);
        let page = format!("GET /status HTTP/1.1\r\nHost: 127.0.0.1:47480\r\nOrigin: https://evil.example\r\nX-Lunta-Key: {key}");
        assert_eq!(gate(&req(&page), PORT, &p).unwrap().0, 403);
        let rebound = format!("GET /status HTTP/1.1\r\nHost: evil.example:47480\r\nX-Lunta-Key: {key}");
        assert_eq!(gate(&req(&rebound), PORT, &p).unwrap().0, 403);
        assert_eq!(gate(&req(&format!("GET /status HTTP/1.1\r\nX-Lunta-Key: {key}")), PORT, &p).unwrap().0, 403);
        // Google Docs citing (/cite/…) is the same
        assert_eq!(gate(&req(&format!("POST /cite/bibliography HTTP/1.1\r\n{}", h("X-Margins-Client: extension"))), PORT, &p).unwrap().0, 401);
        // pairing itself needs no key, but still the extension's Origin and Host
        assert!(gate(&req(&format!("POST /pair/begin HTTP/1.1\r\n{}", h(""))), PORT, &p).is_none());
        assert_eq!(gate(&req("POST /pair HTTP/1.1\r\nHost: 127.0.0.1:47480\r\nOrigin: https://evil.example"), PORT, &p).unwrap().0, 403);
        assert_eq!(gate(&req(&format!("OPTIONS /fulltext HTTP/1.1\r\n{}", h(""))), PORT, &p).unwrap().0, 200);
        assert_eq!(gate(&req("OPTIONS /fulltext HTTP/1.1\r\nHost: 127.0.0.1:47480\r\nOrigin: null"), PORT, &p).unwrap().0, 403);
    }

    #[test]
    fn reads_a_full_text_submission() {
        let body = json!({"url": "https://www.cell.com/x", "html": "<html></html>", "doi": "10.1/x",
            "images": [{"urls": ["https://a/gr1.jpg"], "base64": "iVBORw0KGgo="}, {"urls": [], "base64": "@@"}],
            "imagesSkipped": 2, "dryRun": true});
        let (s, dry) = submission(&serde_json::to_vec(&body).unwrap()).unwrap();
        assert!(dry);
        assert_eq!((s.url.as_str(), s.doi.as_str(), s.images_skipped), ("https://www.cell.com/x", "10.1/x", 2));
        assert_eq!(s.images.len(), 1);
        assert_eq!(s.images[0].data, vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(submission(b"{\"url\":\"x\"}").is_none());
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
    }

    /// The endpoint over HTTP with a library in a temporary folder: "Use this page's full text"
    /// adds the paper, /status finds it, a web page is refused.
    #[test]
    fn serves_the_extension_over_http() {
        let dir = tempfile_dir();
        let lib = Library::open(
            dir.join("lib").to_string_lossy().into(),
            dir.join("cache").to_string_lossy().into(),
            "test".into(),
        )
        .unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let (l2, ev, backups) = (lib.clone(), events.clone(), dir.join("backups"));
        let pair = Arc::new(Pairing::new(vec![], |_: &[pairing::Paired]| {}));
        let p2 = pair.clone();
        serve(
            listener,
            Arc::new(move || {
                let ev = ev.clone();
                Ctx {
                    lib: Some(l2.clone()),
                    backups: backups.clone(),
                    csl_cache: backups.join("csl"),
                    notify: Arc::new(move |e: &str, p: &str| ev.lock().unwrap().push(format!("{e}: {p}"))),
                    forget_book: Arc::new(|_: &str| {}),
                    offline: true,
                    port,
                    pairing: p2.clone(),
                }
            }),
        );
        let key: Arc<Mutex<String>> = Arc::default();
        let k2 = key.clone();
        let call = move |method: &str, path: &str, origin: &str, body: &[u8]| -> (u16, Value) {
            let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            let head = format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nX-Margins-Client: extension\r\nX-Lunta-Key: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                k2.lock().unwrap(),
                body.len()
            );
            c.write_all(head.as_bytes()).unwrap();
            c.write_all(body).unwrap();
            let mut out = Vec::new();
            c.read_to_end(&mut out).unwrap();
            let text = String::from_utf8_lossy(&out).to_string();
            let status: u16 = text[9..12].parse().unwrap();
            let (h, b) = text.split_once("\r\n\r\n").unwrap();
            if origin.starts_with("chrome-extension://") {
                assert!(h.contains(&format!("Access-Control-Allow-Origin: {origin}")), "{h}");
            }
            (status, serde_json::from_str(b).unwrap())
        };
        let filler = (0..600).map(|i| format!("word{}", i % 97)).collect::<Vec<_>>().join(" ");
        let html = include_str!("../../../core/src/convert/testdata/page-atypon-cell.html").replace("{{FILLER}}", &filler);
        let ext = "chrome-extension://abcdefgh";
        // not paired yet: said so; pairing with the code the app shows
        let (st, j) = call("GET", "/status?doi=x", ext, b"");
        assert_eq!((st, j["pair"].clone()), (401, json!(true)));
        assert_eq!(call("GET", "/pair/status", ext, b"").1, json!({"pairing": true, "paired": false}));
        let (st, j) = call("POST", "/pair/begin", ext, br#"{"browser":"Chrome"}"#);
        assert_eq!((st, j["ok"].clone()), (200, json!(true)));
        let code = pair.shown().unwrap().code;
        assert!(events.lock().unwrap().iter().any(|e| e.starts_with("extension-pairing: ") && e.contains(&code)));
        let wrong = if code == "000000" { "111111" } else { "000000" };
        let (st, j) = call("POST", "/pair", ext, format!(r#"{{"code":"{wrong}","browser":"Chrome"}}"#).as_bytes());
        assert_eq!(st, 403);
        assert!(j["error"].as_str().unwrap().contains("isn’t the code"), "{j}");
        let (st, j) = call("POST", "/pair", ext, format!(r#"{{"code":"{code}","browser":"Chrome"}}"#).as_bytes());
        assert_eq!(st, 200, "{j}");
        *key.lock().unwrap() = j["key"].as_str().unwrap().to_string();
        assert_eq!(pair.list()[0].origin, ext);
        assert_eq!(call("GET", "/pair/status", ext, b"").1["paired"], true);
        let body = json!({"url": "https://www.cell.com/cell/fulltext/S0092-8674(26)00001-1", "html": html, "images": []});
        let (st, j) = call("POST", "/fulltext", ext, &serde_json::to_vec(&body).unwrap());
        assert_eq!(st, 200, "{j}");
        assert_eq!(j["outcome"], "added");
        assert_eq!(j["reader"], "Cell Press / Lancet");
        assert_eq!(j["inLibrary"], true);
        assert_eq!(j["hasReadingView"], true);
        let (st, j) = call("GET", "/status?doi=10.1016%2Fj.cell.2026.01.001", ext, b"");
        assert_eq!((st, j["inLibrary"].clone(), j["hasReadingView"].clone()), (200, json!(true), json!(true)));
        // the same page again, as a dry run: nothing changes
        let (st, j) = call("POST", "/fulltext?dryRun=1", ext, &serde_json::to_vec(&body).unwrap());
        assert_eq!(st, 200, "{j}");
        assert_eq!(j["dryRun"], true);
        // a page that isn't the full text
        let (st, j) = call("POST", "/fulltext", ext, br#"{"url":"https://x.example/a","html":"<p>Sign in</p>"}"#);
        assert_eq!(st, 422);
        assert!(j["error"].as_str().unwrap().contains("full text"), "{j}");
        // a web page may not use it
        assert_eq!(call("GET", "/status?doi=x", "https://evil.example", b"").0, 403);
        // citing in Google Docs (citeapi.rs): the extension only
        let (st, j) = call("GET", "/cite/status", ext, b"");
        assert_eq!((st, j["papers"].clone()), (200, json!(1)));
        assert_eq!(call("POST", "/cite/bibliography", "https://docs.google.com", br#"{"style":"apa","ids":[]}"#).0, 403);
        // saving by title (no DOI, no network)
        let (st, j) = call("POST", "/save", ext, br#"{"title":"A paper saved from its page","authors":["Ada Lovelace"]}"#);
        assert_eq!((st, j["inLibrary"].clone()), (200, json!(true)));
        assert!(events.lock().unwrap().iter().any(|e| e.starts_with("extension: Added to Lunta")));
        // an arXiv page (no DOI): its arXiv id is kept
        let (st, j) = call("POST", "/save", ext, br#"{"title":"Attention is all you need, from arXiv","arxiv":"1706.03762"}"#);
        assert_eq!(st, 200, "{j}");
        let id = j["id"].as_str().unwrap().to_string();
        assert_eq!(lib.paper(id).unwrap().meta.arxiv, "1706.03762");
        // what a page said, cleaned: its date as ISO, its abstract without its HTML
        let (st, j) = call("POST", "/save", ext, br#"{"title":"A preprint saved from bioRxiv","date":"2022 Jan 12","abstract":"<p>We map <b>every</b> cell.</p>"}"#);
        assert_eq!(st, 200, "{j}");
        let p = lib.paper(j["id"].as_str().unwrap().to_string()).unwrap();
        assert_eq!((p.meta.date.as_str(), p.meta.abstract_text.as_str()), ("2022-01-12", "We map every cell."));
        // nothing to save it by: says why, not "500"
        let (st, j) = call("POST", "/save", ext, br#"{"title":"","authors":[]}"#);
        assert_eq!(st, 422);
        assert!(j["error"].as_str().unwrap().contains("no title or DOI"), "{j}");
        // Unpair from the extension: its key no longer works
        assert_eq!(call("POST", "/pair/forget", ext, b"").0, 200);
        assert!(pair.list().is_empty());
        assert_eq!(call("GET", "/status?doi=x", ext, b"").0, 401);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tempfile_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("lunta-ext-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn files_browser_saves_and_looks_up_lists_offline() {
        let dir = tempfile_dir();
        let lib = Library::open(dir.join("lib").to_string_lossy().into(), dir.join("cache").to_string_lossy().into(), "test".into()).unwrap();
        let (pair, key) = paired();
        let cx = Ctx {
            lib: Some(lib.clone()), backups: dir.join("backups"), csl_cache: dir.join("csl"),
            notify: Arc::new(|_, _| {}), forget_book: Arc::new(|_| {}), offline: true,
            port: PORT, pairing: Arc::new(pair),
        };
        let call = |route_name: &str, body: Value| {
            let mut r = req(&format!("{route_name} HTTP/1.1\r\nHost: localhost:47480\r\nOrigin: chrome-extension://abc"));
            r.body = serde_json::to_vec(&body).unwrap();
            assert_eq!(route(&cx, &r).0, 401);
            r.headers.insert("x-lunta-key".into(), key.clone());
            route(&cx, &r)
        };
        let parent = lib.create_collection("Thesis".into(), None).unwrap();
        let child = lib.create_collection("Methods".into(), Some(parent.id.clone())).unwrap();
        let (_, folders) = call("GET /folders", Value::Null);
        assert_eq!(folders[1], json!({"id": child.id, "name": "Methods", "path": "Thesis › Methods"}));
        let (code, first) = call("POST /save", json!({"title": "The original paper", "pmid": "12345678", "doi": "10.1000/a",
            "folder": parent.id, "tags": ["read"], "note": "First note"}));
        assert_eq!(code, 200);
        let id = first["id"].as_str().unwrap().to_string();
        let (_, again) = call("POST /save", json!({"pmid": "12345678", "folder": child.id, "tags": [" next ", "read", ""], "note": "Second note"}));
        assert_eq!(again["id"], id);
        let p = lib.paper(id.clone()).unwrap();
        assert!(p.collections.contains(&parent.id) && p.collections.contains(&child.id));
        assert_eq!(call("GET /tags", Value::Null).1, json!(["next", "read"]));
        let notes = lib.annotations(id.clone());
        assert_eq!(notes.len(), 2);
        assert!(notes.iter().any(|a| a.kind == AnnotationKind::Note && a.note == "Second note"));
        let items = json!([{"pmid":"12345678"}, {"doi":"10.1000/A"}, {"title":"The original paper."}, {"title":"Missing"}]);
        let (_, found) = call("POST /lookup", json!({"items":items}));
        for i in 0..3 { assert_eq!(found["results"][i]["id"], id); }
        assert_eq!(found["results"][3], json!({"inLibrary":false}));
        let (_, batch) = call("POST /save-many", json!({"items":[{"doi":"10.1000/a"}, {}, {"title":"Another paper from PubMed","pmid":"87654321"}],
            "folder": child.id, "tags":["batch"]}));
        let results = &batch["results"];
        assert_eq!(results[0]["id"], id);
        assert!(results[1]["error"].is_string());
        assert!(lib.paper(id.clone()).unwrap().tags.contains(&"batch".to_string()));
        let other = lib.paper(results[2]["id"].as_str().unwrap().to_string()).unwrap();
        assert_eq!(other.collections, vec![child.id]);
        assert_eq!(other.tags, vec!["batch"]);
        lib.set_keep_from_ai(id, true).unwrap();
        let (_, hidden) = call("POST /lookup", json!({"items":items}));
        assert!(hidden["results"].as_array().unwrap().iter().all(|p| p["inLibrary"] == false));
        assert_eq!(call("POST /save", json!({"title":"Other","folder":"gone"})).0, 422);
        assert_eq!(call("POST /lookup", json!({"items":[1]})).0, 400);
        let fifty = vec![json!({"pmid":"87654321"}); 50];
        let (code, full) = call("POST /save-many", json!({"items":fifty}));
        assert_eq!(code, 200);
        assert_eq!(full["results"].as_array().unwrap().len(), 50);
        let too_many = vec![json!({"title":"Skipped","doi":"10.1000/skip"}); 51];
        assert_eq!(call("POST /save-many", json!({"items":too_many})).0, 400);
        assert!(lib.find_by_doi("10.1000/skip".into()).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_a_request_with_its_body() {
        let raw = b"POST /fulltext?dryRun=1 HTTP/1.1\r\nContent-Length: 5\r\nX-Margins-Client: extension\r\n\r\nhello";
        let r = read_request(&mut &raw[..]).unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), r.body.as_slice()), ("POST", "/fulltext", &b"hello"[..]));
        assert_eq!(r.query["dryRun"], "1");
        // a body cut short: no request
        assert!(read_request(&mut &b"POST / HTTP/1.1\r\nContent-Length: 9\r\n\r\nabc"[..]).is_none());
    }
}
