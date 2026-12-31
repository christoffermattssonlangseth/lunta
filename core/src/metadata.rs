//! Metadata lookup: Crossref (DOI), Europe PMC (PMID / PMCID), arXiv.

use crate::model::*;
use crate::Library;
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

const UA: &str = "Lunta/0.1 (reference manager)";

pub(crate) fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .tls_config(crate::tls::config())
            .timeout_global(Some(Duration::from_secs(30)))
            // a host that doesn't answer at all (a broken route) is given up on soon
            .timeout_connect(Some(Duration::from_secs(8)))
            .build()
            .into()
    })
}

pub(crate) fn get_text(url: &str) -> Result<String> {
    get_text_within(url, None)
}

/// How long a lookup that only adds to what is already known may take (Europe PMC next to
/// Crossref, the places a PDF may be): Europe PMC has minutes when it answers in 0.3 s or not
/// at all, and waiting the full 30 s for it held up adding a paper and finding its PDF.
pub(crate) const LOOKUP_LIMIT: Duration = Duration::from_secs(8);

/// Of two sources asked at once for the same thing, how much longer the second gets once the
/// first has answered.
pub(crate) const GRACE: Duration = Duration::from_millis(1500);

/// Runs `f` on a thread of its own; its answer comes on the channel (none if it panicked).
pub(crate) fn answer_later<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> std::sync::mpsc::Receiver<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx
}

/// `get_text`, given up after `limit` (the waits before trying again included; None: the
/// agent's 30 s for each try).
pub(crate) fn get_text_within(url: &str, limit: Option<Duration>) -> Result<String> {
    // "too many requests" (OpenAlex's rate limit) or "unavailable": wait a little and try again,
    // unless the service says it won't answer for hours (OpenAlex's daily allowance is used up)
    let url = openalex_url(url);
    let host = url.split('/').nth(2).unwrap_or("the server").to_string();
    // OpenAlex said not to ask until later (its daily allowance): not asked again before then
    openalex_gate(&url)?;
    if host == "api.openalex.org" {
        count_openalex_request();
    }
    let waits = [Duration::from_millis(1500), Duration::from_secs(4)];
    let mut attempt = 0;
    let t0 = std::time::Instant::now();
    loop {
        let mut cfg = agent().get(&url).header("User-Agent", UA).config().http_status_as_error(false);
        if let Some(l) = limit {
            let left = l.saturating_sub(t0.elapsed());
            if left.is_zero() {
                return Err(CoreError::Network(format!("{host} didn't answer in time")));
            }
            cfg = cfg.timeout_global(Some(left));
        }
        let mut r = cfg.build().call().map_err(|e| match e {
            ureq::Error::Timeout(_) => CoreError::Network(format!("{host} didn't answer in time; try again in a minute")),
            e => CoreError::Network(e.to_string()),
        })?;
        let code = r.status().as_u16();
        if (200..300).contains(&code) {
            return r.body_mut().read_to_string().map_err(|e| CoreError::Network(e.to_string()));
        }
        if code == 429 || code == 503 {
            let retry_after = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
            let body = r.body_mut().with_config().limit(64 * 1024).read_to_string().unwrap_or_default();
            if let Some(why) = refusal(&host, code, retry_after, &body) {
                note_refusal(&host, retry_after, &why);
                return Err(CoreError::Network(why));
            }
            // the wait the service asks for, when it is short; else a little more each time
            let wait = waits.get(attempt).map(|w| retry_after.filter(|s| (1..=10).contains(s)).map(Duration::from_secs).unwrap_or(*w));
            if let Some(w) = wait.filter(|w| limit.is_none_or(|l| t0.elapsed() + *w < l)) {
                std::thread::sleep(w);
                attempt += 1;
                if host == "api.openalex.org" {
                    count_openalex_request();
                }
                continue;
            }
            return Err(CoreError::Network(if code == 429 {
                format!("{host} is busy (too many requests right now); try again in a minute")
            } else {
                format!("{host} is unavailable right now; try again in a minute")
            }));
        }
        if host == "api.openalex.org" && (code == 401 || code == 403) && url.contains("api_key=") {
            let body = r.body_mut().with_config().limit(64 * 1024).read_to_string().unwrap_or_default();
            if unverified_key(code, &body) && !openalex_key_pending() {
                // the key isn't confirmed yet: without it meanwhile (this request too)
                note_key_pending();
                return get_text_within(&url.split("api_key=").next().unwrap_or(&url).trim_end_matches(['&', '?']).to_string(), limit);
            }
        }
        return Err(CoreError::Network(format!("{host} answered HTTP {code}")));
    }
}

// ---------------------------------------------------------------- OpenAlex's allowance

/// OpenAlex charges each request against a daily allowance: without an API key one allowance
/// ($0.10 a day) is shared by everyone on the network's address (a university, a phone carrier's
/// shared address), with a free key the user has their own ($1 a day). A search costs ten times
/// a filtered list; looking a work up by its id is free.
static OPENALEX_KEY: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// The start of the message when OpenAlex's daily allowance is used up (the apps show it).
pub const OPENALEX_ALLOWANCE: &str = "OpenAlex's free daily allowance";

/// Sets the OpenAlex API key every request to OpenAlex carries ("" for none).
pub fn set_openalex_key(key: &str) {
    let k: String = key.trim().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    *OPENALEX_KEY.write().unwrap() = k;
}

pub fn openalex_key() -> String {
    OPENALEX_KEY.read().unwrap().clone()
}

/// The address with the API key, when it is OpenAlex's and a key is set.
pub(crate) fn openalex_url(url: &str) -> String {
    // a key not yet confirmed (its email's link not clicked) is refused: without it meanwhile
    if openalex_key_pending() {
        return url.to_string();
    }
    with_key(url, &openalex_key())
}

/// A new key OpenAlex refused as not yet confirmed: (the key, until when it isn't tried again,
/// seconds since 1970).
static KEY_PENDING: std::sync::Mutex<Option<(String, u64)>> = std::sync::Mutex::new(None);

/// The API key is waiting to be confirmed (OpenAlex sends a link to its email address): requests
/// go without it meanwhile, and it is tried again every ten minutes.
pub fn openalex_key_pending() -> bool {
    let key = openalex_key();
    let p = KEY_PENDING.lock().unwrap();
    !key.is_empty() && p.as_ref().is_some_and(|(k, until)| *k == key && unix_now() < *until)
}

/// Whether OpenAlex refused a request because its key isn't confirmed yet (401 or 403 that says so).
pub(crate) fn unverified_key(code: u16, body: &str) -> bool {
    let b = body.to_lowercase();
    (code == 401 || code == 403) && ["verif", "confirm", "activat", "not active", "inactive", "pending"].iter().any(|w| b.contains(w))
}

pub(crate) fn note_key_pending() {
    *KEY_PENDING.lock().unwrap() = Some((openalex_key(), unix_now() + 600));
}

// ---------------------------------------------------------------- a free API key

/// Where to sign up for a key on OpenAlex's website, and where the key is then shown.
pub const OPENALEX_SIGNUP: &str = "https://openalex.org/signup";
pub const OPENALEX_KEY_PAGE: &str = "https://openalex.org/settings/api-key";

/// Asks OpenAlex for a free API key for this email address (the user's own, typed by them; sent
/// only to OpenAlex, only then). OpenAlex emails a link to confirm it; the key works once that is
/// clicked (help.openalex.org, rate limits and authentication). The key, or what OpenAlex said.
pub fn request_openalex_key(email: &str) -> Result<String> {
    request_openalex_key_with(email, &|url, body| {
        let mut r = agent()
            .post(url)
            .header("User-Agent", UA)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .config()
            .http_status_as_error(false)
            .build()
            .send(body)
            .map_err(|e| CoreError::Network(format!("Couldn't reach OpenAlex: {e}")))?;
        let code = r.status().as_u16();
        let text = r.body_mut().with_config().limit(64 * 1024).read_to_string().unwrap_or_default();
        Ok((code, text))
    })
}

/// `request_openalex_key` with `post` (url, JSON body) → (status, body): the network, or a test's.
pub fn request_openalex_key_with(email: &str, post: &dyn Fn(&str, &str) -> Result<(u16, String)>) -> Result<String> {
    let e = email.trim();
    let plausible = e.len() <= 254 && e.split_once('@').is_some_and(|(a, d)| !a.is_empty() && d.contains('.') && !d.starts_with('.') && !d.ends_with('.')) && !e.contains(char::is_whitespace);
    if !plausible {
        return Err(CoreError::Invalid("That doesn’t look like an email address.".into()));
    }
    let body = serde_json::json!({ "email": e }).to_string();
    let (code, text) = post("https://api.openalex.org/api-keys", &body)?;
    let j: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    // the key, wherever the answer puts it
    let key = ["api_key", "key", "apiKey"]
        .iter()
        .find_map(|k| j[*k].as_str().or_else(|| j["data"][*k].as_str()).or_else(|| j["result"][*k].as_str()))
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    if (200..300).contains(&code) {
        return key.ok_or_else(|| CoreError::Invalid("OpenAlex didn’t send a key back. Sign up on openalex.org instead.".into()));
    }
    let said = ["message", "error", "detail"].iter().find_map(|k| j[*k].as_str().map(str::to_string).or_else(|| j[*k]["message"].as_str().map(str::to_string)));
    // OpenAlex answered: its own words, not "network error: …" (e.g. "Too many new accounts from this email
    // provider…", which asks for a university or work address).
    Err(CoreError::Invalid(match said {
        Some(m) if !m.trim().is_empty() => format!("OpenAlex: {}", m.trim()),
        _ if code == 429 => "OpenAlex is busy; try again in a minute, or sign up on openalex.org.".into(),
        _ => format!("OpenAlex answered HTTP {code}. Sign up on openalex.org instead."),
    }))
}

pub(crate) fn with_key(url: &str, key: &str) -> String {
    if key.is_empty() || !url.starts_with("https://api.openalex.org/") || url.contains("api_key=") {
        return url.to_string();
    }
    format!("{url}{}api_key={key}", if url.contains('?') { '&' } else { '?' })
}

/// OpenAlex refused until later (its daily allowance used up, or a long Retry-After): (the key it
/// was for, until when in seconds since 1970, what it said). Nothing more is asked of OpenAlex
/// with that key until then (Find PDF, New for You, the checks): each request would only be
/// refused again, and some of them count against the next day's allowance on some networks.
static OPENALEX_BLOCK: std::sync::Mutex<Option<(String, u64, String)>> = std::sync::Mutex::new(None);

/// OpenAlex requests made by this process (a test's and the run report's count).
static OPENALEX_REQUESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn count_openalex_request() {
    OPENALEX_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// How many requests this process has made to OpenAlex.
pub fn openalex_requests() -> u64 {
    OPENALEX_REQUESTS.load(std::sync::atomic::Ordering::SeqCst)
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The next midnight UTC after `secs` (seconds since 1970): when OpenAlex's allowance renews.
pub fn next_utc_midnight(secs: u64) -> u64 {
    (secs / 86_400 + 1) * 86_400
}

/// Err with what OpenAlex said, when it said not to ask before now (an address of OpenAlex's only).
pub(crate) fn openalex_gate(url: &str) -> Result<()> {
    if !url.starts_with("https://api.openalex.org/") {
        return Ok(());
    }
    // `cargo test` never asks OpenAlex: on a shared network every request counts against the
    // allowance of everyone on it (the live tests are #[ignore]d and run with the variable set)
    #[cfg(test)]
    if std::env::var_os("LUNTA_LIVE_OPENALEX").is_none() {
        return Err(CoreError::Network("OpenAlex isn't asked from tests (LUNTA_LIVE_OPENALEX=1 cargo test -- --ignored asks it)".into()));
    }
    let mut b = OPENALEX_BLOCK.lock().unwrap();
    match b.as_ref() {
        Some((key, until, why)) if *key == openalex_key() && unix_now() < *until => Err(CoreError::Network(why.clone())),
        Some(_) => {
            *b = None;
            Ok(())
        }
        None => Ok(()),
    }
}

/// Remembers a refusal from OpenAlex that lasts (see `refusal`): until the Retry-After, else until
/// the allowance renews at midnight UTC.
pub(crate) fn note_refusal(host: &str, retry_after: Option<u64>, why: &str) {
    if host != "api.openalex.org" {
        return;
    }
    let now = unix_now();
    let until = match retry_after {
        Some(s) if s > 0 => now + s.min(86_400),
        _ => next_utc_midnight(now),
    };
    *OPENALEX_BLOCK.lock().unwrap() = Some((openalex_key(), until, why.to_string()));
}

/// Forgets a refusal (a test's, or a new key's).
pub fn clear_openalex_block() {
    *OPENALEX_BLOCK.lock().unwrap() = None;
}

/// Why a service refuses for longer than is worth waiting (OpenAlex's daily allowance used up),
/// from a 429 or 503 answer; None when waiting a little may help.
pub(crate) fn refusal(host: &str, code: u16, retry_after: Option<u64>, body: &str) -> Option<String> {
    refusal_with(host, code, retry_after, body, !openalex_key().is_empty())
}

pub(crate) fn refusal_with(host: &str, code: u16, retry_after: Option<u64>, body: &str, url_has_key: bool) -> Option<String> {
    let budget = body.contains("budget") || body.contains("daily_budget");
    if host == "api.openalex.org" && code == 429 && (budget || retry_after.is_some_and(|s| s > 600)) {
        let hours = retry_after.map(|s| (s + 1800) / 3600).filter(|h| *h >= 1);
        let again = match hours {
            Some(1) => " (it renews in about an hour)".to_string(),
            Some(h) => format!(" (it renews in about {h} hours, at midnight UTC)"),
            None => " (it renews at midnight UTC)".to_string(),
        };
        return Some(if !url_has_key {
            format!("{OPENALEX_ALLOWANCE} for your network is used up{again}. A free OpenAlex API key (in New for You's settings) gives Lunta its own.")
        } else {
            format!("{OPENALEX_ALLOWANCE} for your API key is used up{again}.")
        });
    }
    if retry_after.is_some_and(|s| s > 600) {
        return Some(format!("{host} asks to wait {} minutes before asking again", retry_after.unwrap_or(0) / 60));
    }
    None
}

/// A web page, fetched once with the same agent and User-Agent: (address after redirects,
/// content type, body). For adding a web page by its link (`webmeta`).
pub(crate) fn get_page(url: &str) -> Result<(String, String, Vec<u8>)> {
    use ureq::ResponseExt;
    let host = url.split('/').nth(2).unwrap_or("the site").to_string();
    let mut r = agent()
        .get(url)
        .header("User-Agent", UA)
        .header("Accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => CoreError::Network(format!("{host} answered HTTP {code}")),
            e => CoreError::Network(format!("Couldn't open {host}: {e}")),
        })?;
    let final_url = r.get_uri().to_string();
    let content_type = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let body = r.body_mut().with_config().limit(15 * 1024 * 1024).read_to_vec().map_err(|e| CoreError::Network(e.to_string()))?;
    Ok((final_url, content_type, body))
}

/// What a conditional GET brought: the page, or `not_modified` (HTTP 304: as it was when the
/// validators were given).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConditionalPage {
    /// the address after redirects
    pub url: String,
    pub not_modified: bool,
    pub content_type: String,
    pub body: Vec<u8>,
    /// the validators to give next time ("" when the server gave none)
    pub etag: String,
    pub last_modified: String,
}

/// A site's feed (or the page to find it in), fetched straight from the site with the same agent
/// and User-Agent, given up after `limit`. With `etag` / `last_modified` from the last time the
/// request is conditional (If-None-Match, If-Modified-Since): a feed that hasn't changed answers
/// 304 and nothing is downloaded. For the sites you follow in New for You (foryou/feeds.rs).
/// Whether an address is on the public web: http(s), and its host is no name or number for this
/// computer or a private network (localhost, 10/8, 192.168/16, a router's link-local address,
/// IPv6's own ranges). A site's feed, or a redirect, then can't point Lunta at a printer, a router
/// or a service on this computer.
pub(crate) fn public_web_address(url: &str) -> std::result::Result<(), String> {
    use std::net::{IpAddr, ToSocketAddrs};
    let (scheme, rest) = url.split_once("://").ok_or("not a web address")?;
    let port = match scheme.to_ascii_lowercase().as_str() {
        "https" => 443,
        "http" => 80,
        _ => return Err("not a web address".into()),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or("not a web address")?;
        (h.to_string(), after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(port))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().map_err(|_| "not a web address")?),
            None => (authority.to_string(), port),
        }
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal") {
        return Err(format!("{host} is on this computer or its network"));
    }
    let addrs: Vec<IpAddr> = (host.as_str(), port).to_socket_addrs().map_err(|_| format!("Couldn't find {host}"))?.map(|a| a.ip()).collect();
    if addrs.is_empty() || addrs.iter().any(|ip| private_ip(*ip)) {
        return Err(format!("{host} is on this computer or its network"));
    }
    Ok(())
}

/// An address on this computer or a private network (loopback, 10/8, 172.16/12, 192.168/16,
/// link-local such as 169.254.169.254, 100.64/10, 198.18/15, IPv6 loopback, unique-local and
/// link-local, and IPv4 ones written as IPv6).
fn private_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    let v4 = |a: std::net::Ipv4Addr| {
        let o = a.octets();
        a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast()
            || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
    };
    match ip {
        IpAddr::V4(a) => v4(a),
        IpAddr::V6(a) => {
            let s = a.segments();
            a.is_loopback() || a.is_unspecified() || a.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80
                || a.to_ipv4_mapped().is_some_and(v4)
        }
    }
}

