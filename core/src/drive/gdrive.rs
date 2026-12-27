//! Google Drive REST v3 as a `RemoteStore`.
//!
//! * **Layout**: a folder (default "Lunta" in My Drive, or any folder id) holds the library exactly as
//!   `store.rs` lays it out, so it is the same tree "Google Drive for desktop" produces for a Mac.
//! * **Listing**: the first sync lists the tree (children of each folder, batched 20 parents per
//!   query). From then on the `changes` API returns only what changed; the folder id -> path map
//!   needed to place those changes travels inside the opaque cursor. Why `changes` and not listing
//!   with `modifiedTime > last`: folder `modifiedTime` does not reliably move when children are added,
//!   so a time filter would still need one request per paper folder; `changes` is one request per
//!   1000 changes and also reports deletions. A removed/renamed folder or an expired token falls back
//!   to a full listing.
//! * **Upload**: files up to 5 MB use one multipart request; larger ones a resumable session sent in
//!   8 MiB chunks (a chunk that fails is retried from the offset Drive reports).
//! * **Delete** moves to the trash (recoverable, and Drive for desktop treats it as a deletion).
//! * Requests retry with backoff on 429 / 5xx / network errors and refresh the token on 401.
//! * **Access** (`drive.file`): Lunta sees only what this Cloud project's clients created, plus items
//!   the user picked in Google's picker. The library folder is found by its id first (the last
//!   cursor's root, or `DriveRoot::Id` for a picked folder) and only then by name, so a folder
//!   Lunta can no longer see gives `FOLDER_NOT_VISIBLE` instead of a second, empty "Lunta" folder.
//! * **Adoption** (moving to `drive.file`): while the token still carries the old full `drive` scope,
//!   a full listing first makes every item in the library app-created (`isAppAuthorized`): a foreign
//!   file gets an app-created copy (`files.copy`, same name, folder and time) and the original moves
//!   to a backup folder in My Drive; a foreign folder is replaced by an app-created one with the same
//!   name and its children moved over. Nothing is deleted. Until a run adopts everything, the cursor
//!   says so and the next sync lists (and adopts) again.

use super::auth::{agent, agent_noredirect, Authenticator};
use super::remote::*;
use super::util::*;
use crate::model::{CoreError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const FIELDS: &str = "id,name,mimeType,size,md5Checksum,modifiedTime,parents,trashed,isAppAuthorized";

/// Start of the error when the library folder (known by id) cannot be opened: with `drive.file`
/// that means it was not created by Lunta, or Lunta's access to it was removed. The apps then offer
/// "Choose your Lunta folder" (Google's picker). See `is_folder_not_visible`.
pub const FOLDER_NOT_VISIBLE: &str = "Lunta can't open its folder in Google Drive";

/// A Drive answer that only signing in again fixes: still 401 after a fresh token, or a token whose
/// scopes don't include Drive (403 "insufficient authentication scopes").
fn sign_in_error(status: u16, body: &str) -> Option<CoreError> {
    let scopes = status == 403 && (body.contains("insufficientPermissions") || body.contains("ACCESS_TOKEN_SCOPE_INSUFFICIENT") || body.contains("insufficient authentication scopes"));
    if status == 401 {
        Some(super::auth::sign_in_needed("Google Drive doesn't accept Lunta's sign-in any more."))
    } else if scopes {
        Some(super::auth::sign_in_needed("Lunta's sign-in doesn't include access to its files in Google Drive."))
    } else {
        None
    }
}

/// In the notice of a sync whose adoption left items behind: the apps hold back "Sign in again"
/// (which would end the full scope and leave those items unseen) until a sync adopts them all.
pub const ADOPTION_INCOMPLETE: &str = "could not be adopted";

/// True if `message` is a `FOLDER_NOT_VISIBLE` error.
pub fn is_folder_not_visible(message: &str) -> bool {
    message.contains(FOLDER_NOT_VISIBLE)
}

fn not_visible(what: &str) -> CoreError {
    CoreError::NotFound(format!(
        "{FOLDER_NOT_VISIBLE} ({what}). Lunta only sees folders it made itself or that you chose for it: choose your Lunta folder to let it in again."
    ))
}
const MULTIPART_MAX: u64 = 5 * 1024 * 1024;
const CHUNK: u64 = 8 * 1024 * 1024; // multiple of 256 KiB

/// Which Drive folder is the library.
#[derive(Clone, Debug)]
pub enum DriveRoot {
    /// A folder called `name` directly in My Drive (created if `create`).
    Named { name: String, create: bool },
    /// A specific folder id (e.g. picked by the user).
    Id(String),
}

impl Default for DriveRoot {
    fn default() -> Self {
        DriveRoot::Named { name: "Lunta".into(), create: true }
    }
}

#[derive(Default)]
struct Cache {
    root_id: Option<String>,
    /// The library folder's id from the last cursor (tried before searching by name).
    hint: Option<String>,
    /// folder id -> path relative to the library root ("" = the root)
    folders: BTreeMap<String, String>,
    /// The library folder adoption replaced with an app-created one (same contents).
    replaced: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    token: String,
    root: String,
    folders: BTreeMap<String, String>,
    /// Adoption ran with the full scope and every item was app-created when this listing was made
    /// (see "Adoption"). Missing in cursors from older versions: their first sync with the full scope
    /// lists and adopts once. Stored as `adoptedFull`, not `adopted`: 1.2 (narrow access off) wrote
    /// `"adopted": true` after every full listing without adopting anything, and such a cursor must
    /// still lead to an adoption once the switch is on.
    #[serde(default, rename = "adoptedFull")]
    adopted: bool,
}

pub struct GoogleDrive {
    auth: Arc<Authenticator>,
    root: DriveRoot,
    api: String,
    upload_api: String,
    retry_base: Duration,
    cache: Mutex<Cache>,
}

struct Resp {
    status: u16,
    body: String,
    location: Option<String>,
    range: Option<String>,
}

#[derive(Debug, Clone)]
struct DFile {
    id: String,
    name: String,
    mime: String,
    size: u64,
    md5: Option<String>,
    modified_ms: i64,
    parents: Vec<String>,
    trashed: bool,
    /// `isAppAuthorized`: created by this Cloud project, or opened/picked with it. Absent: assumed.
    app: bool,
}

fn parse_file(v: &Value) -> Option<DFile> {
    Some(DFile {
        id: v["id"].as_str()?.to_string(),
        name: v["name"].as_str().unwrap_or("").to_string(),
        mime: v["mimeType"].as_str().unwrap_or("").to_string(),
        size: v["size"].as_str().and_then(|s| s.parse().ok()).or_else(|| v["size"].as_u64()).unwrap_or(0),
        md5: v["md5Checksum"].as_str().map(String::from),
        modified_ms: v["modifiedTime"].as_str().and_then(parse_rfc3339).unwrap_or(0),
        parents: v["parents"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
        trashed: v["trashed"].as_bool().unwrap_or(false),
        app: v["isAppAuthorized"].as_bool().unwrap_or(true),
    })
}

fn q_esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "pdf" => "application/pdf",
        "epub" => "application/epub+zip",
        "json" => "application/json",
        "txt" => "text/plain",
        "m4a" => "audio/mp4",
        _ => "application/octet-stream",
    }
}

#[derive(Default)]
struct Adoption {
    files: u32,
    folders: u32,
    failed: u32,
    notices: Vec<String>,
    backup_root: Option<String>,
    backup_name: String,
    /// path in the library -> backup folder id
    backup_dirs: BTreeMap<String, String>,
}

impl Adoption {
    fn fail(&mut self, what: &str, e: &CoreError) {
        self.failed += 1;
        if self.notices.len() < 10 {
            self.notices.push(format!("Couldn't adopt {what}: {e}"));
        }
    }
}

impl GoogleDrive {
    pub fn new(auth: Arc<Authenticator>, root: DriveRoot) -> GoogleDrive {
        GoogleDrive {
            auth,
            root,
            api: "https://www.googleapis.com/drive/v3".into(),
            upload_api: "https://www.googleapis.com/upload/drive/v3".into(),
            retry_base: Duration::from_millis(500),
            cache: Mutex::new(Cache::default()),
        }
    }

    /// Points the client at another server (tests use a local mock).
    pub fn with_endpoints(mut self, api: &str, upload_api: &str, retry_base: Duration) -> GoogleDrive {
        self.api = api.trim_end_matches('/').into();
        self.upload_api = upload_api.trim_end_matches('/').into();
        self.retry_base = retry_base;
        self
    }

    // ---- HTTP ----