/// Resolves a host as usual, then refuses it when any of its addresses is on this computer or a
/// private network. It is what the connection is made to, so a name that answered with a public
/// address when `public_web_address` asked and with 127.0.0.1 a moment later (DNS rebinding)
/// isn't connected to. TLS still checks the certificate against the host name in the address.
/// The proxy you set up (HTTPS_PROXY) is asked as it is.
type Lookup = fn(&ureq::http::Uri, &ureq::config::Config, ureq::unversioned::transport::NextTimeout) -> std::result::Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error>;

#[derive(Debug)]
struct PublicOnly(Lookup);

impl ureq::unversioned::resolver::Resolver for PublicOnly {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: ureq::unversioned::transport::NextTimeout) -> std::result::Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let addrs = (self.0)(uri, config, timeout)?;
        let host = uri.host().unwrap_or("").trim_start_matches('[').trim_end_matches(']');
        if config.proxy().is_some_and(|p| p.host().trim_start_matches('[').trim_end_matches(']').eq_ignore_ascii_case(host)) {
            return Ok(addrs);
        }
        if addrs.is_empty() || addrs.iter().any(|a| private_ip(a.ip())) {
            return Err(ureq::Error::Io(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{host} is on this computer or its network"))));
        }
        Ok(addrs)
    }
}

fn default_resolve(uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: ureq::unversioned::transport::NextTimeout) -> std::result::Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
    use ureq::unversioned::resolver::Resolver;
    ureq::unversioned::resolver::DefaultResolver::default().resolve(uri, config, timeout)
}

/// The agent for the public web only (site feeds): `agent()`'s settings, connecting only to the
/// public addresses its resolver allows.
fn public_agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .tls_config(crate::tls::config())
            .timeout_global(Some(Duration::from_secs(30)))
            .timeout_connect(Some(Duration::from_secs(8)))
            .build();
        ureq::Agent::with_parts(config, ureq::unversioned::transport::DefaultConnector::default(), PublicOnly(default_resolve))
    })
}

/// "scheme://host:port" of an address, lowercased, the port given when it is the scheme's.
fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h).to_ascii_lowercase();
    let default = match scheme.as_str() {
        "https" => ":443",
        "http" => ":80",
        _ => "",
    };
    let has_port = match authority.strip_prefix('[') {
        Some(v6) => v6.contains("]:"),
        None => authority.contains(':'),
    };
    if has_port { format!("{scheme}://{authority}") } else { format!("{scheme}://{authority}{default}") }
}

/// A feed or page from the public web, following at most five redirects, each checked with
/// `public_web_address` and connected only to public addresses (`public_agent`).
pub(crate) fn get_conditional(url: &str, etag: &str, last_modified: &str, limit: Duration) -> Result<ConditionalPage> {
    follow_redirects(url, etag, last_modified, |at, etag, modified| {
        public_web_address(at).map_err(CoreError::Network)?;
        get_conditional_once(at, etag, modified, limit)
    })
}

/// Asks `hop` for the address and the redirects it gives, at most five. The validators (an ETag
/// and Last-Modified from this site the last time) go only to the address's own origin: a
/// redirect to another site isn't given them, and validators that came from another site's
/// answer aren't kept (they would go to this one next time).
fn follow_redirects(url: &str, etag: &str, last_modified: &str, mut hop: impl FnMut(&str, &str, &str) -> Result<Hop>) -> Result<ConditionalPage> {
    let home = origin_of(url);
    let mut at = url.to_string();
    for _ in 0..=5 {
        let same = origin_of(&at) == home;
        let (e, m) = if same { (etag, last_modified) } else { ("", "") };
        match hop(&at, e, m)? {
            Hop::Page(mut p) => {
                if !same {
                    p.etag.clear();
                    p.last_modified.clear();
                }
                return Ok(p);
            }
            Hop::Redirect(next) => at = next,
        }
    }
    Err(CoreError::Network(format!("{} redirected too many times", url.split('/').nth(2).unwrap_or("the site"))))
}

enum Hop {
    Page(ConditionalPage),
    Redirect(String),
}