    fn request(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<Resp> {
        self.request_with(agent(), method, url, headers, body)
    }

    fn request_with(&self, agent: &ureq::Agent, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<Resp> {
        let mut refreshed = false;
        let mut attempt = 0;
        loop {
            let token = self.auth.access_token()?;
            let mut b = ureq::http::Request::builder().method(method).uri(url).header("Authorization", format!("Bearer {token}"));
            for (k, v) in headers {
                b = b.header(*k, v.as_str());
            }
            let res = match body {
                Some(data) => agent.run(b.body(data.to_vec()).map_err(net)?),
                None => agent.run(b.body(()).map_err(net)?),
            };
            match res {
                Ok(mut r) => {
                    let status = r.status().as_u16();
                    let hdr = |n: &str| r.headers().get(n).and_then(|v| v.to_str().ok()).map(String::from);
                    let (location, range) = (hdr("location"), hdr("range"));
                    // a body cut off mid-read is a network error like any other (retried), never an
                    // empty answer: an empty listing page would look like files deleted on Drive
                    let text = match r.body_mut().read_to_string() {
                        Ok(t) => t,
                        Err(e) => {
                            if attempt < 5 {
                                attempt += 1;
                                std::thread::sleep(self.retry_base * 2u32.pow(attempt - 1));
                                continue;
                            }
                            return Err(net(e));
                        }
                    };
                    let resp = Resp { status, body: text, location, range };
                    if status == 401 && !refreshed {
                        refreshed = true;
                        self.auth.force_refresh()?;
                        continue;
                    }
                    if let Some(e) = sign_in_error(status, &resp.body) {
                        return Err(e);
                    }
                    let throttled = status == 429 || (500..600).contains(&status) || (status == 403 && resp.body.contains("ateLimitExceeded"));
                    if throttled && attempt < 5 {
                        attempt += 1;
                        std::thread::sleep(self.retry_base * 2u32.pow(attempt - 1));
                        continue;
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    if attempt < 5 {
                        attempt += 1;
                        std::thread::sleep(self.retry_base * 2u32.pow(attempt - 1));
                        continue;
                    }
                    return Err(net(e));
                }
            }
        }
    }

    /// The JSON of a 2xx answer (`Null` for an empty one). A body that is not valid JSON (cut off,
    /// or a proxy's error page) is an error, not an empty answer.
    fn ok(r: &Resp) -> Result<Value> {
        if (200..300).contains(&r.status) {
            if r.body.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&r.body).map_err(|e| CoreError::Network(format!("Drive sent an incomplete or garbled answer (HTTP {}): {e}", r.status)));
        }
        Err(Self::err(r))
    }

    /// A 403 that is Drive's rate limit (still failing after the retries), not a lack of access.
    fn rate_limited(r: &Resp) -> bool {
        r.status == 403 && r.body.contains("ateLimitExceeded")
    }

    /// 404, or a 403 that is not the rate limit: Lunta may not see the item.
    fn no_access(r: &Resp) -> bool {
        r.status == 404 || (r.status == 403 && !Self::rate_limited(r))
    }

    /// The `files` array of a listing page; a page without one is an incomplete listing (an
    /// empty page must never be taken for an empty folder).
    fn files_of(v: &Value) -> Result<&Vec<Value>> {
        v["files"].as_array().ok_or_else(|| CoreError::Network("incomplete Drive listing".into()))
    }

    fn err(r: &Resp) -> CoreError {
        let msg = serde_json::from_str::<Value>(&r.body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(String::from))
            .unwrap_or_else(|| r.body.chars().take(200).collect());
        if r.status == 404 {
            CoreError::NotFound(format!("Drive: {msg}"))
        } else {
            CoreError::Network(format!("Drive HTTP {}: {msg}", r.status))
        }
    }

    fn url(&self, path: &str, q: &[(&str, &str)]) -> String {
        let mut u = format!("{}{}", self.api, path);
        let mut first = true;
        for (k, v) in q.iter().chain([("supportsAllDrives", "true")].iter()) {
            u.push(if first { '?' } else { '&' });
            first = false;
            u.push_str(&format!("{}={}", urlenc(k), urlenc(v)));
        }
        u
    }

    fn get_json(&self, path: &str, q: &[(&str, &str)]) -> Result<Value> {
        Self::ok(&self.request("GET", &self.url(path, q), &[], None)?)
    }

    fn send_json(&self, method: &str, path: &str, q: &[(&str, &str)], body: &Value) -> Result<Value> {
        let r = self.request(method, &self.url(path, q), &[("Content-Type", "application/json; charset=UTF-8".into())], Some(body.to_string().as_bytes()))?;
        Self::ok(&r)
    }

    // ---- folders ----

    fn root_id(&self) -> Result<String> {
        if let Some(id) = self.cache.lock().unwrap().root_id.clone() {
            return Ok(id);
        }
        let id = match &self.root {
            DriveRoot::Id(id) => {
                let r = self.request("GET", &self.url(&format!("/files/{id}"), &[("fields", FIELDS)]), &[], None)?;
                if Self::no_access(&r) {
                    return Err(not_visible("the folder chosen for Lunta"));
                }
                let f = parse_file(&Self::ok(&r)?).ok_or_else(|| CoreError::NotFound("library folder".into()))?;
                if f.mime != FOLDER_MIME || f.trashed {
                    return Err(CoreError::Invalid("that Drive id is not a folder (or is in the trash)".into()));
                }
                f.id
            }
            DriveRoot::Named { name, create } => 'found: {
                // the folder synced before, by id: it may have been renamed or moved, and with
                // drive.file a name search would not see a folder Lunta no longer has access to
                let hint = self.cache.lock().unwrap().hint.clone();
                if let Some(h) = hint {
                    let r = self.request("GET", &self.url(&format!("/files/{h}"), &[("fields", FIELDS)]), &[], None)?;
                    if Self::no_access(&r) {
                        return Err(not_visible("the folder Lunta synced with before"));
                    }
                    let f = parse_file(&Self::ok(&r)?).ok_or_else(|| CoreError::Network("bad folder metadata".into()))?;
                    if f.trashed {
                        return Err(CoreError::Invalid(format!("Your \"{}\" folder is in the Google Drive trash: restore it, or choose another Lunta folder.", f.name)));
                    }
                    if f.mime == FOLDER_MIME {
                        break 'found f.id;
                    }
                }
                let q = format!("name = '{}' and 'root' in parents and mimeType = '{FOLDER_MIME}' and trashed = false", q_esc(name));
                let v = self.get_json("/files", &[("q", &q), ("fields", &format!("files({FIELDS})")), ("orderBy", "createdTime"), ("pageSize", "10")])?;
                match Self::files_of(&v)?.first().and_then(parse_file) {
                    Some(f) => f.id,
                    None if *create => {
                        let v = self.send_json("POST", "/files", &[("fields", FIELDS)], &json!({"name": name, "mimeType": FOLDER_MIME, "parents": ["root"]}))?;
                        parse_file(&v).ok_or_else(|| CoreError::Network("Drive did not return the new folder".into()))?.id
                    }
                    None => return Err(CoreError::NotFound(format!("no folder \"{name}\" in My Drive"))),
                }
            }
        };
        let mut c = self.cache.lock().unwrap();
        c.root_id = Some(id.clone());
        c.folders.insert(id.clone(), String::new());
        Ok(id)
    }

    /// Id of the folder at `dir` (relative, "" = root), creating missing levels.
    fn ensure_folder(&self, dir: &str) -> Result<String> {
        let root = self.root_id()?;
        if dir.is_empty() {
            return Ok(root);
        }
        if let Some((id, _)) = self.cache.lock().unwrap().folders.iter().find(|(_, p)| p.as_str() == dir) {
            return Ok(id.clone());
        }
        let (parent_dir, name) = dir.rsplit_once('/').unwrap_or(("", dir));
        let parent = self.ensure_folder(parent_dir)?;
        let id = self.find_or_create_folder(&parent, name)?;
        self.cache.lock().unwrap().folders.insert(id.clone(), dir.to_string());
        Ok(id)
    }

    /// The (oldest) folder `name` in `parent` that Lunta can see, created if there is none.
    fn find_or_create_folder(&self, parent: &str, name: &str) -> Result<String> {
        let q = format!("name = '{}' and '{}' in parents and mimeType = '{FOLDER_MIME}' and trashed = false", q_esc(name), parent);
        let v = self.get_json("/files", &[("q", &q), ("fields", &format!("files({FIELDS})")), ("orderBy", "createdTime"), ("pageSize", "10")])?;
        let found: Vec<DFile> = Self::files_of(&v)?.iter().filter_map(parse_file).collect();
        match found.iter().find(|f| f.app).or(found.first()) {
            Some(f) => Ok(f.id.clone()),
            None => self.create_folder(parent, name),
        }
    }

    fn create_folder(&self, parent: &str, name: &str) -> Result<String> {
        let v = self.send_json("POST", "/files", &[("fields", FIELDS)], &json!({"name": name, "mimeType": FOLDER_MIME, "parents": [parent]}))?;
        Ok(parse_file(&v).ok_or_else(|| CoreError::Network("Drive did not return the new folder".into()))?.id)
    }

    /// The non-trashed children of a folder (all pages).
    fn children(&self, folder: &str) -> Result<Vec<DFile>> {
        let q = format!("'{folder}' in parents and trashed = false");
        let fields = format!("nextPageToken,files({FIELDS})");
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut qq = vec![("q", q.as_str()), ("fields", fields.as_str()), ("pageSize", "1000"), ("includeItemsFromAllDrives", "true")];
            if let Some(p) = &page {
                qq.push(("pageToken", p));
            }
            let v = self.get_json("/files", &qq)?;
            out.extend(Self::files_of(&v)?.iter().filter_map(parse_file));
            page = v["nextPageToken"].as_str().map(String::from);
            if page.is_none() {
                return Ok(out);
            }
        }
    }