/// Joins a redirect's Location to the address it came from.
fn resolve_location(base: &str, loc: &str) -> String {
    if loc.contains("://") {
        return loc.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    let host = rest.split('/').next().unwrap_or("");
    if let Some(r) = loc.strip_prefix("//") {
        return format!("{scheme}://{r}");
    }
    if loc.starts_with('/') {
        return format!("{scheme}://{host}{loc}");
    }
    let dir = base.split(['?', '#']).next().unwrap_or(base);
    let dir = if dir.matches('/').count() > 2 { &dir[..dir.rfind('/').unwrap() + 1] } else { "" };
    if dir.is_empty() { format!("{scheme}://{host}/{loc}") } else { format!("{dir}{loc}") }
}

fn get_conditional_once(url: &str, etag: &str, last_modified: &str, limit: Duration) -> Result<Hop> {
    use ureq::ResponseExt;
    let host = url.split('/').nth(2).unwrap_or("the site").to_string();
    let mut req = public_agent()
        .get(url)
        .header("User-Agent", UA)
        .header("Accept", "application/rss+xml, application/atom+xml, application/rdf+xml;q=0.9, application/xml;q=0.8, text/xml;q=0.8, text/html;q=0.7, */*;q=0.5");
    if !etag.is_empty() {
        req = req.header("If-None-Match", etag);
    }
    if !last_modified.is_empty() {
        req = req.header("If-Modified-Since", last_modified);
    }
    let mut r = req.config().http_status_as_error(false).max_redirects(0).timeout_global(Some(limit)).build().call().map_err(|e| match e {
        ureq::Error::Timeout(_) => CoreError::Network(format!("{host} didn't answer in time")),
        e => CoreError::Network(format!("Couldn't open {host}: {e}")),
    })?;
    let code = r.status().as_u16();
    if matches!(code, 301 | 302 | 303 | 307 | 308) {
        let loc = r.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or("").trim().to_string();
        if loc.is_empty() {
            return Err(CoreError::Network(format!("{host} answered HTTP {code}")));
        }
        return Ok(Hop::Redirect(resolve_location(url, &loc)));
    }
    let new_etag = r.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or("").trim().to_string();
    let new_modified = r.headers().get("last-modified").and_then(|v| v.to_str().ok()).unwrap_or("").trim().to_string();
    let content_type = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let final_url = r.get_uri().to_string();
    if code == 304 {
        return Ok(Hop::Page(ConditionalPage {
            url: final_url,
            not_modified: true,
            content_type,
            body: vec![],
            etag: if new_etag.is_empty() { etag.to_string() } else { new_etag },
            last_modified: if new_modified.is_empty() { last_modified.to_string() } else { new_modified },
        }));
    }
    if !(200..300).contains(&code) {
        return Err(CoreError::Network(format!("{host} answered HTTP {code}")));
    }
    let body = r.body_mut().with_config().limit(10 * 1024 * 1024).read_to_vec().map_err(|e| CoreError::Network(e.to_string()))?;
    Ok(Hop::Page(ConditionalPage { url: final_url, not_modified: false, content_type, body, etag: new_etag, last_modified: new_modified }))
}

pub(crate) fn get_json(url: &str) -> Result<Value> {
    get_json_within(url, None)
}

pub(crate) fn get_json_within(url: &str, limit: Option<Duration>) -> Result<Value> {
    json(&get_text_within(url, limit)?)
}

fn json(text: &str) -> Result<Value> {
    serde_json::from_str(text).map_err(|e| CoreError::Network(format!("bad JSON: {e}")))
}

pub(crate) fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/:".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// "%2F" → "/" (a DOI in a link's query, "?doi=10.1002%2Fanie.2019"); the text as it is when it
/// isn't valid UTF-8 after decoding.
pub(crate) fn percent_decoded(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// The DOI in a text or link: "doi:", "https://doi.org/" and a publisher's address around it
/// left out ("/full", "/epdf", ".pdf", "&type=printable", "/suppl_file/…"), a full stop or
/// unbalanced bracket after it too, and text run on after it ("…447052doi:", a bioRxiv PDF's
/// header read without its space). bioRxiv and medRxiv DOIs without their version ("v2",
/// ".full-text"): the DOI is the same for every version. Old Wiley DOIs keep their "<…::…>"
/// ("10.1002/(SICI)1097-0061(20000630)17:2<146::AID-YEA24>3.0.CO;2-A").
pub fn doi_in(s: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    static RXIV: OnceLock<Regex> = OnceLock::new();
    static PARAM: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#"(?i)(10\.\d{4,9}/(?:<\d+::[^\s"<>]+>|[^\s"<>?#])+)"#).unwrap());
    let decoded = percent_decoded(s);
    let mut d = re.captures(&decoded)?.get(1)?.as_str().to_string();
    let low = d.to_ascii_lowercase();
    if let Some(i) = ["doi:", "https:", "http:", "/suppl_file/", "/suppl/"].iter().filter_map(|t| low.find(t)).min() {
        d.truncate(i);
    } else if low.ends_with("doi") && low[..low.len() - 3].ends_with(|c: char| c.is_ascii_digit()) {
        d.truncate(d.len() - 3);
    }
    // a link's further parameters ("?id=10.1371/journal.pone.0185809&type=printable")
    if let Some(m) = PARAM.get_or_init(|| Regex::new(r"&[A-Za-z_]+=").unwrap()).find(&d) {
        d.truncate(m.start());
    }
    loop {
        let before = d.len();
        for suf in ["/full", "/abstract", "/pdf", "/epdf", "/pdfdirect", "/fulltext", "/html", "/meta", ".full.pdf", ".full", ".pdf", ".abstract", ".short", "/"] {
            if d.len() > suf.len() && d.to_ascii_lowercase().ends_with(suf) {
                d.truncate(d.len() - suf.len());
            }
        }
        d = d.trim_end_matches(['.', ',', ';', ':', '\'']).to_string();
        // a bracket closing one the DOI didn't open ("(doi:10.1038/x)")
        while d.ends_with(')') && d.matches('(').count() < d.matches(')').count() {
            d.pop();
        }
        if d.len() == before {
            break;
        }
    }
    let rxiv = RXIV.get_or_init(|| Regex::new(r"(?i)^(10\.(?:1101|64898)/(?:\d{4}\.\d{2}\.\d{2}\.)?\d{6,8})(?:v\d+|\.[a-z][a-z-]*)*$").unwrap());
    if let Some(c) = rxiv.captures(&d) {
        d = c[1].to_string();
    }
    (d.len() > 8).then_some(d)
}

pub fn normalize_doi(s: &str) -> String {
    doi_in(s).unwrap_or_default().to_lowercase()
}

/// Two papers' PubMed IDs, PMCIDs or arXiv ids (the version left out) that are both there and
/// differ: they are two works, whatever their titles say.
pub(crate) fn other_ids_conflict(a: &PaperMeta, b: &PaperMeta) -> bool {
    let differ = |x: String, y: String| !x.is_empty() && !y.is_empty() && x != y;
    let pmid = |m: &PaperMeta| m.pmid.trim().trim_start_matches("PMID:").trim().to_string();
    let pmcid = |m: &PaperMeta| m.pmcid.trim().to_lowercase().trim_start_matches("pmc").to_string();
    let arxiv = |m: &PaperMeta| arxiv_in(&m.arxiv).or_else(|| arxiv_in(&m.doi)).unwrap_or_default().to_lowercase();
    differ(pmid(a), pmid(b)) || differ(pmcid(a), pmcid(b)) || differ(arxiv(a), arxiv(b))
}

/// Two papers whose DOIs, or other identifiers (`other_ids_conflict`), are both there and
/// differ: not to be taken for one another by their titles.
pub(crate) fn ids_conflict(a: &PaperMeta, b: &PaperMeta) -> bool {
    let (x, y) = (normalize_doi(&a.doi), normalize_doi(&b.doi));
    (!x.is_empty() && !y.is_empty() && x != y) || other_ids_conflict(a, b)
}

/// An arXiv id: "2101.00001" (bare, "arXiv:", an arxiv.org link or the arXiv DOI; the version
/// left out) or an old one, "hep-th/9711200", "math.GT/0309136" (bare, or after "arXiv:" or in
/// a link).
pub(crate) fn arxiv_in(s: &str) -> Option<String> {
    static NEW: OnceLock<Regex> = OnceLock::new();
    static OLD: OnceLock<Regex> = OnceLock::new();
    static BARE: OnceLock<Regex> = OnceLock::new();
    let new = NEW.get_or_init(|| {
        Regex::new(r"(?i)(?:arxiv\.org/(?:abs|pdf|html)/|arxiv:\s*|10\.48550/arxiv\.)?(\d{4}\.\d{4,5})(?:v\d+)?").unwrap()
    });
    let old = OLD.get_or_init(|| {
        Regex::new(r"(?i)(?:arxiv\.org/(?:abs|pdf|html)/|arxiv:\s*|10\.48550/arxiv\.|^\s*)([a-z]+(?:-[a-z]+)?(?:\.[a-z]{2})?/\d{7})(?:v\d+)?(?:\.pdf)?/?\s*(?:$|[?#])").unwrap()
    });
    let bare = BARE.get_or_init(|| Regex::new(r"^\d{4}\.\d{4,5}(v\d+)?$").unwrap());
    let t = s.trim();
    if let Some(c) = old.captures(t) {
        let id = c[1].to_string();
        // the archive in lower case, its subject class in capitals ("math.GT")
        return Some(match id.split_once('.') {
            Some((a, rest)) if rest.len() > 3 => format!("{}.{}{}", a.to_lowercase(), rest[..2].to_uppercase(), &rest[2..]),
            _ => id.to_lowercase(),
        });
    }
    if !(t.to_lowercase().contains("arxiv") || bare.is_match(t)) {
        return None;
    }
    Some(new.captures(t)?.get(1)?.as_str().to_string())
}

/// What an input is to be looked up by.
#[derive(Debug, PartialEq)]
pub(crate) enum Ident {
    Arxiv(String),
    Pmcid(String),
    /// A Europe PMC preprint id ("PPR1220275").
    Ppr(String),
    Doi(String),
    /// An Elsevier PII ("S0092867420305687"), from a ScienceDirect or Cell Press link.
    Pii(String),
    Pmid(String),
}

/// The identifier in an input: an arXiv id, a PMCID, a Europe PMC preprint, a DOI (also eLife's
/// and Nature's, from their article links), an Elsevier PII (ScienceDirect, Cell Press, linkinghub) or a
/// PubMed ID (bare, "PMID: …", or a PubMed or Europe PMC link).
pub(crate) fn identify(input: &str) -> Option<Ident> {
    static PMC: OnceLock<Regex> = OnceLock::new();
    static PPR: OnceLock<Regex> = OnceLock::new();
    static PII: OnceLock<Regex> = OnceLock::new();
    static ELIFE: OnceLock<Regex> = OnceLock::new();
    static NATURE: OnceLock<Regex> = OnceLock::new();
    static PMID: OnceLock<Regex> = OnceLock::new();
    let s = input.trim();
    if let Some(a) = arxiv_in(s) {
        return Some(Ident::Arxiv(a));
    }
    if let Some(c) = PMC.get_or_init(|| Regex::new(r"(?i)\b(PMC\d{4,})\b").unwrap()).captures(s) {
        return Some(Ident::Pmcid(c[1].to_uppercase()));
    }
    if let Some(c) = PPR.get_or_init(|| Regex::new(r"(?i)(?:europepmc\.org/(?:abstract|article)/PPR/|^)(PPR\d{3,})\b").unwrap()).captures(s) {
        return Some(Ident::Ppr(c[1].to_uppercase()));
    }
    if let Some(d) = doi_in(s) {
        return Some(Ident::Doi(d));
    }
    let pii = PII.get_or_init(|| {
        Regex::new(r"(?i)(?:sciencedirect\.com/science/article/(?:abs/|am/)?pii/|linkinghub\.elsevier\.com/retrieve/pii/|cell\.com/[^\s?#]*?(?:fulltext|abstract|pdf|pii|retrieve/pii)/)([SB][0-9X()\-]{15,22})").unwrap()
    });
    if let Some(c) = pii.captures(s) {
        let p: String = c[1].chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
        if p.len() == 17 {
            return Some(Ident::Pii(p));
        }
    }
    if let Some(c) = ELIFE.get_or_init(|| Regex::new(r"(?i)elifesciences\.org/articles/(\d{4,6})\b").unwrap()).captures(s) {
        return Some(Ident::Doi(format!("10.7554/eLife.{}", &c[1])));
    }
    // Nature's journals: the article's name is its DOI's suffix ("…/articles/s41586-020-2649-2.pdf")
    if let Some(c) = NATURE.get_or_init(|| Regex::new(r"(?i)^https?://(?:www\.)?nature\.com/articles/([a-z][a-z0-9.\-]{4,}?)(?:\.pdf)?/?(?:[?#].*)?$").unwrap()).captures(s) {
        return Some(Ident::Doi(format!("10.1038/{}", &c[1])));
    }
    let pmid = PMID.get_or_init(|| {
        Regex::new(r"(?i)(?:pubmed\.ncbi\.nlm\.nih\.gov/|ncbi\.nlm\.nih\.gov/pubmed/|europepmc\.org/(?:abstract|article)/MED/)(\d{1,9})\b|^pmid\s*:?\s*(\d{1,9})$|^(\d{5,9})/?$").unwrap()
    });
    if let Some(c) = pmid.captures(s) {
        return c.iter().skip(1).flatten().next().map(|m| Ident::Pmid(m.as_str().to_string()));
    }
    None
}

/// What an input says about its paper without asking anyone: its DOI, PubMed ID, PMCID or arXiv
/// id, and the link as given ("https://…"). Its title is the input itself, until the details
/// come (`Library::start_add`). None when there is no identifier in it (a title, a web page).
pub fn placeholder(input: &str) -> Option<PaperMeta> {
    let s = input.trim();
    let mut m = PaperMeta { title: s.to_string(), ..Default::default() };
    match identify(s)? {
        Ident::Arxiv(a) => m.arxiv = a,
        Ident::Pmcid(p) => m.pmcid = p,
        Ident::Ppr(p) => m.url = format!("https://europepmc.org/article/PPR/{p}"),
        Ident::Doi(d) => m.doi = d,
        Ident::Pii(_) => {}
        Ident::Pmid(p) => m.pmid = p,
    }
    if m.url.is_empty() && (s.starts_with("http://") || s.starts_with("https://")) {
        m.url = s.to_string();
    }
    Some(m)
}

/// Whether `resolve` finds something to look up in the input (see `identify`). A link without
/// one is a web page (`webmeta::is_web_link`).
pub fn has_identifier(input: &str) -> bool {
    identify(input).is_some()
}

/// Looks up metadata for a DOI, PMID, PMCID, arXiv ID, or a link containing one of these.
pub fn resolve(input: &str) -> Result<PaperMeta> {
    resolve_with_source(input).map(|(m, _)| m)
}

/// Keep the provider that actually answered, including fallbacks and enrichment.
pub fn resolve_with_source(input: &str) -> Result<(PaperMeta, &'static str)> {
    let s = input.trim();
    match identify(s) {
        Some(Ident::Arxiv(a)) => arxiv_with_source(&a),
        Some(Ident::Pmcid(p)) => by_pubmed_id(&format!("PMCID:{p}"), &p),
        Some(Ident::Ppr(p)) => europe_pmc(&format!("EXT_ID:{p} AND SRC:PPR")).map(|m| (m, "Europe PMC")),
        Some(Ident::Doi(d)) => by_doi(&d),
        Some(Ident::Pii(p)) => by_doi(&crossref_pii(&p)?),
        Some(Ident::Pmid(p)) => by_pubmed_id(&format!("EXT_ID:{p} AND SRC:MED"), &p),
        None => Err(CoreError::Invalid(format!("no DOI, PubMed ID, PMCID or arXiv ID found in “{s}”"))),
    }
}

/// A DOI's details: Crossref's (Europe PMC, asked at the same time, adds the PubMed ids and an
/// abstract: Crossref rarely has them for biomedical papers; it isn't waited for long), else
/// DataCite's (Zenodo, figshare, Dryad, many repositories), else Europe PMC's.
fn by_doi(d: &str) -> Result<(PaperMeta, &'static str)> {
    let q = format!("DOI:\"{d}\"");
    let epmc = answer_later(move || europe_pmc_within(&q, Some(LOOKUP_LIMIT)));
    let crossref = crossref(d);
    let mut m = match crossref {
        Ok(m) => m,
        Err(CoreError::NotFound(_)) => match datacite(d) {
            Ok(m) => return Ok((m, "DataCite")),
            Err(e) => {
                return match epmc.recv_timeout(LOOKUP_LIMIT) {
                    Ok(Ok(m)) => Ok((m, "Europe PMC")),
                    _ => Err(match e {
                        CoreError::NotFound(_) => CoreError::NotFound(format!("No record of the DOI {d} at Crossref or DataCite: check that it is typed right.")),
                        e => e,
                    }),
                };
            }
        },
        Err(e) => {
            // Crossref unreachable: bioRxiv / medRxiv know their preprints, Europe PMC may know the paper
            if is_biorxiv_doi(d) {
                if let Ok(m) = biorxiv(d) {
                    return Ok((m, "bioRxiv/medRxiv"));
                }
            }
            return match epmc.recv_timeout(LOOKUP_LIMIT) {
                Ok(Ok(m)) => Ok((m, "Europe PMC")),
                _ => Err(e),
            };
        }
    };
    if let Ok(Ok(e)) = epmc.recv_timeout(GRACE) {
        fill(&mut m, e);
        return Ok((m, "Crossref + Europe PMC"));
    }
    Ok((m, "Crossref"))
}

/// A bioRxiv / medRxiv DOI: 10.1101/ with a date-numbered or (before December 2019) six-digit
/// suffix, or 10.64898/; not Cold Spring Harbor's journals ("10.1101/gr.275224.120").
pub(crate) fn is_biorxiv_doi(doi: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^10\.(?:1101/(?:\d{6}|\d{4}\.\d{2}\.\d{2}\.\d{6,8})|64898/\S+)$").unwrap())
        .is_match(doi.trim())
}

/// A preprint's details from bioRxiv's / medRxiv's own API (`api.biorxiv.org/details`), for when
/// Crossref can't be asked: the latest version's title, authors and abstract, the date it was
/// first posted (as Crossref gives it), its licence.
pub(crate) fn biorxiv(d: &str) -> Result<PaperMeta> {
    let servers = if preprint_server(d) == "medRxiv" { ["medrxiv", "biorxiv"] } else { ["biorxiv", "medrxiv"] };
    for srv in servers {
        let Ok(j) = get_json_within(&format!("https://api.biorxiv.org/details/{srv}/{}", d.trim()), Some(LOOKUP_LIMIT)) else { continue };
        if let Some(m) = biorxiv_item(&j) {
            return Ok(m);
        }
    }
    Err(CoreError::NotFound(format!("bioRxiv and medRxiv don't know {d}")))
}

pub(crate) fn biorxiv_item(j: &Value) -> Option<PaperMeta> {
    let list = j["collection"].as_array()?;
    let version = |e: &Value| s(&e["version"]).parse::<u32>().ok().or_else(|| e["version"].as_u64().map(|v| v as u32)).unwrap_or(0);
    let latest = list.iter().max_by_key(|e| version(e))?;
    let first = list.iter().min_by_key(|e| version(e))?;
    // "SO_SCPLOWTATEC_SCPLOW" → "STATE": the API's markers for small capitals and the like
    static MARK: OnceLock<Regex> = OnceLock::new();
    let mark = MARK.get_or_init(|| Regex::new(r"[OC]_(?:SCPLOW|FIGEXPANSION|FIG|LINKOUT|TBLEXPANSION|TBL|LIST|LI)").unwrap());
    let clean = |t: String| mark.replace_all(&t, "").split_whitespace().collect::<Vec<_>>().join(" ");
    let license = match s(&latest["license"]).to_lowercase().as_str() {
        "cc_by" => "http://creativecommons.org/licenses/by/4.0/".to_string(),
        "cc_by_nc" => "http://creativecommons.org/licenses/by-nc/4.0/".into(),
        "cc_by_nd" => "http://creativecommons.org/licenses/by-nd/4.0/".into(),
        "cc_by_nc_nd" => "http://creativecommons.org/licenses/by-nc-nd/4.0/".into(),
        "cc0" | "cc0_ng" => "http://creativecommons.org/publicdomain/zero/1.0/".into(),
        _ => String::new(),
    };
    let doi = s(&latest["doi"]);
    Some(PaperMeta {
        title: clean(s(&latest["title"])),
        authors: s(&latest["authors"])
            .split(';')
            .map(|a| match a.trim().split_once(", ") {
                Some((sur, given)) => format!("{} {}", given.trim(), sur.trim()),
                None => a.trim().to_string(),
            })
            .filter(|a| !a.is_empty())
            .collect(),
        date: s(&first["date"]),
        journal: if s(&latest["server"]).is_empty() { "bioRxiv".into() } else { s(&latest["server"]) },
        publisher: "Cold Spring Harbor Laboratory".into(),
        url: if doi.is_empty() { String::new() } else { format!("https://doi.org/{doi}") },
        doi,
        abstract_text: clean(s(&latest["abstract"])),
        license,
        work_type: "posted-content".into(),
        ..Default::default()
    })
}

/// A PubMed ID's or PMCID's details: Europe PMC's, else (it has minutes when it answers in 15 s
/// or not at all) NCBI's: the DOI from PubMed or PMC, and Crossref's details for it.
fn by_pubmed_id(query: &str, id: &str) -> Result<(PaperMeta, &'static str)> {
    let epmc = europe_pmc_within(query, Some(LOOKUP_LIMIT));
    let e = match epmc {
        Ok(m) => return Ok((m, "Europe PMC")),
        Err(e) => e,
    };
    match ncbi(id) {
        Ok(Some(m)) => Ok(m),
        Ok(None) => Err(match e {
            CoreError::NotFound(_) => CoreError::NotFound(format!("PubMed has no record of {id}.")),
            e => e,
        }),
        Err(_) => Err(match e {
            CoreError::Network(_) => CoreError::Network(format!("Europe PMC and PubMed didn't answer about {id}; try again in a minute.")),
            e => e,
        }),
    }
}

/// The DOI of an Elsevier PII, from Crossref (it keeps PIIs as the work's alternative ids).
fn crossref_pii(pii: &str) -> Result<String> {
    let j = get_json(&format!("https://api.crossref.org/works?filter=alternative-id:{pii}&rows=1&select=DOI"))?;
    let d = s(&j["message"]["items"][0]["DOI"]);
    if d.is_empty() {
        return Err(CoreError::NotFound(format!("Crossref doesn't know the article {pii}: add it by its DOI.")));
    }
    Ok(d)
}

/// NCBI's record of a PubMed ID or PMCID: Crossref's details by the DOI PubMed or PMC gives (with
/// the PubMed ids), else PubMed's own summary. None: NCBI doesn't know it.
fn ncbi(id: &str) -> Result<Option<(PaperMeta, &'static str)>> {
    let pmid = if id.to_uppercase().starts_with("PMC") {
        let j = get_json_within(&format!("https://pmc.ncbi.nlm.nih.gov/tools/idconv/api/v1/articles/?ids={id}&format=json&tool=lunta"), Some(LOOKUP_LIMIT))?;
        let r = &j["records"][0];
        let doi = s(&r["doi"]);
        if !doi.is_empty() {
            if let Ok(mut m) = crossref(&doi) {
                m.pmcid = id.to_uppercase();
                m.pmid = s(&r["pmid"]);
                return Ok(Some((m, "NCBI + Crossref")));
            }
        }
        s(&r["pmid"])
    } else {
        id.to_string()
    };
    if pmid.is_empty() {
        return Ok(None);
    }
    let j = get_json_within(&format!("https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esummary.fcgi?db=pubmed&id={pmid}&retmode=json&tool=lunta"), Some(LOOKUP_LIMIT))?;
    let Some(p) = pubmed_summary(&j["result"][pmid.as_str()], &pmid) else { return Ok(None) };
    // Crossref's details are fuller (authors' given names, the abstract, the licence)
    if !p.doi.is_empty() {
        if let Ok(mut m) = crossref(&p.doi) {
            m.pmid = p.pmid.clone();
            fill(&mut m, p);
            return Ok(Some((m, "NCBI + Crossref")));
        }
    }
    Ok(Some((p, "PubMed")))
}

/// A PubMed esummary record as details.
pub(crate) fn pubmed_summary(r: &Value, pmid: &str) -> Option<PaperMeta> {
    if r.is_null() || r["error"].is_string() || s(&r["title"]).is_empty() {
        return None;
    }
    let ids = r["articleids"].as_array().cloned().unwrap_or_default();
    let id_of = |t: &str| ids.iter().find(|x| s(&x["idtype"]) == t).map(|x| s(&x["value"])).unwrap_or_default();
    let (doi, pmc) = (id_of("doi"), id_of("pmc"));
    // first published: online ("epubdate") before in print; "2019 Oct 9", "2019 Oct", "2019 Spring"
    let date = {
        let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
        let parse = |d: &str| -> String {
            let w: Vec<&str> = d.split_whitespace().collect();
            let Some(y) = w.first().filter(|y| y.len() == 4 && y.chars().all(|c| c.is_ascii_digit())) else { return String::new() };
            let m = w.get(1).and_then(|m| months.iter().position(|x| m.to_lowercase().starts_with(x)));
            let day = w.get(2).and_then(|d| d.parse::<u32>().ok()).filter(|d| (1..=31).contains(d));
            match (m, day) {
                (Some(m), Some(d)) => format!("{y}-{:02}-{d:02}", m + 1),
                (Some(m), None) => format!("{y}-{:02}", m + 1),
                _ => y.to_string(),
            }
        };
        let (e, p) = (parse(&s(&r["epubdate"])), parse(&s(&r["pubdate"])));
        // (the more exact of two dates in the same month)
        match () {
            _ if e.is_empty() || p.starts_with(&e) => p,
            _ if p.is_empty() || e.starts_with(&p) => e,
            _ => p.min(e),
        }
    };
    let mut m = PaperMeta {
        title: crate::convert::html::decode(&s(&r["title"])).trim_end_matches('.').to_string(),
        authors: r["authors"].as_array().into_iter().flatten().map(|a| s(&a["name"])).filter(|n| !n.is_empty()).collect(),
        date,
        journal: s(&r["fulljournalname"]),
        volume: s(&r["volume"]),
        issue: s(&r["issue"]),
        pages: s(&r["pages"]),
        doi,
        pmid: pmid.to_string(),
        pmcid: pmc,
        work_type: "journal-article".into(),
        ..Default::default()
    };
    // "Garçon M" → "M Garçon"
    m.authors = crate::worktype::clean_authors(&m.authors);
    crate::worktype::tidy(&mut m);
    Some(m)
}

/// A DOI's DataCite record (Zenodo, figshare, Dryad, OSF, many repositories and some preprint
/// servers): datasets, software and texts Crossref doesn't have.
pub fn datacite(doi: &str) -> Result<PaperMeta> {
    let j = match get_json(&format!("https://api.datacite.org/dois/{}", enc(doi))) {
        Err(CoreError::Network(e)) if e.ends_with("HTTP 404") => return Err(CoreError::NotFound(format!("DataCite has no record for {doi}"))),
        r => r?,
    };
    datacite_item(&j["data"]["attributes"]).ok_or_else(|| CoreError::NotFound(format!("DataCite has no record for {doi}")))
}

/// A DataCite record's attributes as details.
pub(crate) fn datacite_item(a: &Value) -> Option<PaperMeta> {
    if a.is_null() {
        return None;
    }
    let authors = a["creators"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let (g, f) = (s(&c["givenName"]), s(&c["familyName"]));
            if f.is_empty() {
                // "Smith, Jane" from some repositories
                let n = s(&c["name"]);
                match (s(&c["nameType"]).as_str(), n.split_once(", ")) {
                    ("Organizational", _) => n,
                    (_, Some((fam, giv))) if !giv.contains(',') => format!("{giv} {fam}"),
                    _ => n,
                }
            } else {
                format!("{g} {f}").trim().to_string()
            }
        })
        .filter(|n| !n.is_empty())
        .collect();
    let titles = a["titles"].as_array().cloned().unwrap_or_default();
    let title = titles.iter().find(|t| t["titleType"].is_null()).or(titles.first()).map(|t| strip_tags(&s(&t["title"]))).unwrap_or_default();
    let subtitle = titles.iter().find(|t| s(&t["titleType"]) == "Subtitle").map(|t| strip_tags(&s(&t["title"]))).unwrap_or_default();
    let general = s(&a["types"]["resourceTypeGeneral"]);
    let work_type = match general.as_str() {
        "Preprint" => "posted-content",
        "Dataset" => "dataset",
        "Software" | "ComputationalNotebook" => "software",
        "JournalArticle" => "journal-article",
        "Book" => "book",
        "BookChapter" => "book-chapter",
        "ConferencePaper" => "proceedings-article",
        "Report" => "report",
        "Dissertation" => "dissertation",
        "Standard" => "standard",
        "PeerReview" => "peer-review",
        _ => match s(&a["types"]["citeproc"]).as_str() {
            "article-journal" => "journal-article",
            "dataset" => "dataset",
            "software" => "software",
            "report" => "report",
            "thesis" => "dissertation",
            _ => "",
        },
    };
    let date = a["dates"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| matches!(s(&d["dateType"]).as_str(), "Issued" | "Available"))
        .map(|d| s(&d["date"]).chars().take(10).collect::<String>())
        .filter(|d| d.len() >= 4 && d[..4].chars().all(|c| c.is_ascii_digit()))
        .unwrap_or_else(|| s(&a["publicationYear"]));
    let container = s(&a["container"]["title"]);
    let publisher = match &a["publisher"] {
        Value::Object(o) => o.get("name").map(s).unwrap_or_default(),
        v => s(v),
    };
    let abstract_text = a["descriptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| s(&d["descriptionType"]) == "Abstract")
        .map(|d| strip_tags(&s(&d["description"])))
        .unwrap_or_default();
    let license = a["rightsList"].as_array().into_iter().flatten().map(|r| s(&r["rightsUri"])).find(|u| u.contains("creativecommons")).unwrap_or_default();
    let mut m = PaperMeta {
        title: crate::worktype::join_subtitle(&title, &subtitle),
        authors,
        date,
        // a preprint's or an article's venue; a dataset's repository is its publisher
        journal: if !container.is_empty() { container } else if matches!(work_type, "posted-content" | "journal-article") { publisher.clone() } else { String::new() },
        volume: s(&a["container"]["volume"]),
        issue: s(&a["container"]["issue"]),
        publisher,
        doi: s(&a["doi"]),
        url: s(&a["url"]),
        abstract_text,
        keywords: a["subjects"].as_array().into_iter().flatten().map(|x| s(&x["subject"])).filter(|k| !k.is_empty() && !k.contains("FOS:")).take(12).collect(),
        license,
        work_type: work_type.into(),
        ..Default::default()
    };
    if m.title.is_empty() {
        return None;
    }
    crate::worktype::tidy(&mut m);
    Some(m)
}

fn fill(m: &mut PaperMeta, o: PaperMeta) {
    macro_rules! f { ($($x:ident),*) => { $( if m.$x.is_empty() { m.$x = o.$x.clone(); } )* } }
    f!(title, authors, date, journal, volume, issue, pages, publisher, doi, pmid, pmcid, arxiv, url, abstract_text, keywords, license, work_type, series, accessed);
}

fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => a.first().map(s).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Removes markup (JATS/HTML tags) from a title or abstract. Only real tags go: a "<" followed by
/// a tag name. A less-than sign in the text ("P<0.001", "n < 5") is kept; the old pattern took
/// everything from it to the next ">" with it, cutting abstracts in half.
///
/// Character references are decoded ("&#8211;", "&quot;", "&nbsp;"; some records escape them
/// twice: "&amp;#8211;"), and markup escaped in the record ("&lt;i&gt;Drosophila&lt;/i&gt;")
/// goes too, but only the tags titles are set with (i, b, sup, sub, scp, JATS and MathML).
pub(crate) fn strip_tags(x: &str) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    static ESCAPED: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r#"</?[A-Za-z][A-Za-z0-9:_.-]*(?:\s+[A-Za-z_:][-A-Za-z0-9_:.]*(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'<>]+))?)*\s*/?>"#).unwrap());
    let escaped = ESCAPED.get_or_init(|| {
        Regex::new(r#"(?i)</?(?:i|b|em|strong|sup|sub|scp|sc|u|span|italic|bold|small|br|p|inline-formula|tex-math|named-content|styled-content|(?:jats|mml):[a-z-]+)(?:\s+[a-z_:][-a-z0-9_:.]*\s*=\s*(?:"[^"]*"|'[^']*'))*\s*/?>"#).unwrap()
    });
    let t = tag.replace_all(x, " ");
    let mut t = crate::convert::html::decode(&t);
    if t.contains('&') {
        t = crate::convert::html::decode(&t);
    }
    let t = escaped.replace_all(&t, " ");
    // no space before punctuation a tag stood before ("<i>E. coli</i>." → "E. coli .")
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ").replace('\u{a0}', " ");
    Regex::new(r" ([.,;:?!)\]])").unwrap().replace_all(&t, "$1").replace("( ", "(").replace("[ ", "[")
}

pub(crate) fn crossref_url(doi: &str) -> String {
    format!("https://api.crossref.org/works/{}", enc(doi))
}

pub fn crossref(doi: &str) -> Result<PaperMeta> {
    let j = match get_json(&crossref_url(doi)) {
        Err(CoreError::Network(e)) if e.ends_with("HTTP 404") => return Err(CoreError::NotFound(format!("Crossref has no record for {doi}"))),
        r => r?,
    };
    let m = &j["message"];
    if m.is_null() {
        return Err(CoreError::NotFound(format!("Crossref has no record for {doi}")));
    }
    Ok(crossref_item(m))
}

/// A Crossref work (a /works/{doi} message, or an item of a /works search) as details.
pub(crate) fn crossref_item(m: &Value) -> PaperMeta {
    let mut list: Vec<Value> = m["author"].as_array().cloned().unwrap_or_default();
    // a consortium Crossref lists first next to the person who is ("The BELNEU consortium",
    // "Shaun Martin", …: both "first"; the paper is Martin et al.) goes after the people
    let org = |x: &Value| s(&x["family"]).is_empty() && s(&x["given"]).is_empty() && !s(&x["name"]).is_empty();
    let lead = list.iter().take_while(|x| org(x)).count();
    if lead > 0 && list.iter().skip(lead).any(|x| !org(x) && s(&x["sequence"]) == "first") {
        list.rotate_left(lead);
    }
    let authors = Some(&list)
        .map(|a| {
            a.iter()
                .map(|x| {
                    // some publishers send names in capitals ("M. G.", "KENDALL")
                    let given = crate::worktype::fix_name_part(&s(&x["given"]), false);
                    let family = crate::worktype::fix_name_part(&s(&x["family"]), true);
                    let n = format!("{given} {family}").trim().to_string();
                    if n.is_empty() { s(&x["name"]) } else { n }
                })
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let parts = m["issued"]["date-parts"][0].as_array().cloned().unwrap_or_default();
    let date = parts
        .iter()
        .filter_map(|p| p.as_i64())
        .enumerate()
        .map(|(i, v)| if i == 0 { format!("{v:04}") } else { format!("{v:02}") })
        .collect::<Vec<_>>()
        .join("-");
    let license = m["license"]
        .as_array()
        .and_then(|a| a.iter().map(|l| s(&l["URL"])).find(|u| u.contains("creativecommons")))
        .unwrap_or_default();
    let work_type = s(&m["type"]);
    let containers: Vec<String> = match &m["container-title"] {
        Value::Array(a) => a.iter().map(|t| strip_tags(&s(t))).collect(),
        v => vec![strip_tags(&s(v))],
    };
    let (mut journal, mut series) = crate::worktype::containers(&containers);
    if work_type == "book" || work_type == "monograph" || work_type == "edited-book" {
        // a book's container is its series
        if series.is_empty() {
            series = std::mem::take(&mut journal);
        }
    }
    // "PDFFigures 2.0" + "Mining Figures from Research Papers"; a title in capitals in title case
    let title = crate::worktype::join_subtitle(&strip_tags(&s(&m["title"])), &strip_tags(&s(&m["subtitle"])));
    let title = crate::worktype::fix_title_case(&title);
    // (a list of institutions; an object in older records)
    let institution = match &m["institution"] {
        Value::Array(a) => a.first().map(|i| s(&i["name"])).unwrap_or_default(),
        v => s(&v["name"]),
    };
    let publisher = match work_type.as_str() {
        // reports and theses: the institution, when Crossref names it
        "report" | "dissertation" if !institution.is_empty() => institution.clone(),
        _ => s(&m["publisher"]),
    };
    // a preprint's server: bioRxiv, medRxiv (Crossref has no container for them)
    if work_type == "posted-content" && journal.is_empty() {
        journal = if !institution.is_empty() { crate::journal::server_name(&institution) } else { preprint_server(&s(&m["DOI"])).to_string() };
    }
    PaperMeta {
        title,
        authors,
        date,
        journal,
        series,
        work_type,
        volume: s(&m["volume"]),
        issue: s(&m["issue"]),
        pages: s(&m["page"]),
        publisher,
        doi: s(&m["DOI"]),
        url: s(&m["URL"]),
        abstract_text: strip_tags(&s(&m["abstract"])).trim_start_matches("Abstract").trim().to_string(),
        keywords: m["subject"].as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default(),
        license,
        ..Default::default()
    }
}

pub fn europe_pmc(query: &str) -> Result<PaperMeta> {
    europe_pmc_within(query, None)
}

pub(crate) fn europe_pmc_url(query: &str) -> String {
    format!(
        "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query={}&resultType=core&format=json",
        enc(query).replace('/', "%2F")
    )
}

fn europe_pmc_within(query: &str, limit: Option<Duration>) -> Result<PaperMeta> {
    let j = get_json_within(&europe_pmc_url(query), limit)?;
    let r = &j["resultList"]["result"][0];
    if r.is_null() {
        return Err(CoreError::NotFound(format!("Europe PMC has no record for {query}")));
    }
    let authors = r["authorList"]["author"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    let n = format!("{} {}", s(&x["firstName"]), s(&x["lastName"])).trim().to_string();
                    if n.is_empty() { s(&x["fullName"]) } else { n }
                })
                .filter(|n| !n.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let ji = &r["journalInfo"];
    // preprints (bioRxiv, Research Square…) come from the source PPR
    let work_type = if s(&r["source"]) == "PPR" { "posted-content" } else if s(&ji["journal"]["title"]).is_empty() { "" } else { "journal-article" };
    let mut meta = PaperMeta {
        title: crate::worktype::fix_title_case(strip_tags(&s(&r["title"])).trim_end_matches('.')),
        authors,
        work_type: work_type.into(),
        date: {
            let d = s(&r["firstPublicationDate"]);
            if d.is_empty() { s(&r["pubYear"]) } else { d }
        },
        journal: s(&ji["journal"]["title"]),
        volume: s(&ji["volume"]),
        issue: s(&ji["issue"]),
        pages: s(&r["pageInfo"]),
        doi: s(&r["doi"]),
        pmid: s(&r["pmid"]),
        pmcid: s(&r["pmcid"]),
        abstract_text: strip_tags(&s(&r["abstractText"])),
        keywords: r["keywordList"]["keyword"].as_array().map(|a| a.iter().map(s).collect()).unwrap_or_default(),
        ..Default::default()
    };
    if work_type == "posted-content" && meta.journal.is_empty() {
        meta.journal = s(&r["bookOrReportDetails"]["publisher"]);
    }
    crate::worktype::tidy(&mut meta);
    Ok(meta)
}

fn xml_field(block: &str, tag: &str) -> Vec<String> {
    let re = Regex::new(&format!(r"(?s)<{tag}[^>]*>(.*?)</{tag}>")).unwrap();
    re.captures_iter(block).map(|c| c[1].split_whitespace().collect::<Vec<_>>().join(" ")).collect()
}

pub fn arxiv(id: &str) -> Result<PaperMeta> {
    arxiv_with_source(id).map(|(m, _)| m)
}

fn arxiv_with_source(id: &str) -> Result<(PaperMeta, &'static str)> {
    let xml = match get_text_within(&format!("https://export.arxiv.org/api/query?id_list={}", enc(id)), Some(Duration::from_secs(12))) {
        Ok(x) => x,
        // arXiv's API has slow minutes: its DOI's DataCite record has the details too
        Err(e) => {
            return match datacite(&format!("10.48550/arXiv.{id}")) {
                Ok(mut m) => {
                    m.journal = "arXiv".into();
                    m.work_type = "posted-content".into();
                    m.arxiv = id.to_string();
                    m.doi = format!("10.48550/arXiv.{id}");
                    m.url = format!("https://arxiv.org/abs/{id}");
                    m.publisher.clear();
                    Ok((m, "DataCite"))
                }
                Err(_) => Err(e),
            };
        }
    };
    arxiv_entry(&xml, id).map(|m| (m, "arXiv")).ok_or_else(|| CoreError::NotFound(format!("arXiv has no paper {id}")))
}

/// The paper in an arXiv API answer. Its DOI is arXiv's: the journal's DOI the authors gave
/// (`arxiv:doi`) is the published version's, offered as that by Check for Published Versions.
pub(crate) fn arxiv_entry(xml: &str, id: &str) -> Option<PaperMeta> {
    let entry = xml.split("<entry>").nth(1)?;
    let text = |t: &str| crate::convert::html::decode(t.trim());
    let authors = Regex::new(r"(?s)<author>\s*<name>(.*?)</name>").unwrap().captures_iter(entry).map(|c| text(&c[1])).collect();
    let title = xml_field(entry, "title").into_iter().next().map(|t| text(&t)).unwrap_or_default();
    if title.is_empty() || title == "Error" {
        return None;
    }
    Some(PaperMeta {
        title,
        authors,
        date: xml_field(entry, "published").into_iter().next().unwrap_or_default().chars().take(10).collect(),
        journal: "arXiv".into(),
        work_type: "posted-content".into(),
        doi: format!("10.48550/arXiv.{id}"),
        arxiv: id.to_string(),
        url: format!("https://arxiv.org/abs/{id}"),
        abstract_text: xml_field(entry, "summary").into_iter().next().map(|t| text(&t)).unwrap_or_default(),
        ..Default::default()
    })
}

// ---------------------------------------------------------------- open-access PDFs

/// A place an open-access PDF of a paper can be downloaded from.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct PdfCandidate {
    pub url: String,
    /// Human-readable source, e.g. "PubMed Central" or "bioRxiv (preprint)".
    pub label: String,
    /// "published", "accepted" or "preprint".
    pub version: String,
}

/// DOIs of preprint servers (bioRxiv/medRxiv, arXiv, Research Square, SSRN, OSF, PsyArXiv,
/// ChemRxiv, Preprints.org, Authorea).
pub fn is_preprint_doi(doi: &str) -> bool {
    let d = doi.to_lowercase();
    ["10.1101/", "10.64898/", "10.48550/", "10.21203/", "10.2139/ssrn", "10.31219/", "10.31234/", "10.26434/", "10.20944/", "10.22541/"]
        .iter()
        .any(|p| d.starts_with(p))
}

/// The preprint server of a preprint DOI ("" when it isn't one Lunta knows).
pub(crate) fn preprint_server(doi: &str) -> &'static str {
    let d = doi.to_lowercase();
    let last = d.rsplit(['.', '/']).next().unwrap_or("");
    [
        ("10.1101/", if last.len() == 8 && last.chars().all(|c| c.is_ascii_digit()) { "medRxiv" } else { "bioRxiv" }),
        ("10.64898/", "bioRxiv"),
        ("10.48550/", "arXiv"),
        ("10.21203/", "Research Square"),
        ("10.2139/ssrn", "SSRN"),
        ("10.31219/", "OSF Preprints"),
        ("10.31234/", "PsyArXiv"),
        ("10.26434/", "ChemRxiv"),
        ("10.20944/", "Preprints"),
        ("10.22541/", "Authorea"),
    ]
    .iter()
    .find(|(p, _)| d.starts_with(p))
    .map(|(_, n)| *n)
    .unwrap_or("")
}

/// Legal open-access PDF locations, best first: published versions, then accepted manuscripts,
/// then preprints. Sources: PMC open-access archive, Europe PMC, OpenAlex, arXiv, and the
/// proceedings sites of computer science (NeurIPS, PMLR, OpenReview, ACL Anthology, CVF).
///
/// A published paper (a DOI that isn't a preprint server's) never gets a preprint: the
/// preprint can differ from what was published, so it is better to have no PDF than that one.
/// Except a conference paper's arXiv copy, after every published one: in computer science the
/// arXiv version is the paper as given at the conference (often its camera-ready), and many
/// proceedings have no open PDF behind their DOI (NeurIPS's DOIs lead to Curran's shop).
pub fn pdf_candidates(m: &PaperMeta) -> Vec<PdfCandidate> {
    pdf_candidates_all(m)
}

/// The candidates for this version only. A published paper never gets a preprint. A preprint
/// never gets the published version (OpenAlex merges a bioRxiv preprint with the article it
/// became: its PMCID and journal PDFs are the article's): its own server's PDF, an arXiv PDF,
/// Europe PMC's copy of the preprint.
pub(crate) fn preprint_or_published(m: &PaperMeta, mut out: Vec<PdfCandidate>) -> Vec<PdfCandidate> {
    let published = !m.doi.is_empty() && !is_preprint_doi(&m.doi);
    if !published && is_preprint_doi(&m.doi) {
        out.retain(|c| c.version == "preprint" || c.label == "Europe PMC" || (c.label == "PubMed Central" && !m.pmcid.is_empty()));
        return out;
    }
    if published {
        let is_arxiv = |c: &PdfCandidate| c.url.to_lowercase().contains("arxiv.org/");
        // a conference paper's arXiv copy is kept, after the published ones (see `pdf_candidates`)
        let arxiv = (crate::worktype::kind(m) == crate::worktype::Kind::Conference)
            .then(|| out.iter().find(|c| is_arxiv(c)).cloned())
            .flatten()
            .map(|c| PdfCandidate { label: "arXiv".into(), version: "preprint".into(), ..c });
        // (Europe PMC sometimes lists a bioRxiv link as the article's full text: judge by the URL too)
        let preprint_host = |u: &str| {
            let u = u.to_lowercase();
            ["biorxiv.org", "medrxiv.org", "arxiv.org", "researchsquare.com", "ssrn.com", "osf.io", "chemrxiv.org", "preprints.org", "authorea.com"]
                .iter()
                .any(|h| u.contains(h))
        };
        out.retain(|c| c.version != "preprint" && !c.label.to_lowercase().contains("rxiv") && !preprint_host(&c.url));
        out.extend(arxiv);
    }
    out
}

fn pdf_candidates_all(m: &PaperMeta) -> Vec<PdfCandidate> {
    pdf_candidates_with(m, std::sync::Arc::new(|u: &str| get_text_within(u, Some(LOOKUP_LIMIT))))
}

/// What one of the sources said: the PMCID it knows, and PDF links.
#[derive(Default)]
struct Found {
    pmcid: String,
    /// The arXiv id OpenAlex knows for the work ("2203.15556").
    arxiv: String,
    /// The work's type as OpenAlex gives it ("conference-paper", for a paper typed without one).
    work_type: String,
    published: Vec<(String, String)>,
    accepted: Vec<(String, String)>,
    preprints: Vec<(String, String)>,
    /// Europe PMC says the article is free to read in PMC / Europe PMC (availabilityCode F or OA).
    free_in_pmc: bool,
    /// Pages where the paper is free to read, best first (address, site's name): for when no PDF
    /// downloads (see [`ReadableAt`]).
    readable: Vec<(String, String)>,
}

/// A lookup (a test's stand-in for the network).
pub(crate) type Get = std::sync::Arc<dyn Fn(&str) -> Result<String> + Send + Sync>;

/// The candidates, with `get` for every lookup. Europe PMC, OpenAlex and (with a PMCID known)
/// the PMC archive are asked at the same time; once one of Europe PMC and OpenAlex has answered,
/// the other gets 1.5 s more (both give the PMCID). One after the other, a slow source held up
/// the rest: Europe PMC alone, when it has bad minutes, took 30 s (the whole time limit).
pub(crate) fn pdf_candidates_with(m: &PaperMeta, get: Get) -> Vec<PdfCandidate> {
    pdf_sources_with(m, get).0
}

/// The candidates, and where the paper is free to read (for when none of them downloads).
pub(crate) fn pdf_sources_with(m: &PaperMeta, get: Get) -> (Vec<PdfCandidate>, Option<ReadableAt>) {
    use std::sync::mpsc::TryRecvError;
    use std::time::Instant;
    let ask = |f: fn(&PaperMeta, &dyn Fn(&str) -> Result<String>) -> Found| {
        let (m, g) = (m.clone(), get.clone());
        answer_later(move || f(&m, &*g))
    };
    let epmc_rx = (!m.doi.is_empty() || !m.pmcid.is_empty()).then(|| ask(europe_pmc_pdfs));
    // without a DOI (a conference paper often has none): OpenAlex by its title
    let by_title = m.doi.is_empty() && m.pmcid.is_empty() && m.arxiv.is_empty() && m.title.trim().chars().count() >= 10;
    let oa_rx = (!m.doi.is_empty() || by_title).then(|| ask(openalex_pdfs));
    let early = (!m.pmcid.is_empty()).then(|| {
        let (id, g) = (m.pmcid.clone(), get.clone());
        answer_later(move || pmc_archive_pdf(&id, &*g))
    });
    let t0 = Instant::now();
    let mut deadline = t0 + LOOKUP_LIMIT + Duration::from_millis(200);
    let (mut epmc, mut oa) = (None::<Found>, None::<Found>);
    let (mut epmc_done, mut oa_done) = (epmc_rx.is_none(), oa_rx.is_none());
    while !(epmc_done && oa_done) && Instant::now() < deadline {
        let mut answered = false;
        for (rx, slot, done) in [(&epmc_rx, &mut epmc, &mut epmc_done), (&oa_rx, &mut oa, &mut oa_done)] {
            if *done {
                continue;
            }
            match rx.as_ref().map(|r| r.try_recv()) {
                Some(Ok(f)) => {
                    *slot = Some(f);
                    *done = true;
                    answered = true;
                }
                Some(Err(TryRecvError::Empty)) => {}
                _ => *done = true,
            }
        }
        if answered {
            deadline = deadline.min(Instant::now() + GRACE);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let (epmc, oa) = (epmc.unwrap_or_default(), oa.unwrap_or_default());
    let pmc_pdf = match early {
        Some(rx) => rx.recv_timeout(LOOKUP_LIMIT.saturating_sub(t0.elapsed())).ok().flatten(),
        None => {
            // the PMCID from Europe PMC, else from OpenAlex (when Europe PMC didn't answer)
            let id = if !epmc.pmcid.is_empty() { &epmc.pmcid } else { &oa.pmcid };
            if id.is_empty() { None } else { pmc_archive_pdf(id, &*get) }
        }
    };
    let mut out: Vec<PdfCandidate> = vec![];
    let mut push = |url: String, label: &str, version: &str| {
        if !url.is_empty() && !out.iter().any(|c| c.url == url) {
            out.push(PdfCandidate { url, label: label.into(), version: version.into() });
        }
    };
    if let Some(u) = pmc_pdf {
        push(u, "PubMed Central", "published");
    }
    if let Some((u, l)) = proceedings_pdf(&m.url) {
        push(u, l, "published");
    }
    for (u, l) in epmc.published {
        push(u, &l, "published");
    }
    for (u, l) in oa.published {
        push(u, &l, "published");
    }
    let arxiv = if m.arxiv.is_empty() { &oa.arxiv } else { &m.arxiv };
    if !arxiv.is_empty() {
        push(format!("https://arxiv.org/pdf/{arxiv}"), "arXiv", "preprint");
    }
    for (u, l) in oa.accepted {
        push(u, &format!("{l} (accepted manuscript)"), "accepted");
    }
    for (u, l) in oa.preprints {
        push(u, &format!("{} (preprint)", crate::journal::server_name(&l)), "preprint");
    }
    let mut typed = m.clone();
    if crate::worktype::from_type(&typed.work_type).is_none() {
        typed.work_type = oa.work_type;
    }
    let pmcid = [&m.pmcid, &epmc.pmcid, &oa.pmcid].into_iter().find(|x| !x.is_empty()).cloned().unwrap_or_default();
    let mut readable = readable_at(&pmcid, epmc.free_in_pmc, &oa.readable, &epmc.readable);
    // a bioRxiv / medRxiv preprint: its own page (not the journal's version OpenAlex may list
    // first), unless it is free in PubMed Central; the server's PDFs, like its pages, open only
    // in a browser
    if is_biorxiv_doi(&m.doi) && readable.as_ref().map_or(true, |r| r.label != PMC) {
        readable = Some(ReadableAt::new(format!("https://doi.org/{}", m.doi.trim()), preprint_server(&m.doi)));
    }
    (preprint_or_published(&typed, out), readable)
}

/// A page where the paper is free to read, for when no PDF could be downloaded: some sites show
/// the paper to people but refuse apps its PDF (PubMed Central's PDFs sit behind a check that
/// only a browser passes; Europe PMC's answer apps with 403). The person opens it and saves the
/// PDF themselves.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct ReadableAt {
    /// e.g. https://pmc.ncbi.nlm.nih.gov/articles/PMC1937554/
    pub url: String,
    /// The site's name, e.g. "PubMed Central"
    pub label: String,
    /// The sentence the apps show: PubMed Central (and Europe PMC, which it stands for), bioRxiv
    /// and medRxiv are known to refuse apps their PDFs; for any other site only that Lunta
    /// couldn't download it.
    pub note: String,
}

impl ReadableAt {
    fn new(url: String, label: &str) -> Self {
        let note = if [PMC, "bioRxiv", "medRxiv"].contains(&label) {
            format!("Free to read on {label}, but {label} doesn’t let apps download its PDFs.")
        } else {
            format!("Free to read on {label}, but Lunta couldn’t download the PDF from there.")
        };
        ReadableAt { url, label: label.into(), note }
    }
}

const PMC: &str = "PubMed Central";

/// A page of PubMed Central or Europe PMC.
fn is_pmc_page(url: &str) -> bool {
    let u = url.to_lowercase();
    u.contains("ncbi.nlm.nih.gov/pmc/") || u.contains("pmc.ncbi.nlm.nih.gov/") || u.contains("europepmc.org/")
}

#[cfg(test)]
pub(crate) fn readable_at_page(url: &str, label: &str) -> ReadableAt {
    ReadableAt::new(url.into(), label)
}

fn pmc_page(pmcid: &str) -> String {
    format!("https://pmc.ncbi.nlm.nih.gov/articles/{pmcid}/")
}

/// Best first: PubMed Central (Europe PMC says it is free there, or OpenAlex's open copy is
/// there), OpenAlex's open locations, the journal (Europe PMC: free at the DOI), then a PMCID
/// alone (an article in PMC is free to read there, unless still under embargo).
fn readable_at(pmcid: &str, free_in_pmc: bool, openalex: &[(String, String)], epmc: &[(String, String)]) -> Option<ReadableAt> {
    let at = |url: String, label: &str| Some(ReadableAt::new(url, label));
    if free_in_pmc && !pmcid.is_empty() {
        return at(pmc_page(pmcid), PMC);
    }
    if let Some((u, l)) = openalex.first() {
        if is_pmc_page(u) {
            return at(if pmcid.is_empty() { u.clone() } else { pmc_page(pmcid) }, PMC);
        }
        return at(u.clone(), l);
    }
    if let Some((u, l)) = epmc.first() {
        return at(u.clone(), l);
    }
    if !pmcid.is_empty() {
        return at(pmc_page(pmcid), PMC);
    }
    None
}

/// The PDF of a paper on a proceedings site, from the address of its page there: NeurIPS
/// (".../hash/…-Abstract-Conference.html" → ".../file/…-Paper-Conference.pdf"), PMLR, OpenReview,
/// the ACL Anthology, the CVF's open access. With the site's name.
pub(crate) fn proceedings_pdf(url: &str) -> Option<(String, &'static str)> {
    static RES: OnceLock<[Regex; 5]> = OnceLock::new();
    let [neurips, pmlr, openreview, acl, cvf] = RES.get_or_init(|| {
        [
            Regex::new(r"^https?://(?:proceedings\.neurips\.cc|papers\.nips\.cc)(/.*)/hash/([0-9a-f]+)-Abstract((?:-[A-Za-z_]+)?)\.html$").unwrap(),
            Regex::new(r"^https?://proceedings\.mlr\.press/(v\d+)/([\w-]+)\.html$").unwrap(),
            Regex::new(r"^https?://openreview\.net/(?:forum|pdf)\?id=([\w-]+)").unwrap(),
            Regex::new(r"^https?://aclanthology\.org/(\d{4}\.[\w-]+\.\d+|[A-Z]\d{2}-\d{4})(?:\.pdf)?/?$").unwrap(),
            Regex::new(r"^https?://openaccess\.thecvf\.com/(.+)/html/(.+)\.html$").unwrap(),
        ]
    });
    let u = url.trim();
    if let Some(c) = neurips.captures(u) {
        return Some((format!("https://proceedings.neurips.cc{}/file/{}-Paper{}.pdf", &c[1], &c[2], &c[3]), "NeurIPS Proceedings"));
    }
    if let Some(c) = pmlr.captures(u) {
        return Some((format!("https://proceedings.mlr.press/{0}/{1}/{1}.pdf", &c[1], &c[2]), "PMLR"));
    }
    if let Some(c) = openreview.captures(u) {
        return Some((format!("https://openreview.net/pdf?id={}", &c[1]), "OpenReview"));
    }
    if let Some(c) = acl.captures(u) {
        return Some((format!("https://aclanthology.org/{}.pdf", &c[1]), "ACL Anthology"));
    }
    if let Some(c) = cvf.captures(u) {
        return Some((format!("https://openaccess.thecvf.com/{}/papers/{}.pdf", &c[1], &c[2]), "CVF Open Access"));
    }
    None
}

/// Europe PMC: the paper's PMCID and its open PDF links.
fn europe_pmc_pdfs(m: &PaperMeta, get: &dyn Fn(&str) -> Result<String>) -> Found {
    let mut f = Found { pmcid: m.pmcid.clone(), ..Default::default() };
    let q = if !m.pmcid.is_empty() { format!("PMCID:{}", m.pmcid) } else { format!("DOI:\"{}\"", m.doi) };
    let url = format!(
        "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query={}&resultType=core&format=json",
        enc(&q).replace('/', "%2F")
    );
    if let Ok(j) = get(&url).and_then(|t| json(&t)) {
        let r = &j["resultList"]["result"][0];
        if f.pmcid.is_empty() {
            f.pmcid = s(&r["pmcid"]);
        }
        for x in r["fullTextUrlList"]["fullTextUrl"].as_array().cloned().unwrap_or_default() {
            let open = matches!(s(&x["availabilityCode"]).as_str(), "OA" | "F");
            if open && s(&x["documentStyle"]) == "pdf" {
                f.published.push((s(&x["url"]), "Europe PMC".into()));
            }
            // free to read (also when the PDF won't download for an app): in PMC, or at the journal
            let u = s(&x["url"]);
            if open && (is_pmc_page(&u) || matches!(s(&x["site"]).as_str(), "Europe_PMC" | "PubMedCentral")) {
                f.free_in_pmc = true;
            } else if open && !u.is_empty() && matches!(s(&x["documentStyle"]).as_str(), "html" | "doi") {
                let site = if m.journal.trim().is_empty() { "the journal's site".to_string() } else { m.journal.trim().to_string() };
                f.readable.push((u, site));
            }
        }
    }
    f
}

/// OpenAlex: the work's PDF locations by version, and its PMCID.
fn openalex_pdfs(m: &PaperMeta, get: &dyn Fn(&str) -> Result<String>) -> Found {
    let mut f = Found::default();
    let j = if !m.doi.is_empty() {
        let Ok(j) = get(&format!("https://api.openalex.org/works/doi:{}", enc(&m.doi))).and_then(|t| json(&t)) else { return f };
        j
    } else {
        // by title: the work with the same title (and year, when both have one)
        let q = m.title.replace([',', ':', '|'], " ");
        let url = format!("https://api.openalex.org/works?filter=title.search:{}&per_page=5", enc(q.trim()).replace('/', "%2F"));
        let Ok(list) = get(&url).and_then(|t| json(&t)) else { return f };
        let year = m.year();
        let same = |w: &&Value| {
            let y = w["publication_year"].as_i64().map(|y| y.to_string()).unwrap_or_default();
            crate::checks::same_title(&s(&w["title"]), &m.title)
                && (year.is_empty() || y.is_empty() || year.parse::<i64>().ok().zip(y.parse::<i64>().ok()).is_some_and(|(a, b)| (a - b).abs() <= 1))
        };
        let Some(w) = list["results"].as_array().and_then(|r| r.iter().find(same)) else { return f };
        w.clone()
    };
    f.work_type = s(&j["type"]);
    // "https://arxiv.org/abs/2203.15556" → 2203.15556
    let ax = s(&j["ids"]["arxiv"]);
    if let Some(id) = ax.split("arxiv.org/abs/").nth(1) {
        f.arxiv = id.trim_end_matches('/').to_string();
    }
    // "https://www.ncbi.nlm.nih.gov/pmc/articles/7056644" → PMC7056644
    let pmc = s(&j["ids"]["pmcid"]);
    let digits: String = pmc.trim_end_matches('/').rsplit('/').next().unwrap_or("").trim_start_matches("PMC").to_string();
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        f.pmcid = format!("PMC{digits}");
    }
    // free to read: the best open location's page, then the other open ones (no PDF link needed)
    let best = j["best_oa_location"].clone();
    for l in std::iter::once(&best).chain(j["locations"].as_array().map(|a| a.iter()).into_iter().flatten()) {
        let page = s(&l["landing_page_url"]);
        if l["is_oa"].as_bool() == Some(true) && !page.is_empty() && !f.readable.iter().any(|r| r.0 == page) {
            let src = s(&l["source"]["display_name"]);
            let host = page.to_lowercase();
            let preprint = !matches!(s(&l["version"]).as_str(), "publishedVersion" | "acceptedVersion" | "")
                || ["biorxiv.org", "medrxiv.org", "arxiv.org", "researchsquare.com", "ssrn.com", "osf.io", "chemrxiv.org", "preprints.org", "authorea.com"]
                    .iter()
                    .any(|h| host.contains(h));
            if !preprint || is_preprint_doi(&m.doi) {
                f.readable.push((page, if src.is_empty() { "an open-access site".into() } else { src }));
            }
        }
    }
    for l in j["locations"].as_array().cloned().unwrap_or_default() {
        let mut u = s(&l["pdf_url"]);
        if u.is_empty() {
            // a proceedings page without its PDF's address
            match proceedings_pdf(&s(&l["landing_page_url"])) {
                Some((pdf, _)) => u = pdf,
                None => continue,
            }
        }
        let src = s(&l["source"]["display_name"]);
        let label = if src.is_empty() { "open-access copy".to_string() } else { src };
        match s(&l["version"]).as_str() {
            "publishedVersion" => f.published.push((u, label)),
            "acceptedVersion" => f.accepted.push((u, label)),
            _ => f.preprints.push((u, label)),
        }
    }
    f
}

/// The PDF in the PMC open-access archive on AWS (newest article version), if there is one.
fn pmc_archive_pdf(pmcid: &str, get: &dyn Fn(&str) -> Result<String>) -> Option<String> {
    let list = get(&format!("https://pmc-oa-opendata.s3.amazonaws.com/?list-type=2&prefix={pmcid}.&max-keys=200")).ok()?;
    let re = Regex::new(&format!(r"<Key>({pmcid}\.(\d+)/{pmcid}\.\d+\.pdf)</Key>")).ok()?;
    re.captures_iter(&list)
        .max_by_key(|c| c[2].parse::<u32>().unwrap_or(0))
        .map(|c| format!("https://pmc-oa-opendata.s3.amazonaws.com/{}", &c[1]))
}

/// Downloads a PDF; fails unless the response really is a PDF (publishers often return HTML).
pub fn download_pdf(url: &str) -> Result<Vec<u8>> {
    download_pdf_racing(url, &RaceSignal::default())
}

/// How a download in a race hears that another one won (`cancel`), and says that it is
/// receiving a PDF (`streaming`), so no other source needs to be started next to it.
#[derive(Default)]
pub struct RaceSignal {
    pub cancel: std::sync::atomic::AtomicBool,
    pub streaming: std::sync::atomic::AtomicBool,
}

fn download_pdf_racing(url: &str, sig: &RaceSignal) -> Result<Vec<u8>> {
    use std::io::Read;
    use std::sync::atomic::Ordering::Relaxed;
    // a big PDF on a slow phone connection may take minutes: no 30 s limit for the whole
    // download, but a server that sends nothing for 20 s is given up on
    let mut r = agent()
        .get(url)
        .header("User-Agent", UA)
        .header("Accept", "application/pdf,*/*;q=0.8")
        .config()
        .timeout_global(Some(Duration::from_secs(600)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(Duration::from_secs(20)))
        .build()
        .call()
        .map_err(|e| CoreError::Network(e.to_string()))?;
    let mut reader = r.body_mut().with_config().limit(200 * 1024 * 1024).reader();
    let mut data = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let not_pdf = || CoreError::Network("not a PDF (the site may require a login)".into());
    loop {
        if sig.cancel.load(Relaxed) {
            return Err(CoreError::Network("another source was faster".into()));
        }
        let n = reader.read(&mut buf).map_err(|e| CoreError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        let before = data.len();
        data.extend_from_slice(&buf[..n]);
        // a web page instead of the PDF (a login, a landing page): given up on at its first bytes
        if before < 4 && data.len() >= 4 {
            if !data.starts_with(b"%PDF") {
                return Err(not_pdf());
            }
            sig.streaming.store(true, Relaxed);
        }
    }
    as_pdf(data)
}

/// The bytes when they are a PDF; a web page instead (a login, a landing page, a browser check)
/// is an error.
pub(crate) fn as_pdf(data: Vec<u8>) -> Result<Vec<u8>> {
    if !data.starts_with(b"%PDF") {
        return Err(CoreError::Network("not a PDF (the site may require a login)".into()));
    }
    Ok(data)
}

/// How long a source has to start sending its PDF before the next one is tried next to it.
const RACE_STAGGER: Duration = Duration::from_millis(2500);

/// The first candidate that downloads as a real PDF, best first.
///
/// Candidates of one version (published, then accepted, then preprint: the order they come in)
/// race: the best starts, and the next is started next to it when the one before fails or hasn't
/// started sending a PDF after 2.5 s (a server that doesn't answer, a landing page that is slow);
/// the first real PDF wins and the others are stopped. A version is only tried when no candidate
/// of a better one gave a PDF. One after the other, each with a 30 s limit, a dead link cost 30 s
/// before the next was tried, and a big PDF on a slow connection was given up after 30 s.
pub fn find_first_pdf(cands: &[PdfCandidate]) -> Option<(PdfCandidate, Vec<u8>)> {
    race_pdfs(cands, RACE_STAGGER, std::sync::Arc::new(|c: &PdfCandidate, sig: &RaceSignal| download_pdf_racing(&c.url, sig)))
}

/// A download in a race: the candidate and the signal it watches.
pub(crate) type RaceFetch = std::sync::Arc<dyn Fn(&PdfCandidate, &RaceSignal) -> Result<Vec<u8>> + Send + Sync>;

pub(crate) fn race_pdfs(cands: &[PdfCandidate], stagger: Duration, fetch: RaceFetch) -> Option<(PdfCandidate, Vec<u8>)> {
    let mut i = 0;
    while i < cands.len() {
        let j = (i..cands.len()).find(|&k| cands[k].version != cands[i].version).unwrap_or(cands.len());
        if let Some(won) = race_group(&cands[i..j], stagger, &fetch) {
            return Some(won);
        }
        i = j;
    }
    None
}

fn race_group(group: &[PdfCandidate], stagger: Duration, fetch: &RaceFetch) -> Option<(PdfCandidate, Vec<u8>)> {
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::{mpsc, Arc};
    let (tx, rx) = mpsc::channel::<(usize, Result<Vec<u8>>)>();
    let mut signals: Vec<Arc<RaceSignal>> = vec![];
    let start = |k: usize, signals: &mut Vec<Arc<RaceSignal>>| {
        let sig = Arc::new(RaceSignal::default());
        signals.push(sig.clone());
        let (tx, c, f) = (tx.clone(), group[k].clone(), fetch.clone());
        // (not scoped: a loser stuck connecting mustn't hold up the winner; it stops on its own)
        std::thread::spawn(move || {
            let r = f(&c, &sig);
            let _ = tx.send((k, r));
        });
    };
    start(0, &mut signals);
    let mut failed = 0;
    loop {
        match rx.recv_timeout(stagger) {
            Ok((k, Ok(data))) => {
                for (n, s) in signals.iter().enumerate() {
                    if n != k {
                        s.cancel.store(true, Relaxed);
                    }
                }
                return Some((group[k].clone(), data));
            }
            Ok((_, Err(_))) => {
                failed += 1;
                if signals.len() < group.len() {
                    start(signals.len(), &mut signals);
                } else if failed == signals.len() {
                    return None;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // no source is sending a PDF yet: the next one too
                if signals.len() < group.len() && !signals.iter().any(|s| s.streaming.load(Relaxed)) {
                    start(signals.len(), &mut signals);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// The paper's open-access PDF: its candidates, then the first that downloads.
pub fn find_pdf_for(m: &PaperMeta) -> Option<(PdfCandidate, Vec<u8>)> {
    find_first_pdf(&pdf_candidates(m))
}

/// What looking for a paper's PDF found: the PDF, or else where it is free to read.
pub struct PdfSearch {
    pub pdf: Option<(PdfCandidate, Vec<u8>)>,
    /// Only without a PDF.
    pub readable: Option<ReadableAt>,
}

/// The paper's open-access PDF, or (none downloads) a page where it is free to read.
pub fn search_pdf(m: &PaperMeta) -> PdfSearch {
    search_pdf_with(
        m,
        std::sync::Arc::new(|u: &str| get_text_within(u, Some(LOOKUP_LIMIT))),
        RACE_STAGGER,
        std::sync::Arc::new(|c: &PdfCandidate, sig: &RaceSignal| download_pdf_racing(&c.url, sig)),
    )
}

/// `search_pdf` with `get` for the lookups and `fetch` for the downloads (a test's network).
pub(crate) fn search_pdf_with(m: &PaperMeta, get: Get, stagger: Duration, fetch: RaceFetch) -> PdfSearch {
    let (cands, readable) = pdf_sources_with(m, get);
    match race_pdfs(&cands, stagger, fetch) {
        Some(found) => PdfSearch { pdf: Some(found), readable: None },
        None => PdfSearch { pdf: None, readable },
    }
}

/// What Find PDF did: the source of the PDF attached, or else where the paper is free to read.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct FindPdfOutcome {
    /// Where the attached PDF came from (e.g. "PubMed Central"); None when none was found.
    pub source: Option<String>,
    /// Without a PDF: a page where the paper is free to read but whose site doesn't let apps
    /// download the PDF (PubMed Central). The person opens it and adds the PDF themselves.
    pub readable_at: Option<ReadableAt>,
}

impl Library {
    /// `find_pdf_or_page` with `search` doing the looking (a test's network).
    pub(crate) fn find_pdf_outcome(&self, id: String, search: impl FnOnce(&PaperMeta) -> PdfSearch) -> Result<FindPdfOutcome> {
        let p = self.paper(id.clone()).ok_or(CoreError::NotFound(id.clone()))?;
        if p.no_lookups {
            return Err(crate::no_lookups_error());
        }
        if self.file_status(id.clone(), FileKind::Pdf) != FileStatus::Missing {
            return Err(CoreError::Invalid("the paper already has a PDF (use Replace PDF to change it)".into()));
        }
        let found = search(&p.meta);
        if let Some((c, data)) = found.pdf {
            self.attach_file(id, FileKind::Pdf, data)?;
            return Ok(FindPdfOutcome { source: Some(c.label), readable_at: None });
        }
        Ok(FindPdfOutcome { source: None, readable_at: found.readable })
    }
}

#[uniffi::export]
impl Library {
    /// Find PDF, saying where the paper is free to read when no PDF can be downloaded: as
    /// `find_pdf` (attaches the PDF found; errors if the paper already has one), and without a
    /// PDF the page to open (e.g. PubMed Central's, which doesn't let apps download its PDFs).
    pub fn find_pdf_or_page(&self, id: String) -> Result<FindPdfOutcome> {
        self.find_pdf_outcome(id, search_pdf)
    }
}

// ---------------------------------------------------------------- discovering new papers

/// A paper found outside the library (OpenAlex).
#[derive(uniffi::Record, Clone, Debug)]
pub struct DiscoverHit {
    pub meta: PaperMeta,
    pub cited_by: u32,
    pub open_access: bool,
    /// Id of the paper if it is already in the library (filled in by `Library::discover`).
    pub in_library: Option<String>,
}

/// Searches OpenAlex (≈250M works) by relevance.
pub fn discover(query: &str, limit: u32) -> Result<Vec<DiscoverHit>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let url = format!(
        "https://api.openalex.org/works?search={}&per_page={}&select=title,authorships,publication_date,primary_location,doi,ids,cited_by_count,open_access,abstract_inverted_index,biblio,type,type_crossref",
        enc(q).replace('/', "%2F"),
        limit.clamp(1, 50)
    );
    works(&url)
}

pub(crate) const WORK_FIELDS: &str = "title,authorships,publication_date,primary_location,doi,ids,cited_by_count,open_access,abstract_inverted_index,biblio,type,type_crossref";

/// What a watch follows.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchKind {
    /// Words, as in Discover.
    Topic,
    /// An author: an ORCID iD or OpenAlex author id (exact), or a name (the best match).
    Author,
    /// Papers citing the work with this DOI.
    Citing,
    /// New papers in a journal, by its name ("Nature Neuroscience") or ISSN.
    Journal,
}

/// Papers published on or after `since` (YYYY-MM-DD) for a watch, newest first.
pub fn watch_new(kind: WatchKind, value: &str, since: &str, limit: u32) -> Result<Vec<DiscoverHit>> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(vec![]);
    }
    let per = limit.clamp(1, 50);
    let date = format!("from_publication_date:{}", since.trim());
    let url = match kind {
        WatchKind::Topic => format!(
            // keep relevance order (sorting a search by date surfaces loose matches); callers sort
            "https://api.openalex.org/works?search={}&filter={}&per_page={}&select={}",
            enc(v).replace('/', "%2F"), date, per, WORK_FIELDS
        ),
        WatchKind::Author => {
            let filter = match author_ref(v) {
                AuthorRef::Orcid(o) => format!("authorships.author.orcid:{o}"),
                AuthorRef::OpenAlex(id) => format!("authorships.author.id:{id}"),
                AuthorRef::Name(_) => String::new(),
            };
            if !filter.is_empty() {
                return works(&format!(
                    "https://api.openalex.org/works?filter={},{}&sort=publication_date:desc&per_page={}&select={}",
                    filter, date, per, WORK_FIELDS
                ));
            }
            let id = resolved("author", v, || {
                let a = get_json(&format!("https://api.openalex.org/authors?search={}&per_page=1&select=id", enc(v)))?;
                Ok(s(&a["results"][0]["id"]).rsplit('/').next().unwrap_or("").to_string())
            })?;
            if id.is_empty() {
                return Ok(vec![]);
            }
            format!(
                "https://api.openalex.org/works?filter=author.id:{},{}&sort=publication_date:desc&per_page={}&select={}",
                id, date, per, WORK_FIELDS
            )
        }
        WatchKind::Citing => {
            let doi = v.trim_start_matches("https://doi.org/").trim_start_matches("doi:");
            let w = get_json(&format!("https://api.openalex.org/works/doi:{}?select=id", doi))?;
            let id = s(&w["id"]).rsplit('/').next().unwrap_or("").to_string();
            if id.is_empty() {
                return Ok(vec![]);
            }
            format!(
                "https://api.openalex.org/works?filter=cites:{},{}&sort=publication_date:desc&per_page={}&select={}",
                id, date, per, WORK_FIELDS
            )
        }
        WatchKind::Journal => {
            let id = journal_id(v)?;
            if id.is_empty() {
                return Ok(vec![]);
            }
            format!(
                "https://api.openalex.org/works?filter=primary_location.source.id:{},type:article|review,{}&sort=publication_date:desc&per_page={}&select={}",
                id, date, per, WORK_FIELDS
            )
        }
    };
    works(&url)
}

/// The OpenAlex id of a journal ("S…"), from an ISSN or its name; the exact name wins over a
/// closer search match ("Nature" is Nature, not Nature Communications). Empty if none.
/// Names resolved to OpenAlex ids in this run of the app (a search costs ten list requests of
/// OpenAlex's daily allowance; New for You looks the same journals and authors up every day).
fn resolved(kind: &str, v: &str, look: impl FnOnce() -> Result<String>) -> Result<String> {
    static CACHE: OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let k = format!("{kind}:{}", v.trim().to_lowercase());
    if let Some(id) = cache.lock().unwrap().get(&k) {
        return Ok(id.clone());
    }
    let id = look()?;
    if !id.is_empty() {
        cache.lock().unwrap().insert(k, id.clone());
    }
    Ok(id)
}

fn journal_id(v: &str) -> Result<String> {
    resolved("journal", v, || journal_id_uncached(v))
}

fn journal_id_uncached(v: &str) -> Result<String> {
    let issn = v.len() == 9 && v.as_bytes()[4] == b'-';
    let url = if issn {
        format!("https://api.openalex.org/sources/issn:{}?select=id", enc(v))
    } else {
        format!("https://api.openalex.org/sources?search={}&filter=type:journal&per_page=10&select=id,display_name,works_count", enc(v))
    };
    let j = get_json(&url)?;
    let id = if issn {
        s(&j["id"])
    } else {
        let list = j["results"].as_array().cloned().unwrap_or_default();
        let exact = list.iter().find(|x| s(&x["display_name"]).eq_ignore_ascii_case(v.trim()));
        exact.or(list.first()).map(|x| s(&x["id"])).unwrap_or_default()
    };
    Ok(id.rsplit('/').next().unwrap_or("").to_string())
}

/// The journal's name as OpenAlex has it ("nature neuro" → "Nature Neuroscience"), to show and
/// store when following it. None if no journal matches.
pub fn journal_name(query: &str) -> Result<Option<String>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(None);
    }
    let j = get_json(&format!("https://api.openalex.org/sources?search={}&filter=type:journal&per_page=10&select=display_name", enc(q)))?;
    let list: Vec<String> = j["results"].as_array().cloned().unwrap_or_default().iter().map(|x| s(&x["display_name"])).collect();
    Ok(list.iter().find(|n| n.eq_ignore_ascii_case(q)).or(list.first()).cloned())
}

/// Parses an OpenAlex /works list.
/// An author as OpenAlex knows them, and their papers (newest first): `author_works`.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct AuthorWorks {
    /// The name OpenAlex gives (may differ from the paper's spelling).
    pub name: String,
    /// OpenAlex author id ("A5023888391"), "" when none was found.
    pub openalex: String,
    /// ORCID iD ("0000-0002-…"), or "".
    pub orcid: String,
    /// Where they were last ("Karolinska Institutet"), or "".
    pub institution: String,
    pub works_count: u32,
    /// Whether they were found through this paper's own author list (rather than by name alone).
    pub through_paper: bool,
    pub hits: Vec<DiscoverHit>,
}

/// Letters only, lower case, accents off: "Jonas Ödman" and "jonas odman" match.
pub(crate) fn name_key(s: &str) -> String {
    let d = crate::export::ascii_fold(s);
    d.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect::<Vec<_>>().join(" ")
}

/// Whether two spellings of a name are the same person's: equal, or the same surname and first initial
/// ("F. Karlsson" and "Filip Karlsson").
pub(crate) fn same_person_name(a: &str, b: &str) -> bool {
    let (a, b) = (name_key(a), name_key(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let (wa, wb): (Vec<&str>, Vec<&str>) = (a.split(' ').collect(), b.split(' ').collect());
    wa.last() == wb.last() && wa.len() > 1 && wb.len() > 1 && wa[0].chars().next() == wb[0].chars().next()
}

/// The author `name` and their papers on OpenAlex. With `doi` (the paper the name was read in), the
/// person is the one OpenAlex lists among that paper's authors, so a common name finds the right
/// person; without it, or when the paper isn't on OpenAlex, the best match for the name.
pub fn author_works(name: &str, doi: &str, limit: u32) -> Result<AuthorWorks> {
    let name = name.trim();
    let mut out = AuthorWorks { name: name.to_string(), ..Default::default() };
    if name.is_empty() {
        return Ok(out);
    }
    let doi = doi.trim().trim_start_matches("https://doi.org/").trim_start_matches("doi:");
    if !doi.is_empty() {
        if let Ok(w) = get_json(&format!("https://api.openalex.org/works/doi:{}?select=authorships", enc(doi))) {
            let found = w["authorships"].as_array().into_iter().flatten().find(|a| {
                let shown = s(&a["author"]["display_name"]);
                let raw = s(&a["raw_author_name"]);
                same_person_name(&shown, name) || same_person_name(&raw, name)
            });
            if let Some(a) = found {
                out.openalex = s(&a["author"]["id"]).rsplit('/').next().unwrap_or("").to_string();
                out.through_paper = !out.openalex.is_empty();
            }
        }
    }
    if out.openalex.is_empty() {
        let a = get_json(&format!("https://api.openalex.org/authors?search={}&per_page=1&select=id", enc(name)))?;
        out.openalex = s(&a["results"][0]["id"]).rsplit('/').next().unwrap_or("").to_string();
    }
    if out.openalex.is_empty() {
        return Ok(out);
    }
    let a = get_json(&format!(
        "https://api.openalex.org/authors/{}?select=display_name,orcid,works_count,last_known_institutions",
        out.openalex
    ))?;
    let shown = s(&a["display_name"]);
    if !shown.is_empty() {
        out.name = shown;
    }
    out.orcid = s(&a["orcid"]).rsplit('/').next().unwrap_or("").to_string();
    out.works_count = a["works_count"].as_u64().unwrap_or(0) as u32;
    out.institution = s(&a["last_known_institutions"][0]["display_name"]);
    out.hits = works(&format!(
        "https://api.openalex.org/works?filter=author.id:{}&sort=publication_date:desc&per_page={}&select={}",
        out.openalex,
        limit.clamp(1, 50),
        WORK_FIELDS
    ))?;
    Ok(out)
}

fn works(url: &str) -> Result<Vec<DiscoverHit>> {
    Ok(parse_works(&get_json(url)?))
}

pub(crate) fn parse_works(j: &Value) -> Vec<DiscoverHit> {
    let mut out = vec![];
    for w in j["results"].as_array().cloned().unwrap_or_default() {
        let doi = s(&w["doi"]).trim_start_matches("https://doi.org/").to_string();
        let pmid = s(&w["ids"]["pmid"]).rsplit('/').next().unwrap_or("").to_string();
        let pmcid = s(&w["ids"]["pmcid"]).rsplit('/').next().unwrap_or("").to_string();
        let authors = w["authorships"]
            .as_array()
            .map(|a| a.iter().map(|x| s(&x["author"]["display_name"])).filter(|n| !n.is_empty()).collect())
            .unwrap_or_default();
        let b = &w["biblio"];
        let pages = match (s(&b["first_page"]), s(&b["last_page"])) {
            (f, l) if !f.is_empty() && !l.is_empty() && f != l => format!("{f}-{l}"),
            (f, _) => f,
        };
        // OpenAlex's own types lump conference papers in with articles; type_crossref doesn't
        let work_type = match s(&w["type_crossref"]) {
            t if !t.is_empty() => t,
            _ => match s(&w["type"]).as_str() {
                "preprint" => "posted-content".to_string(),
                "conference-paper" => "proceedings-article".to_string(),
                "article" => String::new(),
                t => t.to_string(),
            },
        };
        let mut meta = PaperMeta {
            title: strip_tags(&s(&w["title"])),
            authors,
            work_type,
            date: s(&w["publication_date"]),
            // (a preprint server without OpenAlex's host: "bioRxiv", not "bioRxiv (Cold Spring Harbor Laboratory)")
            journal: crate::journal::server_name(&s(&w["primary_location"]["source"]["display_name"])),
            volume: s(&b["volume"]),
            issue: s(&b["issue"]),
            pages,
            doi,
            pmid,
            pmcid: if pmcid.to_uppercase().starts_with("PMC") { pmcid.to_uppercase() } else { String::new() },
            url: s(&w["primary_location"]["landing_page_url"]),
            abstract_text: inverted_abstract(&w["abstract_inverted_index"]),
            ..Default::default()
        };
        if meta.title.is_empty() {
            continue;
        }
        crate::worktype::tidy(&mut meta);
        out.push(DiscoverHit {
            meta,
            cited_by: w["cited_by_count"].as_u64().unwrap_or(0) as u32,
            open_access: w["open_access"]["is_oa"].as_bool().unwrap_or(false),
            in_library: None,
        });
    }
    out
}

/// OpenAlex stores abstracts as {word: [positions]}.
pub(crate) fn inverted_abstract(v: &Value) -> String {
    let Some(map) = v.as_object() else { return String::new() };
    let mut words: Vec<(u64, &str)> = vec![];
    for (w, pos) in map {
        for p in pos.as_array().into_iter().flatten() {
            if let Some(i) = p.as_u64() {
                words.push((i, w.as_str()));
            }
        }
    }
    words.sort_by_key(|x| x.0);
    words.into_iter().map(|x| x.1).collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------- ORCID (through OpenAlex)

/// "0000-0002-1825-0097" from an ORCID iD as typed or pasted ("https://orcid.org/…", "orcid:…",
/// without dashes, a lowercase x); None unless it has 16 characters and a valid check digit
/// (ISO 7064 11,2).
pub fn normalize_orcid(s: &str) -> Option<String> {
    let mut t = s.trim();
    for p in ["https://orcid.org/", "http://orcid.org/", "orcid.org/", "orcid:", "ORCID:"] {
        if t.len() >= p.len() && t[..p.len()].eq_ignore_ascii_case(p) {
            t = t[p.len()..].trim();
        }
    }
    let chars: Vec<char> = t.chars().filter(|c| *c != '-' && *c != ' ').map(|c| c.to_ascii_uppercase()).collect();
    if chars.len() != 16 || !chars[..15].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut total = 0u32;
    for c in &chars[..15] {
        total = (total + c.to_digit(10)?) * 2;
    }
    let check = (12 - total % 11) % 11;
    let expected = if check == 10 { 'X' } else { char::from_digit(check, 10)? };
    if chars[15] != expected {
        return None;
    }
    let d: String = chars.into_iter().collect();
    Some(format!("{}-{}-{}-{}", &d[0..4], &d[4..8], &d[8..12], &d[12..16]))
}

/// Who an author watch follows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AuthorRef {
    Orcid(String),
    /// "A5023888391"
    OpenAlex(String),
    Name(String),
}

/// An ORCID iD or an OpenAlex author id ("A123…", "https://openalex.org/A123…") follows that
/// author exactly; anything else is a name to search for.
pub(crate) fn author_ref(v: &str) -> AuthorRef {
    let v = v.trim();
    if let Some(o) = normalize_orcid(v) {
        return AuthorRef::Orcid(o);
    }
    let tail = v.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let bare = v.len() == tail.len();
    let from_openalex = v.to_lowercase().contains("openalex.org/");
    if (bare || from_openalex) && tail.len() >= 4 && tail[..1].eq_ignore_ascii_case("a") && tail[1..].chars().all(|c| c.is_ascii_digit()) {
        return AuthorRef::OpenAlex(format!("A{}", &tail[1..]));
    }
    AuthorRef::Name(v.to_string())
}

/// Someone the researcher publishes with.
#[derive(uniffi::Record, Clone, Debug)]
pub struct Coauthor {
    pub name: String,
    /// OpenAlex author id ("A…").
    pub openalex_id: String,
    /// "0000-…", or "" when OpenAlex has none.
    pub orcid: String,
    /// Papers written together (among the researcher's recent ones).
    pub shared: u32,
}

/// A researcher's own work, found by their ORCID iD on OpenAlex.
#[derive(uniffi::Record, Clone, Debug)]
pub struct OrcidProfile {
    pub orcid: String,
    pub name: String,
    /// OpenAlex author id ("A…").
    pub openalex_id: String,
    pub works_count: u32,
    pub cited_by_count: u32,
    /// Their latest papers, newest first (up to 50).
    pub works: Vec<DiscoverHit>,
    /// Their most cited papers, most cited first (up to 15).
    pub most_cited: Vec<DiscoverHit>,
    /// The people they publish with most often (up to 12).
    pub coauthors: Vec<Coauthor>,
}

/// Papers and the like (no datasets, errata, peer reviews or paratext).
const OWN_TYPES: &str = "type:article|review|preprint|letter|book-chapter|editorial";

fn short_id(v: &Value) -> String {
    s(v).trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// The researcher with this ORCID iD on OpenAlex: name, recent and most cited papers, co-authors.
pub fn orcid_profile(orcid: &str) -> Result<OrcidProfile> {
    let o = normalize_orcid(orcid).ok_or_else(|| CoreError::Invalid(format!("“{}” is not an ORCID iD", orcid.trim())))?;
    let a = match get_json(&format!(
        "https://api.openalex.org/authors/orcid:{o}?select=id,display_name,works_count,cited_by_count"
    )) {
        Ok(a) => a,
        Err(CoreError::Network(e)) if e.contains("404") => {
            return Err(CoreError::NotFound(format!("no author with ORCID iD {o} on OpenAlex")))
        }
        Err(e) => return Err(e),
    };
    let id = short_id(&a["id"]);
    if id.is_empty() {
        return Err(CoreError::NotFound(format!("no author with ORCID iD {o} on OpenAlex")));
    }
    let recent = get_json(&format!(
        "https://api.openalex.org/works?filter=authorships.author.id:{id},{OWN_TYPES}&sort=publication_date:desc&per_page=100&select={WORK_FIELDS}"
    ))?;
    let cited = get_json(&format!(
        "https://api.openalex.org/works?filter=authorships.author.id:{id},{OWN_TYPES}&sort=cited_by_count:desc&per_page=15&select={WORK_FIELDS}"
    ))?;
    let mut works = parse_works(&recent);
    works.truncate(50);
    Ok(OrcidProfile {
        orcid: o.clone(),
        name: s(&a["display_name"]),
        openalex_id: id.clone(),
        works_count: a["works_count"].as_u64().unwrap_or(0) as u32,
        cited_by_count: a["cited_by_count"].as_u64().unwrap_or(0) as u32,
        works,
        most_cited: parse_works(&cited),
        coauthors: coauthors(&recent, &id, &o, 12),
    })
}

/// The people on most of these works (an OpenAlex /works list), leaving out the researcher and
/// big consortium papers (over 30 authors), most shared papers first.
pub(crate) fn coauthors(works: &Value, me: &str, my_orcid: &str, limit: usize) -> Vec<Coauthor> {
    let mut by_id: std::collections::HashMap<String, Coauthor> = Default::default();
    let mut order: Vec<String> = vec![];
    for w in works["results"].as_array().into_iter().flatten() {
        let list = w["authorships"].as_array().cloned().unwrap_or_default();
        if list.len() > 30 {
            continue;
        }
        let mut seen = std::collections::HashSet::new();
        for x in list {
            let id = short_id(&x["author"]["id"]);
            let orcid = normalize_orcid(&s(&x["author"]["orcid"])).unwrap_or_default();
            let name = s(&x["author"]["display_name"]);
            if id.is_empty() || name.is_empty() || id == me || (!orcid.is_empty() && orcid == my_orcid) || !seen.insert(id.clone()) {
                continue;
            }
            let e = by_id.entry(id.clone()).or_insert_with(|| {
                order.push(id.clone());
                Coauthor { name, openalex_id: id.clone(), orcid: String::new(), shared: 0 }
            });
            e.shared += 1;
            if e.orcid.is_empty() {
                e.orcid = orcid;
            }
        }
    }
    let mut out: Vec<Coauthor> = order.into_iter().filter_map(|id| by_id.remove(&id)).collect();
    // most shared first; among equals, the most recent collaborators (the list is newest first)
    out.sort_by(|a, b| b.shared.cmp(&a.shared));
    out.truncate(limit);
    out
}

/// Papers citing the work with this DOI published since `since`, leaving out those by the author
/// with this OpenAlex id (self-citations) when one is given.
pub fn citing_new(doi: &str, exclude_author: &str, since: &str, limit: u32) -> Result<Vec<DiscoverHit>> {
    let doi = doi.trim().trim_start_matches("https://doi.org/").trim_start_matches("doi:");
    if doi.is_empty() {
        return Ok(vec![]);
    }
    let w = get_json(&format!("https://api.openalex.org/works/doi:{}?select=id", doi))?;
    let id = short_id(&w["id"]);
    if id.is_empty() {
        return Ok(vec![]);
    }
    let not_by = match author_ref(exclude_author) {
        AuthorRef::OpenAlex(a) => format!(",authorships.author.id:!{a}"),
        AuthorRef::Orcid(o) => format!(",authorships.author.orcid:!{o}"),
        AuthorRef::Name(_) => String::new(),
    };
    works(&format!(
        "https://api.openalex.org/works?filter=cites:{id}{not_by},from_publication_date:{}&sort=publication_date:desc&per_page={}&select={WORK_FIELDS}",
        since.trim(),
        limit.clamp(1, 50)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossref_record_requests_have_no_contact_email() {
        assert_eq!(crossref_url("10.1000/example"), "https://api.crossref.org/works/10.1000/example");
        assert!(!UA.contains('@') && !UA.contains("mailto"));
        assert!(!crate::checks::net::USER_AGENT.contains('@'));
        struct Search;
        impl crate::checks::net::Net for Search {
            fn get(&self, url: &str) -> Result<Option<String>> {
                assert!(url.starts_with("https://api.crossref.org/works?query.bibliographic="));
                assert!(!url.contains("mailto") && !url.contains('@') && !url.contains("%40"));
                Ok(None)
            }
        }
        assert!(crate::checks::refcheck::crossref_search(&Search, "A title Author 2020").unwrap().is_empty());
    }

    #[test]
    fn author_names_match_across_spellings() {
        assert!(same_person_name("Jonas Ödman", "jonas odman"));
        assert!(same_person_name("F. Karlsson", "Filip Karlsson"));
        assert!(same_person_name("Hanna van Ooijen", "Hanna van Ooijen"));
        assert!(!same_person_name("Max Karlsson", "Filip Karlsson"));
        assert!(!same_person_name("Karlsson", "Filip Karlsson"));
        assert!(!same_person_name("", "Filip Karlsson"));
    }


    fn fixture(name: &str) -> Value {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata/metadata").join(name);
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    /// bioRxiv's own record (for when Crossref can't be asked), from a recorded answer.
    #[test]
    fn biorxiv_details() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/convert/testdata/biorxiv-661135-details.json");
        let j: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
        let m = biorxiv_item(&j).unwrap();
        assert_eq!(m.title, "Predicting cellular responses to perturbation across diverse contexts with STATE");
        assert_eq!((m.authors.len(), m.authors[0].as_str()), (27, "A. K. Adduri"));
        assert_eq!(m.date, "2025-06-27", "first posted");
        assert_eq!((m.doi.as_str(), m.journal.as_str(), m.work_type.as_str()), ("10.1101/2025.06.26.661135", "bioRxiv", "posted-content"));
        assert_eq!(m.license, "http://creativecommons.org/licenses/by/4.0/");
        assert!(m.abstract_text.contains("we introduce STATE, a transformer"));
        assert!(biorxiv_item(&serde_json::json!({"collection": []})).is_none());
        assert!(is_biorxiv_doi("10.1101/657197") && is_biorxiv_doi("10.64898/2026.03.10.710790") && !is_biorxiv_doi("10.1101/gr.275224.120"));
    }

    #[test]
    fn dois_as_pasted_and_in_links() {
        let doi = |s: &str| doi_in(s).unwrap_or_default();
        // a bioRxiv or medRxiv link names a version, and a page of it: the DOI is the same for all
        assert_eq!(doi("https://www.biorxiv.org/content/10.1101/2021.06.04.447052v1.full"), "10.1101/2021.06.04.447052");
        assert_eq!(doi("https://www.medrxiv.org/content/10.1101/2020.04.14.20062463v2.full-text"), "10.1101/2020.04.14.20062463");
        assert_eq!(doi("https://www.biorxiv.org/content/10.64898/2026.03.10.710790v1.supplementary-material"), "10.64898/2026.03.10.710790");
        assert_eq!(doi("10.1101/2021.06.04.447052v2"), "10.1101/2021.06.04.447052");
        assert_eq!(doi("https://www.biorxiv.org/content/biorxiv/early/2021/06/07/2021.06.04.447052.full.pdf"), "");
        // (Cold Spring Harbor's journals share the prefix: their DOIs stay)
        assert_eq!(doi("10.1101/gr.275224.120"), "10.1101/gr.275224.120");
        // a link's other parameters, a publisher's page of the article
        assert_eq!(doi("https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0185809&type=printable"), "10.1371/journal.pone.0185809");
        assert_eq!(doi("https://onlinelibrary.wiley.com/doi/epdf/10.1002/anie.201915678"), "10.1002/anie.201915678");
        assert_eq!(doi("https://onlinelibrary.wiley.com/doi/10.1002/anie.201915678/full/html"), "10.1002/anie.201915678");
        assert_eq!(doi("https://pubs.acs.org/doi/suppl/10.1021/acs.jmedchem.0c01234/suppl_file/jm0c01234_si_001.pdf"), "10.1021/acs.jmedchem.0c01234");
        assert_eq!(doi("https://x.org/doi/10.1000%2Fabc/full"), "10.1000/abc");
        // around it: "doi:", brackets, a full stop
        assert_eq!(doi("(doi:10.1038/nature12373)."), "10.1038/nature12373");
        assert_eq!(doi("10.1016/s0889-8553(21)00092-3"), "10.1016/s0889-8553(21)00092-3");
        assert_eq!(doi("bioRxiv preprint doi: https://doi.org/10.1101/2021.06.04.447052doi: https://doi.org/"), "10.1101/2021.06.04.447052");
        // an old Wiley DOI with its "<…::…>"
        assert_eq!(doi("10.1002/1097-0061(20000630)17:2<146::AID-YEA24>3.0.CO;2-A"), "10.1002/1097-0061(20000630)17:2<146::AID-YEA24>3.0.CO;2-A");
        assert_eq!(doi("<a href=\"https://doi.org/10.1038/x1\">10.1038/x1</a>"), "10.1038/x1");
        // the same paper, however it was pasted
        assert_eq!(normalize_doi("https://www.biorxiv.org/content/10.1101/2021.06.04.447052v3"), normalize_doi("doi:10.1101/2021.06.04.447052"));
    }

    #[test]
    fn identifiers_as_pasted() {
        use Ident::*;
        let id = |s: &str| identify(s);
        // arXiv, old ids too
        assert_eq!(id("arXiv:1706.03762v5"), Some(Arxiv("1706.03762".into())));
        assert_eq!(id("hep-th/9711200"), Some(Arxiv("hep-th/9711200".into())));
        assert_eq!(id("arXiv:math/0211159"), Some(Arxiv("math/0211159".into())));
        assert_eq!(id("https://arxiv.org/abs/cond-mat/0410550v1"), Some(Arxiv("cond-mat/0410550".into())));
        assert_eq!(id("https://arxiv.org/pdf/math.GT/0309136v2.pdf"), Some(Arxiv("math.GT/0309136".into())));
        assert_eq!(id("10.48550/arXiv.2101.00001"), Some(Arxiv("2101.00001".into())));
        // PubMed: "PMID:", PubMed's old and new links, Europe PMC's
        for s in ["PMID: 31597960", "pmid 31597960", "31597960", "https://pubmed.ncbi.nlm.nih.gov/31597960/", "https://pubmed.ncbi.nlm.nih.gov/31597960/?utm_source=x", "https://www.ncbi.nlm.nih.gov/pubmed/31597960", "https://europepmc.org/article/MED/31597960", "https://europepmc.org/abstract/MED/31597960"] {
            assert_eq!(id(s), Some(Pmid("31597960".into())), "{s}");
        }
        assert_eq!(id("PMID: 1234"), Some(Pmid("1234".into())));
        assert_eq!(id("https://pmc.ncbi.nlm.nih.gov/articles/PMC7096803/"), Some(Pmcid("PMC7096803".into())));
        assert_eq!(id("https://europepmc.org/article/PPR/PPR1220275"), Some(Ppr("PPR1220275".into())));
        // Elsevier's PIIs: ScienceDirect, Cell Press, linkinghub
        assert_eq!(id("https://www.sciencedirect.com/science/article/pii/S0092867420305687"), Some(Pii("S0092867420305687".into())));
        assert_eq!(id("https://www.sciencedirect.com/science/article/abs/pii/S0092867420305687?via%3Dihub"), Some(Pii("S0092867420305687".into())));
        assert_eq!(id("https://www.cell.com/cell/fulltext/S0092-8674(16)31007-8"), Some(Pii("S0092867416310078".into())));
        assert_eq!(id("https://linkinghub.elsevier.com/retrieve/pii/S0092867416310078"), Some(Pii("S0092867416310078".into())));
        // eLife's article pages
        assert_eq!(id("https://elifesciences.org/articles/05224"), Some(Doi("10.7554/eLife.05224".into())));
        assert_eq!(id("https://www.nature.com/articles/s41586-020-2649-2.pdf"), Some(Doi("10.1038/s41586-020-2649-2".into())));
        assert_eq!(id("https://www.nature.com/articles/nature14539?error=cookies_not_supported"), Some(Doi("10.1038/nature14539".into())));
        assert_eq!(id("https://www.nature.com/articles/d41586-024-00001-1"), Some(Doi("10.1038/d41586-024-00001-1".into())));
        assert_eq!(id("https://karpathy.github.io/2015/05/21/rnn-effectiveness/"), None);
        assert_eq!(id("A title of a paper"), None);
    }

    #[test]
    fn markup_and_entities_in_titles() {
        assert_eq!(strip_tags("In vivo effects of pyrophosphate in<i>Escherichia coli</i>"), "In vivo effects of pyrophosphate in Escherichia coli");
        assert_eq!(strip_tags("Growth of &lt;i&gt;Drosophila&lt;/i&gt; larvae"), "Growth of Drosophila larvae");
        assert_eq!(strip_tags("Cells &amp;amp; tissues &#8211; a review&#x2019;s &quot;view&quot;"), "Cells & tissues – a review’s \"view\"");
        assert_eq!(strip_tags("Mutations in <i>TP53</i>."), "Mutations in TP53.");
        // a less-than sign in the text stays
        assert_eq!(strip_tags("Risk was higher (P&lt;0.001) when n &lt; 5"), "Risk was higher (P<0.001) when n < 5");
        assert_eq!(strip_tags("H<sub>2</sub>O"), "H 2 O");
    }

    #[test]
    fn crossref_records() {
        // a medRxiv preprint: Crossref names the server only as the "institution"
        let m = crossref_item(&fixture("crossref-medrxiv.json")["message"]);
        assert_eq!(m.journal, "medRxiv");
        assert_eq!(m.work_type, "posted-content");
        // without the institution: by the DOI
        let j: Value = serde_json::from_str(r#"{"DOI":"10.2139/ssrn.3557504","type":"posted-content","title":["Economic Effects"]}"#).unwrap();
        assert_eq!(crossref_item(&j).journal, "SSRN");
        // a consortium Crossref lists first, next to the first author: after the people
        let m = crossref_item(&fixture("crossref-consortium-first.json")["message"]);
        assert_eq!(m.authors.first().map(String::as_str), Some("Shaun Martin"));
        assert_eq!(m.authors.last().map(String::as_str), Some("The BELNEU consortium"));
        // a consortium that is the first author stays first
        let j: Value = serde_json::from_str(r#"{"author":[{"name":"The UniProt Consortium","sequence":"first"},{"given":"Alex","family":"Bateman","sequence":"additional"}],"title":["UniProt"]}"#).unwrap();
        assert_eq!(crossref_item(&j).authors, vec!["The UniProt Consortium", "Alex Bateman"]);
    }

    #[test]
    fn datacite_and_pubmed_records() {
        let m = datacite_item(&fixture("datacite-zenodo.json")["data"]["attributes"]).unwrap();
        assert_eq!(m.title, "pandas-dev/pandas: Pandas");
        assert_eq!(m.authors, vec!["The pandas development team"]);
        assert_eq!(m.work_type, "software");
        assert_eq!(m.publisher, "Zenodo");
        assert_eq!(m.doi.to_lowercase(), "10.5281/zenodo.3509134");
        assert!(m.date.len() >= 4);
        let j = fixture("pubmed-esummary.json");
        let m = pubmed_summary(&j["result"]["31597960"], "31597960").unwrap();
        assert_eq!(m.title, "A hexagonal planar transition-metal complex");
        assert_eq!(m.journal, "Nature");
        assert_eq!(m.doi, "10.1038/s41586-019-1616-2");
        assert_eq!(m.date, "2019-10-09");
        assert_eq!(m.authors[0], "Garçon, M");
        assert!(pubmed_summary(&Value::Null, "1").is_none());
    }

    #[test]
    fn arxiv_records() {
        // an arXiv paper with the journal's DOI: the preprint keeps arXiv's DOI (the journal's is
        // its published version); entities decoded
        let xml = r#"<feed><entry><id>http://arxiv.org/abs/cond-mat/0410550v1</id><published>2004-10-21T20:13:08Z</published>
<title>Electric Field Effect in Atomically Thin Carbon Films &amp; more</title><summary>  We describe
 monocrystalline graphitic films</summary><author><name>K. S. Novoselov</name></author><author><name>A. K. Geim</name></author>
<arxiv:doi xmlns:arxiv="http://arxiv.org/schemas/atom">10.1126/science.1102896</arxiv:doi></entry></feed>"#;
        let m = arxiv_entry(xml, "cond-mat/0410550").unwrap();
        assert_eq!(m.title, "Electric Field Effect in Atomically Thin Carbon Films & more");
        assert_eq!(m.doi, "10.48550/arXiv.cond-mat/0410550");
        assert_eq!(m.journal, "arXiv");
        assert_eq!(m.authors, vec!["K. S. Novoselov", "A. K. Geim"]);
        assert_eq!(m.date, "2004-10-21");
        assert!(arxiv_entry("<feed><entry><title>Error</title></entry></feed>", "x").is_none());
    }

    #[test]
    fn a_conference_paper_gets_its_arxiv_pdf() {
        // OpenAlex, as it answered for "Training Compute-Optimal Large Language Models" (NeurIPS
        // 2022): its DOI (Curran's shop) has no PDF, its arXiv copy is the only one
        let get: Get = std::sync::Arc::new(|url: &str| -> Result<String> {
            let file = if url.contains("api.openalex.org/works/doi:10.52202") {
                "openalex-neurips-doi.json"
            } else if url.contains("api.openalex.org/works?filter=title.search:") {
                "openalex-title-search.json"
            } else if url.contains("europepmc") {
                return Ok(r#"{"resultList":{"result":[]}}"#.into());
            } else {
                return Err(CoreError::Network(format!("unexpected {url}")));
            };
            Ok(fixture(file).to_string())
        });
        let urls = |m: &PaperMeta| pdf_candidates_with(m, get.clone()).into_iter().map(|c| (c.url, c.label)).collect::<Vec<_>>();
        let arxiv = vec![("https://arxiv.org/pdf/2203.15556".to_string(), "arXiv".to_string())];
        let paper = PaperMeta {
            title: "Training Compute-Optimal Large Language Models".into(),
            doi: "10.52202/068431-2176".into(),
            journal: "Advances in Neural Information Processing Systems 35".into(),
            date: "2022".into(),
            work_type: "proceedings-article".into(),
            ..Default::default()
        };
        assert_eq!(urls(&paper), arxiv);
        // typed by NeurIPS's name only, or by OpenAlex's type only
        assert_eq!(urls(&PaperMeta { work_type: "".into(), ..paper.clone() }), arxiv);
        assert_eq!(urls(&PaperMeta { work_type: "".into(), journal: "".into(), ..paper.clone() }), arxiv);
        // without a DOI: found by its title (and year)
        let no_doi = PaperMeta { doi: "".into(), ..paper.clone() };
        assert_eq!(urls(&no_doi), arxiv);
        assert!(urls(&PaperMeta { date: "2019".into(), ..no_doi.clone() }).is_empty(), "another year is another paper");
        assert!(urls(&PaperMeta { title: "Training Large Language Models".into(), ..no_doi.clone() }).is_empty(), "another title");
        // its page in the proceedings: that PDF first, the arXiv copy after it
        let page = PaperMeta {
            url: "https://proceedings.neurips.cc/paper_files/paper/2022/hash/c1e2faff6f588870935f114ebe04a3e5-Abstract-Conference.html".into(),
            ..no_doi.clone()
        };
        let got = pdf_candidates_with(&page, get.clone());
        assert_eq!(got[0].url, "https://proceedings.neurips.cc/paper_files/paper/2022/file/c1e2faff6f588870935f114ebe04a3e5-Paper-Conference.pdf");
        assert_eq!((got[0].version.as_str(), got[1].label.as_str()), ("published", "arXiv"));
        // a journal article never gets its preprint, arXiv's either
        assert!(urls(&PaperMeta { work_type: "journal-article".into(), journal: "Nature".into(), ..paper }).is_empty());
    }

    #[test]
    fn proceedings_pages_give_their_pdfs() {
        let pdf = |u: &str| proceedings_pdf(u).map(|(u, _)| u).unwrap_or_default();
        assert_eq!(pdf("https://papers.nips.cc/paper/2017/hash/3f5ee243547dee91fbd053c1c4a845aa-Abstract.html"),
                   "https://proceedings.neurips.cc/paper/2017/file/3f5ee243547dee91fbd053c1c4a845aa-Paper.pdf");
        assert_eq!(pdf("https://proceedings.neurips.cc/paper_files/paper/2023/hash/0a2c8e9f1b-Abstract-Datasets_and_Benchmarks.html"),
                   "https://proceedings.neurips.cc/paper_files/paper/2023/file/0a2c8e9f1b-Paper-Datasets_and_Benchmarks.pdf");
        assert_eq!(pdf("https://proceedings.mlr.press/v162/hoffmann22a.html"), "https://proceedings.mlr.press/v162/hoffmann22a/hoffmann22a.pdf");
        assert_eq!(pdf("https://openreview.net/forum?id=iBBcRUlOAPR"), "https://openreview.net/pdf?id=iBBcRUlOAPR");
        assert_eq!(pdf("https://aclanthology.org/2022.acl-long.1/"), "https://aclanthology.org/2022.acl-long.1.pdf");
        assert_eq!(pdf("https://openaccess.thecvf.com/content/CVPR2022/html/Rombach_High-Resolution_CVPR_2022_paper.html"),
                   "https://openaccess.thecvf.com/content/CVPR2022/papers/Rombach_High-Resolution_CVPR_2022_paper.pdf");
        assert_eq!(pdf("https://doi.org/10.52202/068431-2176"), "");
        assert_eq!(pdf("https://aclanthology.org/P19-1001/"), "https://aclanthology.org/P19-1001.pdf");
        assert_eq!(pdf("https://aclanthology.org/events/acl-2022/"), "");
    }

    #[test]
    fn a_preprint_gets_its_own_pdf() {
        let c = |url: &str, label: &str, version: &str| PdfCandidate { url: url.into(), label: label.into(), version: version.into() };
        // what OpenAlex gave for a bioRxiv preprint since in BMC Biology (its work merges the two)
        let found = vec![
            c("https://pmc-oa-opendata.s3.amazonaws.com/PMC9131697.1/PMC9131697.1.pdf", "PubMed Central", "published"),
            c("https://bmcbiol.biomedcentral.com/counter/pdf/10.1186/s12915-022-01325-z", "BMC Biology", "published"),
            c("https://www.biorxiv.org/content/biorxiv/early/2021/06/07/2021.06.04.447052.full.pdf", "bioRxiv (Cold Spring Harbor Laboratory) (preprint)", "preprint"),
        ];
        let pre = PaperMeta { doi: "10.1101/2021.06.04.447052".into(), work_type: "posted-content".into(), ..Default::default() };
        let got = preprint_or_published(&pre, found.clone());
        assert_eq!(got.len(), 1);
        assert!(got[0].url.contains("biorxiv.org"));
        // the published article: never the preprint
        let publ = PaperMeta { doi: "10.1186/s12915-022-01325-z".into(), ..Default::default() };
        let got = preprint_or_published(&publ, found);
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|c| c.version == "published"));
    }
}

#[cfg(test)]
mod public_web_tests {
    use super::*;

    #[test]
    fn feeds_reach_only_the_public_web() {
        for bad in ["http://127.0.0.1/feed", "http://localhost:8080/rss", "https://192.168.1.1/", "http://10.0.0.5/x",
                    "http://169.254.169.254/latest/meta-data", "http://[::1]/", "http://[fe80::1]/", "http://printer.local/",
                    "file:///etc/passwd", "ftp://example.org/", "http://user@127.0.0.1/", "http://100.64.0.1/"] {
            assert!(public_web_address(bad).is_err(), "{bad} should be refused");
        }
        assert!(public_web_address("https://1.1.1.1/feed.xml").is_ok());
        assert!(public_web_address("http://[2606:4700:4700::1111]/").is_ok());
    }

    #[test]
    fn validators_go_only_to_their_own_site() {
        // a.org's feed moved to b.org: b.org isn't given a.org's ETag, and b.org's isn't kept
        let mut asked: Vec<(String, String, String)> = vec![];
        let page = |url: &str, etag: &str| ConditionalPage { url: url.into(), etag: etag.into(), last_modified: "Sat, 26 Dec 2026 10:00:00 GMT".into(), ..Default::default() };
        let p = follow_redirects("https://a.org/feed", "\"a-1\"", "Fri, 25 Dec 2026 10:00:00 GMT", |at, e, m| {
            asked.push((at.into(), e.into(), m.into()));
            Ok(match at {
                "https://a.org/feed" => Hop::Redirect("https://a.org/rss".into()),
                "https://a.org/rss" => Hop::Redirect("https://b.org/feed.xml".into()),
                _ => Hop::Page(page(at, "\"b-7\"")),
            })
        })
        .unwrap();
        assert_eq!(asked[0].1, "\"a-1\"");
        assert_eq!(asked[1].1, "\"a-1\"", "the same site keeps them across its own redirect");
        assert_eq!((asked[2].1.as_str(), asked[2].2.as_str()), ("", ""), "another site isn't given them");
        assert_eq!((p.etag.as_str(), p.last_modified.as_str()), ("", ""), "another site's aren't kept for this one");
        // on its own site they are kept
        let p = follow_redirects("https://a.org/feed", "", "", |at, _, _| Ok(Hop::Page(page(at, "\"a-2\"")))).unwrap();
        assert_eq!(p.etag, "\"a-2\"");
        assert_eq!(origin_of("HTTPS://A.org/x"), origin_of("https://a.org:443/y"));
        assert_ne!(origin_of("http://a.org/x"), origin_of("https://a.org/x"));
        assert_ne!(origin_of("https://a.org:8443/x"), origin_of("https://a.org/x"));
    }

    #[test]
    fn a_name_that_now_answers_with_a_private_address_isnt_connected_to() {
        use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
        fn addrs(list: &[&str]) -> ResolvedSocketAddrs {
            let mut v = ureq::unversioned::resolver::DefaultResolver::default().empty();
            for a in list {
                v.push(a.parse().unwrap());
            }
            v
        }
        // DNS rebinding: public when checked, 127.0.0.1 when the connection is made
        let rebound = PublicOnly(|_, _, _| Ok(addrs(&["127.0.0.1:443"])));
        let metadata = PublicOnly(|_, _, _| Ok(addrs(&["93.184.216.34:80", "169.254.169.254:80"])));
        let public = PublicOnly(|_, _, _| Ok(addrs(&["93.184.216.34:443", "[2606:2800:220:1::248]:443"])));
        let config = ureq::config::Config::builder().proxy(None).build();
        let uri: ureq::http::Uri = "https://feeds.example.org/rss".parse().unwrap();
        let t = ureq::unversioned::transport::NextTimeout::default();
        assert!(rebound.resolve(&uri, &config, t).is_err());
        assert!(metadata.resolve(&uri, &config, t).is_err());
        assert_eq!(public.resolve(&uri, &config, t).unwrap().len(), 2);
        // the proxy you set up is asked as it is
        let proxied = ureq::config::Config::builder().proxy(Some(ureq::Proxy::new("http://10.0.0.8:3128").unwrap())).build();
        let proxy: ureq::http::Uri = "http://10.0.0.8:3128".parse().unwrap();
        let at_proxy = PublicOnly(|_, _, _| Ok(addrs(&["10.0.0.8:3128"])));
        assert!(at_proxy.resolve(&proxy, &proxied, t).is_ok());
        assert!(at_proxy.resolve(&uri, &proxied, t).is_err());
    }

    #[test]
    fn redirects_are_joined_to_where_they_came_from() {
        assert_eq!(resolve_location("https://a.org/blog/index.html", "feed.xml"), "https://a.org/blog/feed.xml");
        assert_eq!(resolve_location("https://a.org/blog/", "/rss"), "https://a.org/rss");
        assert_eq!(resolve_location("https://a.org", "rss"), "https://a.org/rss");
        assert_eq!(resolve_location("https://a.org/x", "//b.org/y"), "https://b.org/y");
        assert_eq!(resolve_location("https://a.org/x", "http://127.0.0.1/"), "http://127.0.0.1/");
    }
}