    /// Moves `id` from folder `from` to folder `to` (Drive keeps it, its id and its contents).
    fn reparent(&self, id: &str, from: &str, to: &str, rename: Option<&str>) -> Result<()> {
        let body = match rename {
            Some(n) => json!({"name": n}),
            None => json!({}),
        };
        self.send_json("PATCH", &format!("/files/{id}"), &[("addParents", to), ("removeParents", from), ("fields", "id")], &body)?;
        Ok(())
    }

    /// The first folder among `ids` (e.g. what the user picked in Google's picker), with its name.
    pub fn first_folder(&self, ids: &[String]) -> Result<Option<(String, String)>> {
        for id in ids {
            let r = self.request("GET", &self.url(&format!("/files/{id}"), &[("fields", FIELDS)]), &[], None)?;
            if Self::no_access(&r) {
                continue;
            }
            if let Some(f) = parse_file(&Self::ok(&r)?) {
                if f.mime == FOLDER_MIME && !f.trashed {
                    return Ok(Some((f.id, f.name)));
                }
            }
        }
        Ok(None)
    }

    // ---- adoption (from the full `drive` scope to `drive.file`) ----

    /// Makes every item in the library app-created while the token still has the full scope. Returns
    /// the notices for the user and whether everything was adopted.
    fn adopt(&self) -> Result<(Vec<String>, bool)> {
        let mut a = Adoption::default();
        let mut root = self.root_id()?;
        let meta = parse_file(&self.get_json(&format!("/files/{root}"), &[("fields", FIELDS)])?).ok_or_else(|| CoreError::Network("bad folder metadata".into()))?;
        if !meta.app {
            match &self.root {
                DriveRoot::Named { name, .. } => {
                    // a new, app-created folder takes the old one's name and place, and its contents
                    let parent = meta.parents.first().cloned().unwrap_or_else(|| "root".into());
                    let new = self.create_folder(&parent, name)?;
                    for c in self.children(&root)? {
                        if let Err(e) = self.reparent(&c.id, &root, &new, None) {
                            a.fail(&c.name, &e);
                        }
                    }
                    // the old folder (now empty, unless something could not move) keeps the originals
                    let backup = format!("{name} (originals from before the update)");
                    match self.send_json("PATCH", &format!("/files/{root}"), &[("fields", "id")], &json!({"name": backup})) {
                        Ok(_) => {
                            a.backup_root = Some(root.clone());
                            a.backup_name = backup;
                        }
                        Err(e) => a.fail(&meta.name, &e),
                    }
                    a.folders += 1;
                    let mut c = self.cache.lock().unwrap();
                    c.replaced = Some(root.clone());
                    c.root_id = Some(new.clone());
                    c.hint = Some(new.clone());
                    c.folders.clear();
                    c.folders.insert(new.clone(), String::new());
                    root = new;
                }
                DriveRoot::Id(_) => a.notices.push(format!(
                    "The folder \"{}\" was not made by Lunta. After you sign in to Google Drive again, choose it as your Lunta folder.",
                    meta.name
                )),
            }
        }
        let mut queue = vec![(root, String::new())];
        while let Some((folder, path)) = queue.pop() {
            for c in self.children(&folder)? {
                let cpath = join(&path, &c.name);
                if c.mime == FOLDER_MIME {
                    if c.app {
                        queue.push((c.id, cpath));
                        continue;
                    }
                    // folders cannot be copied: an app-created twin takes over the children
                    let twin = match self.create_folder(&folder, &c.name) {
                        Ok(t) => t,
                        Err(e) => {
                            a.fail(&cpath, &e);
                            continue;
                        }
                    };
                    let mut all_moved = true;
                    for g in self.children(&c.id)? {
                        if let Err(e) = self.reparent(&g.id, &c.id, &twin, None) {
                            a.fail(&join(&cpath, &g.name), &e);
                            all_moved = false;
                        }
                    }
                    if all_moved {
                        match self.backup_dir(&mut a, &path) {
                            Ok(b) => {
                                if let Err(e) = self.reparent(&c.id, &folder, &b, None) {
                                    a.fail(&cpath, &e);
                                }
                            }
                            Err(e) => a.fail(&cpath, &e),
                        }
                    }
                    a.folders += 1;
                    queue.push((twin, cpath));
                } else if c.mime.starts_with("application/vnd.google-apps.") {
                    // Google Docs and the like are not part of a library; left alone
                } else if !c.app {
                    let body = json!({"name": c.name, "parents": [folder], "modifiedTime": format_rfc3339(c.modified_ms)});
                    match self.send_json("POST", &format!("/files/{}/copy", c.id), &[("fields", FIELDS)], &body) {
                        Ok(_) => {
                            a.files += 1;
                            match self.backup_dir(&mut a, &path).and_then(|b| self.reparent(&c.id, &folder, &b, None)) {
                                Ok(()) => {}
                                // the copy is there; the original stays next to it (same content)
                                Err(e) => a.fail(&cpath, &e),
                            }
                        }
                        Err(e) => a.fail(&cpath, &e),
                    }
                }
            }
        }
        if a.files + a.folders > 0 {
            a.notices.insert(
                0,
                format!(
                    "Lunta now uses narrower Google Drive access, which only covers files it made itself. It made its own copies of {} file(s) (and {} folder(s)) in your Lunta folder that other apps had put there; the originals are in \"{}\" in My Drive. Nothing was deleted; you can remove that folder once everything looks right.",
                    a.files,
                    a.folders,
                    if a.backup_name.is_empty() { "Lunta (originals from before the update)" } else { &a.backup_name }
                ),
            );
        }
        if a.failed > 0 {
            a.notices.push(format!("{} item(s) {ADOPTION_INCOMPLETE} and were left where they were; Lunta tries again at the next sync.", a.failed));
        }
        Ok((a.notices, a.failed == 0))
    }

    /// The backup folder for originals that lived at `dir` (mirrors the library's layout).
    fn backup_dir(&self, a: &mut Adoption, dir: &str) -> Result<String> {
        if let Some(id) = a.backup_dirs.get(dir) {
            return Ok(id.clone());
        }
        let id = if dir.is_empty() {
            match &a.backup_root {
                Some(r) => r.clone(),
                None => {
                    let name = match &self.root {
                        DriveRoot::Named { name, .. } => format!("{name} (originals from before the update)"),
                        DriveRoot::Id(_) => "Lunta (originals from before the update)".to_string(),
                    };
                    a.backup_name = name.clone();
                    let r = self.find_or_create_folder("root", &name)?;
                    a.backup_root = Some(r.clone());
                    r
                }
            }
        } else {
            let (parent, name) = dir.rsplit_once('/').unwrap_or(("", dir));
            let p = self.backup_dir(a, parent)?;
            self.find_or_create_folder(&p, name)?
        };
        a.backup_dirs.insert(dir.to_string(), id.clone());
        Ok(id)
    }

    // ---- listing ----

    fn to_remote(&self, f: &DFile, path: String) -> RemoteFile {
        RemoteFile { path, id: f.id.clone(), size: f.size, modified_ms: f.modified_ms, md5: f.md5.clone() }
    }

    fn full_list(&self, full_access: bool) -> Result<Listing> {
        // without the full scope nothing was adopted (nor can be): say so, so that a full-scope token
        // later (the CLI's `--scope full`) still adopts
        let (notices, adopted) = if full_access { self.adopt()? } else { (vec![], false) };
        let root = self.root_id()?;
        // token first: changes made while we list are then reported by the next incremental call
        let token = match self.get_json("/changes/startPageToken", &[])?["startPageToken"].as_str() {
            Some(t) if !t.is_empty() => t.to_string(),
            _ => return Err(CoreError::Network("Drive gave no change token".into())),
        };
        let mut folders: BTreeMap<String, String> = BTreeMap::new();
        folders.insert(root.clone(), String::new());
        let mut files = Vec::new();
        let mut queue = vec![root.clone()];
        while !queue.is_empty() {
            let batch: Vec<String> = queue.drain(..queue.len().min(20)).collect();
            let q = format!("({}) and trashed = false", batch.iter().map(|i| format!("'{i}' in parents")).collect::<Vec<_>>().join(" or "));
            let mut page: Option<String> = None;
            loop {
                let fields = format!("nextPageToken,files({FIELDS})");
                let mut qq = vec![("q", q.as_str()), ("fields", fields.as_str()), ("pageSize", "1000")];
                if let Some(p) = &page {
                    qq.push(("pageToken", p));
                }
                qq.push(("includeItemsFromAllDrives", "true"));
                let v = self.get_json("/files", &qq)?;
                // every page must be whole: a file missing from a full listing is a deletion
                for item in Self::files_of(&v)? {
                    let Some(f) = parse_file(item) else { continue };
                    let Some(dir) = f.parents.iter().find_map(|p| folders.get(p).cloned()) else { continue };
                    let path = join(&dir, &f.name);
                    if f.mime == FOLDER_MIME {
                        folders.insert(f.id.clone(), path);
                        queue.push(f.id);
                    } else if !f.mime.starts_with("application/vnd.google-apps.") {
                        files.push(self.to_remote(&f, path));
                    }
                }
                page = v["nextPageToken"].as_str().map(String::from);
                if page.is_none() {
                    break;
                }
            }
        }
        let replaces_root = {
            let mut c = self.cache.lock().unwrap();
            c.folders = folders.clone();
            c.replaced.clone()
        };
        let cursor = serde_json::to_string(&Cursor { token, root: root.clone(), folders, adopted }).unwrap();
        Ok(Listing { files, removed_ids: vec![], full: true, cursor: Some(cursor), notices, root: Some(root), replaces_root })
    }

    /// Path of folder `id` if it lies inside the library tree (fetching unknown ancestors).
    fn folder_path(&self, id: &str, folders: &mut BTreeMap<String, String>, outside: &mut HashSet<String>, depth: u8) -> Result<Option<String>> {
        if let Some(p) = folders.get(id) {
            return Ok(Some(p.clone()));
        }
        if depth == 0 || outside.contains(id) {
            return Ok(None);
        }
        let r = self.request("GET", &self.url(&format!("/files/{id}"), &[("fields", FIELDS)]), &[], None)?;
        // (a rate-limited 403 is an error: taking it for "outside" would report the file removed)
        if Self::no_access(&r) {
            outside.insert(id.to_string());
            return Ok(None);
        }
        let f = parse_file(&Self::ok(&r)?).ok_or_else(|| CoreError::Network("bad folder metadata".into()))?;
        if f.trashed || f.mime != FOLDER_MIME {
            outside.insert(id.to_string());
            return Ok(None);
        }
        for p in &f.parents {
            if let Some(pp) = self.folder_path(p, folders, outside, depth - 1)? {
                let path = join(&pp, &f.name);
                folders.insert(id.to_string(), path.clone());
                return Ok(Some(path));
            }
        }
        outside.insert(id.to_string());
        Ok(None)
    }

    /// Delta since the cursor; None if it cannot be used (expired token, folder removed/renamed).
    fn changes(&self, cur: Cursor, full_access: bool) -> Result<Option<Listing>> {
        let mut folders = cur.folders;
        let mut outside = HashSet::new();
        let mut upserts: BTreeMap<String, RemoteFile> = BTreeMap::new();
        let mut removed: Vec<String> = Vec::new();
        let mut token = cur.token;
        let fields = format!("nextPageToken,newStartPageToken,changes(fileId,removed,file({FIELDS}))");
        let new_token = loop {
            let r = self.request(
                "GET",
                &self.url("/changes", &[("pageToken", &token), ("pageSize", "1000"), ("fields", &fields), ("includeRemoved", "true"), ("includeItemsFromAllDrives", "true"), ("spaces", "drive")]),
                &[],
                None,
            )?;
            if r.status == 400 || r.status == 404 || r.status == 410 {
                return Ok(None);
            }
            let v = Self::ok(&r)?;
            let changes = v["changes"].as_array().ok_or_else(|| CoreError::Network("incomplete Drive change list".into()))?;
            for ch in changes {
                let fid = ch["fileId"].as_str().unwrap_or("").to_string();
                let file = ch["file"].as_object().and_then(|_| parse_file(&ch["file"]));
                let gone = ch["removed"].as_bool().unwrap_or(false) || file.as_ref().is_none_or(|f| f.trashed);
                if folders.contains_key(&fid) && fid != cur.root {
                    // a known folder was trashed or renamed/moved: simplest correct answer is a full listing
                    let same = file.as_ref().filter(|_| !gone).and_then(|f| {
                        let parent = f.parents.first()?;
                        Some(join(folders.get(parent)?, &f.name) == folders[&fid])
                    });
                    if same != Some(true) {
                        return Ok(None);
                    }
                    continue;
                }
                if gone {
                    removed.push(fid.clone());
                    upserts.remove(&fid);
                    continue;
                }
                let Some(f) = file else { continue };
                let mut dir = None;
                for p in &f.parents {
                    if let Some(d) = self.folder_path(p, &mut folders, &mut outside, 6)? {
                        dir = Some(d);
                        break;
                    }
                }
                let Some(dir) = dir else {
                    removed.push(fid.clone()); // moved out of the library (or never in it)
                    upserts.remove(&fid);
                    continue;
                };
                let path = join(&dir, &f.name);
                if full_access && !f.app {
                    // another app (Drive for desktop, the web) added something: adopt it while we can
                    return Ok(None);
                }
                if f.mime == FOLDER_MIME {
                    folders.insert(f.id.clone(), path);
                } else if !f.mime.starts_with("application/vnd.google-apps.") {
                    upserts.insert(f.id.clone(), self.to_remote(&f, path));
                    removed.retain(|x| x != &f.id);
                }
            }
            match v["nextPageToken"].as_str() {
                Some(t) => token = t.to_string(),
                None => break v["newStartPageToken"].as_str().map(String::from).unwrap_or(token),
            }
        };
        self.cache.lock().unwrap().folders = folders.clone();
        let root = cur.root;
        let cursor = serde_json::to_string(&Cursor { token: new_token, root: root.clone(), folders, adopted: cur.adopted }).unwrap();
        Ok(Some(Listing { files: upserts.into_values().collect(), removed_ids: removed, full: false, cursor: Some(cursor), notices: vec![], root: Some(root), replaces_root: None }))
    }

    // ---- uploads ----

    fn upload_multipart(&self, id: Option<&str>, meta: &Value, local: &Path, mime: &str) -> Result<Value> {
        let data = fs::read(local)?;
        let boundary = format!("lunta{:x}", crate::model::now_ms());
        let mut body = Vec::with_capacity(data.len() + 512);
        write!(body, "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: {mime}\r\n\r\n")?;
        body.extend_from_slice(&data);
        write!(body, "\r\n--{boundary}--")?;
        let (method, path) = match id {
            Some(id) => ("PATCH", format!("/files/{id}")),
            None => ("POST", "/files".to_string()),
        };
        let url = format!("{}{}?uploadType=multipart&supportsAllDrives=true&fields={}", self.upload_api, path, urlenc(FIELDS));
        Self::ok(&self.request(method, &url, &[("Content-Type", format!("multipart/related; boundary={boundary}"))], Some(&body))?)
    }

    fn upload_resumable(&self, id: Option<&str>, meta: &Value, local: &Path, mime: &str) -> Result<Value> {
        let total = fs::metadata(local)?.len();
        let (method, path) = match id {
            Some(id) => ("PATCH", format!("/files/{id}")),
            None => ("POST", "/files".to_string()),
        };
        let url = format!("{}{}?uploadType=resumable&supportsAllDrives=true&fields={}", self.upload_api, path, urlenc(FIELDS));
        for _session in 0..3 {
            let r = self.request(
                method,
                &url,
                &[
                    ("Content-Type", "application/json; charset=UTF-8".into()),
                    ("X-Upload-Content-Type", mime.into()),
                    ("X-Upload-Content-Length", total.to_string()),
                ],
                Some(meta.to_string().as_bytes()),
            )?;
            if !(200..300).contains(&r.status) {
                return Err(Self::err(&r));
            }
            let session = r.location.ok_or_else(|| CoreError::Network("Drive gave no upload session".into()))?;
            let mut f = fs::File::open(local)?;
            let mut offset = 0u64;
            let mut fails = 0;
            loop {
                let end = (offset + CHUNK).min(total);
                let mut buf = vec![0u8; (end - offset) as usize];
                f.seek(SeekFrom::Start(offset))?;
                f.read_exact(&mut buf)?;
                let range = if total == 0 { "bytes */0".to_string() } else { format!("bytes {offset}-{}/{total}", end - 1) };
                let r = self.request_with(agent_noredirect(), "PUT", &session, &[("Content-Range", range), ("Content-Type", mime.into())], Some(&buf));
                let r = match r {
                    Ok(r) if r.status == 308 || (200..300).contains(&r.status) => r,
                    Ok(r) if r.status == 404 || r.status == 410 => break, // session gone: start over
                    other => {
                        // unknown outcome: ask where the server is, then continue from there
                        fails += 1;
                        if fails > 4 {
                            return Err(other.err().unwrap_or_else(|| CoreError::Network("upload failed".into())));
                        }
                        std::thread::sleep(self.retry_base * fails);
                        let q = self.request_with(agent_noredirect(), "PUT", &session, &[("Content-Range", format!("bytes */{total}"))], Some(&[]))?;
                        if (200..300).contains(&q.status) {
                            return Ok(serde_json::from_str(&q.body).unwrap_or(Value::Null));
                        }
                        offset = q.range.as_deref().and_then(|r| r.rsplit('-').next()).and_then(|n| n.parse::<u64>().ok()).map_or(0, |n| n + 1);
                        continue;
                    }
                };
                if (200..300).contains(&r.status) {
                    return Ok(serde_json::from_str(&r.body).unwrap_or(Value::Null));
                }
                offset = r.range.as_deref().and_then(|r| r.rsplit('-').next()).and_then(|n| n.parse::<u64>().ok()).map_or(end, |n| n + 1);
            }
        }
        Err(CoreError::Network("Drive upload session kept expiring".into()))
    }
}

impl RemoteStore for GoogleDrive {
    fn describe(&self) -> String {
        match &self.root {
            DriveRoot::Named { name, .. } => format!("Google Drive folder \"{name}\""),
            DriveRoot::Id(id) => format!("Google Drive folder {id}"),
        }
    }

    fn list(&self, cursor: Option<&str>) -> Result<Listing> {
        let cur = cursor.and_then(|c| serde_json::from_str::<Cursor>(c).ok());
        if let Some(c) = &cur {
            let mut cache = self.cache.lock().unwrap();
            if cache.root_id.is_none() {
                cache.hint = Some(c.root.clone());
            }
        }
        let root = self.root_id()?;
        // a token from before drive.file: adopt foreign items (once, then whenever one shows up)
        let full_access = self.auth.has_full_drive_access();
        if let Some(cur) = cur {
            if cur.root == root && (cur.adopted || !full_access) {
                if let Some(l) = self.changes(cur, full_access)? {
                    return Ok(l);
                }
            }
        }
        self.full_list(full_access)
    }

    fn download(&self, file: &RemoteFile, dest: &Path) -> Result<()> {
        let mut refreshed = false;
        let mut attempt = 0;
        loop {
            let token = self.auth.access_token()?;
            let url = self.url(&format!("/files/{}", file.id), &[("alt", "media")]);
            let req = ureq::http::Request::builder().method("GET").uri(&url).header("Authorization", format!("Bearer {token}")).body(()).map_err(net)?;
            match agent().run(req) {
                Ok(mut r) => {
                    let status = r.status().as_u16();
                    if (200..300).contains(&status) {
                        let mut out = fs::File::create(dest)?;
                        std::io::copy(&mut r.body_mut().as_reader(), &mut out).map_err(net)?;
                        return Ok(());
                    }
                    let text = r.body_mut().read_to_string().unwrap_or_default();
                    let resp = Resp { status, body: text, location: None, range: None };
                    if status == 401 && !refreshed {
                        refreshed = true;
                        self.auth.force_refresh()?;
                        continue;
                    }
                    if let Some(e) = sign_in_error(status, &resp.body) {
                        return Err(e);
                    }
                    if (status == 429 || status >= 500) && attempt < 5 {
                        attempt += 1;
                        std::thread::sleep(self.retry_base * 2u32.pow(attempt - 1));
                        continue;
                    }
                    return Err(Self::err(&resp));
                }
                Err(e) => {
                    if attempt < 5 {
                        attempt += 1;
                        std::thread::sleep(self.retry_base * 2u32.pow(attempt - 1));
                        continue;
                    }
                    return Err(net(e));
                }
            }
        }
    }

    fn upload(&self, path: &str, local: &Path, modified_ms: i64, existing: Option<&RemoteFile>) -> Result<RemoteFile> {
        let size = fs::metadata(local)?.len();
        let mime = mime_for(path);
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let mut meta = json!({ "modifiedTime": format_rfc3339(modified_ms) });
        let id = existing.map(|e| e.id.as_str());
        if id.is_none() {
            let parent = self.ensure_folder(dir)?;
            meta["name"] = json!(name);
            meta["parents"] = json!([parent]);
        }
        let v = if size <= MULTIPART_MAX { self.upload_multipart(id, &meta, local, mime)? } else { self.upload_resumable(id, &meta, local, mime)? };
        let f = parse_file(&v).ok_or_else(|| CoreError::Network("Drive did not return the uploaded file".into()))?;
        Ok(self.to_remote(&f, path.to_string()))
    }

    fn delete(&self, file: &RemoteFile) -> Result<()> {
        self.send_json("PATCH", &format!("/files/{}", file.id), &[("fields", "id")], &json!({"trashed": true}))?;
        Ok(())
    }
}
