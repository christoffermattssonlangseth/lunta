//! Sites you follow: "From the sites you follow" in New for You. News sites and blogs (Science's
//! news, The Transmitter, a lab's blog, a Substack) by their RSS or Atom feed: what they posted in
//! the last week, newest first, beside the journals you follow.
//!
//! - **Following a site:** its address or its feed's. A page is looked in for its feed
//!   (`<link rel="alternate" type="application/rss+xml">` or Atom), then the usual places
//!   (`/feed`, `/feed.xml`, `/rss`, `/atom.xml`, `/index.xml`, …); what is found must read as a
//!   feed. The feed's own title names the site. "No feed found at that address." otherwise.
//! - **Formats:** RSS 2.0, RSS 1.0 (RDF: Science, Nature, bioRxiv) and Atom, read with the core's
//!   small XML reader (convert/xml.rs, quick-xml). Each post: title, link, date (RFC 822 or ISO
//!   8601), authors, a summary (HTML taken out, about 300 characters) and a DOI if it has one
//!   (`prism:doi`, `dc:identifier`, a doi.org or `/doi/10.…` link).
//! - **A post with a DOI is a paper:** Add adds it by its DOI, as a journal's paper is; a post
//!   without one is added as a web page (the reading view), by its link.
//! - **When:** at the morning time each day (a phone leaves the first two hours to a computer),
//!   and again when the last look is [`REFRESH`] old; Look Now any time. Each request is
//!   conditional (ETag / Last-Modified kept per site on this device, not synced, and given only
//!   to the site they came from): a feed that hasn't changed answers 304 and nothing is
//!   downloaded. A site that is slow or fails is asked once more after a short pause,
//!   given longer (as journals.rs asks Crossref); only a site that fails twice is said.
//! - **Which posts:** posted in the last [`WINDOW_DAYS`] days (a site's first look also shows its
//!   latest [`FIRST_LOOK`] whatever their date, so a new follow shows something), at most
//!   [`PER_SITE`] a site and [`MAX_ITEMS`] in all. A post offered once is never offered again
//!   (Not for Me takes it off for good).
//! - **Privacy:** every request goes straight from the device to the site; no other service is
//!   asked, and nothing about you is sent.
//! - **State:** `<library>/site-feeds.json` (synced like the other root files, as
//!   journal-highlights.json is; its own file, so an older app writing foryou.json doesn't drop
//!   it). What went wrong in this device's latest look is kept on this device (foryou-local.json).
//!
//! All apps use it through UniFFI ([`SiteFeeds`]); the desktop app's Rust directly.

use super::state::{read_to_change, write_atomic, FeedValidators, Files, LocalState};
use super::text;
use super::time::{self, iso};
use crate::convert::xml::Node;
use crate::convert::{html, xml};
use crate::metadata::{self, ConditionalPage};
use crate::model::{CoreError, PaperMeta, Result};
use crate::webarticle::join_url;
use crate::webmeta;
use crate::Library;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const FILE: &str = "site-feeds.json";

/// Posts from the last this many days (as the journals' week).
pub const WINDOW_DAYS: i64 = 7;
/// A site's first look: its latest few, whatever their date.
pub const FIRST_LOOK: usize = 3;
pub const PER_SITE: usize = 30;
pub const MAX_ITEMS: usize = 200;
/// The summary's length (characters), cut at a word.
pub const SUMMARY_CHARS: usize = 300;
/// Looked at again when the last look is this old (cheap: conditional requests).
pub const REFRESH: i64 = 6 * time::HOUR_MS;
/// Keys remembered as offered.
const SHOWN_MAX: usize = 3000;

/// How long a feed is waited for, and on the second try (as journals.rs gives Crossref).
const FEED_LIMIT: Duration = Duration::from_secs(20);
const FEED_RETRY_LIMIT: Duration = Duration::from_secs(45);
/// The pause before a site is asked again.
const FEED_RETRY_PAUSE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });
/// Finding a site's feed: the page, then each place a feed may be.
const FIND_LIMIT: Duration = Duration::from_secs(15);
const FIND_STEP_LIMIT: Duration = Duration::from_secs(8);
/// The places tried at most when the page names no feed.
const FIND_TRIES: usize = 12;

/// Where a feed usually is when the page doesn't say.
pub const COMMON_PATHS: &[&str] = &["/feed", "/feed.xml", "/rss", "/rss.xml", "/atom.xml", "/index.xml", "/feed/", "/rss/", "/feeds/posts/default", "/blog/feed", "/blog/rss.xml", "/news/rss.xml"];

pub const NO_FEED: &str = "No feed found at that address.";

macro_rules! re {
    ($p:expr) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new($p).unwrap())
    }};
}

fn is_false(b: &bool) -> bool {
    !*b
}

// ---- the file ----

/// A site you follow.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FollowedSite {
    pub id: String,
    /// the feed's title ("Retraction Watch")
    pub title: String,
    pub site_url: String,
    pub feed_url: String,
    #[serde(with = "iso")]
    pub added: i64,
    /// the validators of the last answer, as an earlier build kept them here: read once and no
    /// longer written (they are kept on this device, `LocalState::feed_validators`)
    #[serde(skip_serializing)]
    pub etag: String,
    #[serde(skip_serializing)]
    pub last_modified: String,
    #[serde(with = "iso::opt", skip_serializing_if = "Option::is_none")]
    pub last_fetched: Option<i64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A post in the list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SiteItem {
    /// the DOI's key (a paper), else "url:" and the link's ([`item_key`])
    pub key: String,
    pub site_id: String,
    /// the site's title
    pub site: String,
    pub title: String,
    pub link: String,
    /// "2026-12-24" (UTC), "" when the feed gives no date
    pub date: String,
    #[serde(with = "iso::opt", skip_serializing_if = "Option::is_none")]
    pub published: Option<i64>,
    pub authors: Vec<String>,
    pub summary: String,
    pub doi: String,
    #[serde(with = "iso")]
    pub found: i64,
    /// shown on the site's first look whatever its date (kept a week from when it was found)
    #[serde(skip_serializing_if = "is_false")]
    pub first_look: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_library: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// site-feeds.json.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FeedsState {
    pub sites: Vec<FollowedSite>,
    #[serde(with = "iso::opt", skip_serializing_if = "Option::is_none")]
    pub last_run: Option<i64>,
    /// newest first
    pub items: Vec<SiteItem>,
    /// keys already offered (never offered twice)
    pub shown: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn path(files: &Files) -> PathBuf {
    files.library.join(FILE)
}

pub fn read(files: &Files) -> FeedsState {
    std::fs::read_to_string(path(files)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Re-reads the file, changes it and writes it back (another device may have written since).
fn change<T>(files: &Files, f: impl FnOnce(&mut FeedsState) -> T) -> Result<T> {
    // not `read`: a placeholder or half-synced file would be written back as no sites at all
    let mut s: FeedsState = read_to_change(&path(files))?;
    let out = f(&mut s);
    let data = serde_json::to_vec_pretty(&s).map_err(|e| CoreError::Invalid(e.to_string()))?;
    write_atomic(&path(files), &data)?;
    Ok(out)
}

// ---- reading a feed ----

/// A post as the feed gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedEntry {
    pub title: String,
    pub link: String,
    pub date: String,
    pub published: Option<i64>,
    pub authors: Vec<String>,
    pub summary: String,
    pub doi: String,
}

/// A feed read: its title, the site it is of, its posts (newest first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedFeed {
    pub title: String,
    pub site_url: String,
    pub entries: Vec<FeedEntry>,
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A title as text (feeds escape markup in titles: "&lt;i&gt;C. elegans&lt;/i&gt;").
fn plain_title(s: &str) -> String {
    collapse(&metadata::strip_tags(s))
}

/// A post's HTML as a short summary: scripts and styles out, tags out, entities decoded, cut at
/// a word near [`SUMMARY_CHARS`].
pub fn excerpt(html_text: &str) -> String {
    let t = re!(r"(?is)<style\b.*?</style>|<script\b.*?</script>|<figcaption\b.*?</figcaption>").replace_all(html_text, " ");
    let t = collapse(&metadata::strip_tags(&t));
    if t.chars().count() <= SUMMARY_CHARS {
        return t;
    }
    let cut: String = t.chars().take(SUMMARY_CHARS).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > SUMMARY_CHARS / 2 => cut[..i].to_string(),
        _ => cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', '.', ' ', '—', '–']))
}

fn month(s: &str) -> Option<i64> {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let l = s.to_ascii_lowercase();
    M.iter().position(|m| l.starts_with(m)).map(|i| i as i64 + 1)
}

/// A time zone in an RFC 822 date, as minutes east of UTC.
fn zone(z: &str) -> i64 {
    let u = z.to_ascii_uppercase();
    match u.as_str() {
        "GMT" | "UT" | "UTC" | "Z" => 0,
        "EST" => -300,
        "EDT" => -240,
        "CST" => -360,
        "CDT" => -300,
        "MST" => -420,
        "MDT" => -360,
        "PST" => -480,
        "PDT" => -420,
        "CET" | "BST" => 60,
        "CEST" => 120,
        o if o.len() == 5 && o.is_ascii() && (o.starts_with('+') || o.starts_with('-')) => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let h = o[1..3].parse::<i64>().unwrap_or(0);
            let m = o[3..5].parse::<i64>().unwrap_or(0);
            sign * (h * 60 + m)
        }
        o if o.len() == 6 && o.is_ascii() && (o.starts_with('+') || o.starts_with('-')) && o.as_bytes()[3] == b':' => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let h = o[1..3].parse::<i64>().unwrap_or(0);
            let m = o[4..6].parse::<i64>().unwrap_or(0);
            sign * (h * 60 + m)
        }
        _ => 0,
    }
}

/// "Wed, 24 Dec 2026 10:00:00 GMT", "24 Dec 2026 10:00 +0100" (RSS 2.0's pubDate).
fn rfc822(s: &str) -> Option<i64> {
    let s = s.split_once(',').map(|x| x.1).unwrap_or(s);
    let mut p: Vec<&str> = s.split_whitespace().collect();
    if p.first().is_some_and(|w| w.parse::<i64>().is_err()) {
        p.remove(0); // a weekday without its comma
    }
    if p.len() < 3 {
        return None;
    }
    let d: i64 = p[0].parse().ok()?;
    let m = month(p[1])?;
    let mut y: i64 = p[2].parse().ok()?;
    if y < 100 {
        y += 2000;
    }
    if !(1..=31).contains(&d) || !(1000..=2999).contains(&y) {
        return None;
    }
    let (mut h, mut mi, mut se) = (0, 0, 0);
    if let Some(t) = p.get(3) {
        let parts: Vec<i64> = t.split(':').filter_map(|x| x.parse().ok()).collect();
        h = parts.first().copied().unwrap_or(0);
        mi = parts.get(1).copied().unwrap_or(0);
        se = parts.get(2).copied().unwrap_or(0);
    }
    let off = p.get(4).map(|z| zone(z)).unwrap_or(0);
    Some((time::days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + se - off * 60) * 1000)
}

/// A feed's date as an instant: ISO 8601 (Atom, dc:date; Science writes it across lines:
/// "2026-12-24\nT02:00:00\nZ"), a date alone (midnight UTC) or RFC 822 (RSS 2.0).
pub fn parse_date(s: &str) -> Option<i64> {
    let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let b = compact.as_bytes();
    if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && b[..4].iter().all(u8::is_ascii_digit) {
        if let Some(t) = time::parse_iso8601(&compact) {
            return Some(t);
        }
        let num = |a: usize, z: usize| compact.get(a..z).and_then(|x| x.parse::<i64>().ok());
        let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        // "2026-12-24T10:00Z" (no seconds): the hour and minute if they read
        let hm = match (num(11, 13), num(14, 16)) {
            (Some(h), Some(mi)) if b.get(10) == Some(&b'T') => h * 3600 + mi * 60,
            _ => 0,
        };
        return Some((time::days_from_civil(y, m, d) * 86_400 + hm) * 1000);
    }
    rfc822(s)
}

/// The first child of these names with text.
fn first_text(n: Node, names: &[&str]) -> String {
    for name in names {
        for c in n.elements().filter(|c| c.name() == *name) {
            let t = c.all_text();
            if !t.trim().is_empty() {
                return t.trim().to_string();
            }
        }
    }
    String::new()
}

/// A post's link: an RSS `<link>` with text (not an `atom:link`, which has the same local name),
/// else an Atom link to the page (rel "alternate" or none), else the first link with an address.
fn link_of(n: Node) -> String {
    let links: Vec<Node> = n.elements().filter(|c| c.name() == "link").collect();
    if let Some(t) = links.iter().map(|l| l.all_text().trim().to_string()).find(|t| !t.is_empty()) {
        return t;
    }
    let alternate = links.iter().find(|l| l.attr("href").is_some_and(|h| !h.trim().is_empty()) && l.attr("rel").is_none_or(|r| r.trim().is_empty() || r.trim() == "alternate"));
    if let Some(h) = alternate.and_then(|l| l.attr("href")) {
        return h.trim().to_string();
    }
    links.iter().filter(|l| l.attr("rel") != Some("self") && l.attr("rel") != Some("hub")).find_map(|l| l.attr("href")).map(|h| h.trim().to_string()).unwrap_or_default()
}

/// RSS 2.0's author is an email address with the name in brackets ("jane@x.org (Jane Doe)").
fn author_name(s: &str) -> Option<String> {
    let s = collapse(s);
    if let Some(c) = re!(r"\(([^()]+)\)\s*$").captures(&s) {
        return Some(c[1].trim().to_string());
    }
    if s.is_empty() || s.contains('@') || s.chars().count() > 120 {
        return None;
    }
    Some(s)
}

fn authors_of(n: Node) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut push = |x: Option<String>| {
        if let Some(x) = x {
            if !x.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&x)) {
                out.push(x);
            }
        }
    };
    for c in n.elements().filter(|c| c.name() == "creator") {
        push(author_name(&c.all_text()));
    }
    for a in n.elements().filter(|c| c.name() == "author") {
        // Atom (and atom:author in RSS): <author><name>…</name></author>
        match a.child("name") {
            Some(name) => push(author_name(&name.all_text())),
            None => push(author_name(&a.all_text())),
        }
    }
    out.truncate(12);
    out
}

/// A DOI the post gives: `prism:doi`, a `dc:identifier`, its link or id (doi.org, "/doi/10.…",
/// bioRxiv's "/content/10.1101/…").
fn doi_of(n: Node, link: &str) -> String {
    let doi = first_text(n, &["doi"]);
    if let Some(d) = metadata::doi_in(&doi) {
        return d;
    }
    for c in n.elements().filter(|c| c.name() == "identifier") {
        if let Some(d) = metadata::doi_in(&c.all_text()) {
            return d;
        }
    }
    let mut ids = vec![link.to_string(), first_text(n, &["guid", "id"])];
    if let Some(a) = n.attr("about") {
        ids.push(a.to_string());
    }
    for id in ids {
        let l = id.to_lowercase();
        if l.contains("doi.org/10.") || l.contains("/doi/10.") || l.contains("/doi/abs/10.") || l.contains("/doi/full/10.") || l.contains("/content/10.") || l.starts_with("doi:") {
            if let Some(d) = metadata::doi_in(&id) {
                return d;
            }
        }
    }
    String::new()
}

fn entry(n: Node, base: &str, atom: bool) -> FeedEntry {
    let link = link_of(n);
    let link = if link.is_empty() {
        // a guid that is the post's address
        let g = n.child("guid").filter(|g| g.attr("isPermaLink") != Some("false")).map(|g| g.all_text().trim().to_string()).unwrap_or_default();
        if g.starts_with("http") { g } else { String::new() }
    } else {
        link
    };
    let link = web_link(base, &link);
    let dates: &[&str] = if atom { &["published", "issued", "created", "updated", "modified"][..] } else { &["pubDate", "date", "published", "issued", "publicationDate", "coverDate", "updated"][..] };
    let mut published = None;
    for d in dates {
        if let Some(t) = n.elements().filter(|c| c.name() == *d).find_map(|c| parse_date(&c.all_text())) {
            published = Some(t);
            break;
        }
    }
    let summary_html = if atom { first_text(n, &["summary", "content"]) } else { first_text(n, &["description", "summary", "encoded", "content"]) };
    FeedEntry {
        title: plain_title(&first_text(n, &["title"])),
        doi: doi_of(n, &link),
        link,
        date: published.map(time::utc_date).unwrap_or_default(),
        published,
        authors: authors_of(n),
        summary: excerpt(&summary_html),
    }
}

/// Whether an address is a web page's (http or https): the only links a post or site opens.
pub fn is_web_link(url: &str) -> bool {
    let l = url.trim_start().to_ascii_lowercase();
    l.starts_with("https://") || l.starts_with("http://")
}

/// A link in a feed joined to the feed's address, "" when it is anything but a web page's
/// (mailto:, data:, javascript:, file:, another app's lunta:// or styrman://): Open in Browser
/// and Add only ever open http(s).
fn web_link(base: &str, href: &str) -> String {
    let h = href.trim();
    let has_scheme = h.split_once(':').is_some_and(|(sc, _)| !sc.is_empty() && sc.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && sc.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)));
    if h.is_empty() || (has_scheme && !is_web_link(h)) {
        return String::new();
    }
    let joined = join_url(base, h);
    if is_web_link(&joined) { joined } else { String::new() }
}

/// Reads RSS 2.0, RSS 1.0 (RDF) or Atom; None when it isn't a feed (a page, a broken file).
pub fn parse_feed(body: &[u8], feed_url: &str) -> Option<ParsedFeed> {
    let body = body.strip_prefix(&b"\xEF\xBB\xBF"[..]).unwrap_or(body);
    let start = body.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
    let doc = xml::parse(&body[start..]).ok()?;
    let root = doc.root();
    let (title, site, entries): (String, String, Vec<FeedEntry>) = match root.name() {
        "rss" => {
            let ch = root.child("channel")?;
            let items: Vec<FeedEntry> = ch.elements().filter(|c| c.name() == "item").map(|i| entry(i, feed_url, false)).collect();
            (plain_title(&first_text(ch, &["title"])), link_of(ch), items)
        }
        "RDF" => {
            let ch = root.child("channel");
            // RSS 1.0's items are beside the channel (some put them in it)
            let mut items: Vec<FeedEntry> = root.elements().filter(|c| c.name() == "item").map(|i| entry(i, feed_url, false)).collect();
            if let Some(ch) = ch {
                items.extend(ch.elements().filter(|c| c.name() == "item").map(|i| entry(i, feed_url, false)));
            }
            let (t, l) = ch.map(|c| (plain_title(&first_text(c, &["title"])), link_of(c))).unwrap_or_default();
            (t, l, items)
        }
        "feed" => {
            let items: Vec<FeedEntry> = root.elements().filter(|c| c.name() == "entry").map(|e| entry(e, feed_url, true)).collect();
            (plain_title(&first_text(root, &["title"])), link_of(root), items)
        }
        _ => return None,
    };
    let mut entries: Vec<FeedEntry> = entries.into_iter().filter(|e| !e.title.is_empty() && !e.link.is_empty()).collect();
    // newest first; a post without a date keeps its place after the dated ones
    entries.sort_by(|a, b| b.published.unwrap_or(i64::MIN).cmp(&a.published.unwrap_or(i64::MIN)));
    let site_url = match web_link(feed_url, &site) {
        l if l.is_empty() => origin(feed_url),
        l => l,
    };
    Some(ParsedFeed { title, site_url, entries })
}

// ---- finding a site's feed ----

/// "https://host" of an address.
pub fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{scheme}://{host}")
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map(|x| x.1).unwrap_or(url);
    rest.split(['/', '?', '#', ':']).next().unwrap_or("").trim_start_matches("www.").to_lowercase()
}

/// A typed address as one to fetch: "https://" added when it has no scheme.
pub fn normalize_address(input: &str) -> Option<String> {
    let t = input.trim().trim_matches(['<', '>', '"', '\'']);
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    let t = if let Some(r) = t.strip_prefix("feed:") { r.trim_start_matches("//") } else { t };
    let lower = t.to_lowercase();
    let full = if lower.starts_with("http://") || lower.starts_with("https://") { t.to_string() } else { format!("https://{t}") };
    host_of(&full).contains('.').then_some(full)
}

/// The feeds a page names: `<link rel="alternate">` of an RSS, Atom or RDF type, in page order.
pub fn feed_links(page_html: &str, page_url: &str) -> Vec<String> {
    let doc = html::parse(page_html);
    let mut out: Vec<String> = vec![];
    for n in doc.root().all(|n| {
        n.name() == "link"
            && n.attr("rel").is_some_and(|r| r.to_lowercase().split_whitespace().any(|x| x == "alternate"))
            && n.attr("type").is_some_and(|t| {
                let t = t.to_lowercase();
                t.contains("rss") || t.contains("atom") || t.contains("rdf")
            })
    }) {
        if let Some(h) = n.attr("href").map(str::trim).filter(|h| !h.is_empty()) {
            let u = join_url(page_url, h);
            // (a comments feed is a site's second feed, not its posts)
            if !out.contains(&u) {
                out.push(u);
            }
        }
    }
    out.sort_by_key(|u| u.to_lowercase().contains("comments"));
    out
}

/// The places to look when the page names no feed: the usual paths at the site's root and
/// under the address given ("example.org/blog" → "/blog/feed").
pub fn common_candidates(page_url: &str) -> Vec<String> {
    let base = origin(page_url);
    let rest = page_url.split_once("://").map(|x| x.1).unwrap_or(page_url);
    let path = rest.find('/').map(|i| &rest[i..]).unwrap_or("").split(['?', '#']).next().unwrap_or("").trim_end_matches('/').to_string();
    let mut out: Vec<String> = vec![];
    let mut push = |u: String| {
        if !out.contains(&u) {
            out.push(u);
        }
    };
    if !path.is_empty() {
        for p in &COMMON_PATHS[..6] {
            push(format!("{base}{path}{p}"));
        }
    }
    for p in COMMON_PATHS {
        push(format!("{base}{p}"));
    }
    out
}

/// What fetches a feed or page (the network, or a test's recorded answers).
pub trait Fetcher: Sync {
    fn fetch(&self, url: &str, etag: &str, last_modified: &str, limit: Duration) -> Result<ConditionalPage>;
}

/// Straight from the site (metadata.rs: the core's agent and User-Agent; no other service).
pub struct NetFetcher;

impl Fetcher for NetFetcher {
    fn fetch(&self, url: &str, etag: &str, last_modified: &str, limit: Duration) -> Result<ConditionalPage> {
        metadata::get_conditional(url, etag, last_modified, limit)
    }
}

fn said(e: CoreError) -> String {
    match e {
        CoreError::Network(m) => m,
        e => e.to_string(),
    }
}

/// A feed found: what Follow shows before you confirm.
#[derive(Serialize, Clone, Debug, PartialEq, uniffi::Record)]
pub struct FeedPreview {
    /// the feed's title ("Retraction Watch")
    pub title: String,
    pub site_url: String,
    pub feed_url: String,
    /// posts in the feed now
    pub posts: u32,
    /// the latest post's title and date ("" when none)
    pub latest: String,
    pub latest_date: String,
    /// followed already
    pub followed: bool,
}

/// A feed found, read and its answer (to keep its validators).
pub struct Found {
    pub feed_url: String,
    pub feed: ParsedFeed,
    pub page: ConditionalPage,
}

/// Finds the feed at an address: the address itself if it is one, else the feeds the page
/// names, else the usual places. The message to show when there is none.
pub fn find(fetcher: &dyn Fetcher, address: &str) -> std::result::Result<Found, String> {
    let Some(url) = normalize_address(address) else { return Err("That isn’t a web address.".into()) };
    let page = fetcher.fetch(&url, "", "", FIND_LIMIT).map_err(said)?;
    let here = if page.url.is_empty() { url.clone() } else { page.url.clone() };
    if let Some(feed) = parse_feed(&page.body, &here) {
        return Ok(Found { feed_url: here, feed, page });
    }
    let text = String::from_utf8_lossy(&page.body).into_owned();
    let named = feed_links(&text, &here);
    let mut tried: HashSet<String> = HashSet::from([webmeta::url_key(&here)]);
    let candidates: Vec<String> = named.into_iter().chain(common_candidates(&here)).collect();
    for c in candidates {
        if tried.len() > FIND_TRIES {
            break;
        }
        if !tried.insert(webmeta::url_key(&c)) {
            continue;
        }
        let Ok(p) = fetcher.fetch(&c, "", "", FIND_STEP_LIMIT) else { continue };
        let at = if p.url.is_empty() { c.clone() } else { p.url.clone() };
        if let Some(mut feed) = parse_feed(&p.body, &at) {
            // the site is the page you gave, when the feed names none
            if feed.site_url == origin(&at) && origin(&here) != origin(&at) {
                feed.site_url = origin(&here);
            }
            return Ok(Found { feed_url: at, feed, page: p });
        }
    }
    Err(NO_FEED.into())
}

fn preview(f: &Found, followed: bool) -> FeedPreview {
    let latest = f.feed.entries.first();
    FeedPreview {
        title: site_title(&f.feed, &f.feed_url),
        site_url: f.feed.site_url.clone(),
        feed_url: f.feed_url.clone(),
        posts: f.feed.entries.len() as u32,
        latest: latest.map(|e| e.title.clone()).unwrap_or_default(),
        latest_date: latest.map(|e| e.date.clone()).unwrap_or_default(),
        followed,
    }
}

fn site_title(feed: &ParsedFeed, feed_url: &str) -> String {
    let t = feed.title.trim();
    let t = re!(r"(?i)(\s*(»|-|–|—|:|\|)\s*((rss|atom)\s*)?(feed|posts|entries)|\s+(rss|atom)(\s+feed)?)$").replace(t, "").trim().to_string();
    if t.is_empty() {
        host_of(if feed.site_url.is_empty() { feed_url } else { feed.site_url.as_str() })
    } else {
        t
    }
}

// ---- the list ----

/// A post's key: its DOI's (it is a paper), else "url:" and its address's.
pub fn item_key(doi: &str, link: &str) -> String {
    if !doi.is_empty() {
        return text::doi_key(doi);
    }
    let k = webmeta::url_key(link);
    if k.is_empty() {
        String::new()
    } else {
        format!("url:{k}")
    }
}

fn when(r: &SiteItem) -> i64 {
    r.published.unwrap_or(r.found)
}

/// Still in the list: posted within the window (a first look's: found within it).
fn keep(r: &SiteItem, now: i64) -> bool {
    let cutoff = now - WINDOW_DAYS * time::DAY_MS;
    when(r) >= cutoff || r.first_look && r.found >= cutoff
}

/// A site's posts not offered before, as the list keeps them: the window's, and on its first
/// look its latest few whatever their date.
fn new_items(lib: Option<&Library>, site: &FollowedSite, feed: &ParsedFeed, shown: &HashSet<String>, have: &HashSet<String>, first: bool, now: i64) -> Vec<SiteItem> {
    let cutoff = now - WINDOW_DAYS * time::DAY_MS;
    let mut out: Vec<SiteItem> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    for (i, e) in feed.entries.iter().enumerate() {
        if out.len() >= PER_SITE {
            break;
        }
        let key = item_key(&e.doi, &e.link);
        if key.is_empty() || shown.contains(&key) || have.contains(&key) || !seen.insert(key.clone()) {
            continue;
        }
        let recent = e.published.is_some_and(|p| p >= cutoff);
        let first_look = first && i < FIRST_LOOK && !recent;
        // a post without a date: only on the first look (its date can't say it's new)
        if !recent && !first_look {
            continue;
        }
        let in_library = lib.and_then(|l| if e.doi.is_empty() { l.find_by_url(e.link.clone()) } else { l.find_by_doi(e.doi.clone()) }).map(|p| p.id);
        out.push(SiteItem {
            key,
            site_id: site.id.clone(),
            site: site.title.clone(),
            title: e.title.clone(),
            link: e.link.clone(),
            date: e.date.clone(),
            published: e.published,
            authors: e.authors.clone(),
            summary: e.summary.clone(),
            doi: e.doi.clone(),
            found: now / 1000 * 1000,
            first_look,
            in_library,
            extra: Map::new(),
        });
    }
    out
}

/// Puts new posts in the list (newest first), drops what is past the window or of a site no
/// longer followed, and remembers them as offered.
fn merge(s: &mut FeedsState, add: Vec<SiteItem>, now: i64) -> u32 {
    let followed: HashSet<&str> = s.sites.iter().map(|x| x.id.as_str()).collect();
    let mut have: HashSet<String> = s.items.iter().map(|r| r.key.clone()).collect();
    let shown: HashSet<String> = s.shown.iter().cloned().collect();
    let mut found = 0;
    for r in add {
        if !followed.contains(r.site_id.as_str()) || shown.contains(&r.key) || !have.insert(r.key.clone()) {
            continue;
        }
        s.shown.push(r.key.clone());
        s.items.push(r);
        found += 1;
    }
    s.items.retain(|r| followed.contains(r.site_id.as_str()) && keep(r, now));
    s.items.sort_by(|a, b| when(b).cmp(&when(a)));
    let mut per: HashMap<String, usize> = HashMap::new();
    s.items.retain(|r| {
        let n = per.entry(r.site_id.clone()).or_default();
        *n += 1;
        *n <= PER_SITE
    });
    s.items.truncate(MAX_ITEMS);
    let excess = s.shown.len().saturating_sub(SHOWN_MAX);
    s.shown.drain(..excess);
    found
}

/// Follows the feed at an address (found as [`find`] finds it); its posts are in the list at
/// once. What was followed (`followed` true: it was already).
/// Whether an address carries a login: a user name or password before the host, a query
/// parameter named like a key or token (Patreon's private feeds, ?auth=…), or a key in the path
/// (Substack's private podcast feeds, …/private/<key>.rss; a segment of 32 or more letters and
/// digits, as a UUID or a hex token is). Followed
/// sites are kept in the library folder, which syncs to every device, so such an address isn't
/// followed.
pub fn has_credentials(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return true;
    }
    let path = rest[authority.len()..].split(['?', '#']).next().unwrap_or("");
    let segments: Vec<&str> = path.split('/').filter(|x| !x.is_empty()).collect();
    let secret_dir = segments.iter().rev().skip(1).any(|x| matches!(x.to_ascii_lowercase().as_str(), "private" | "secret" | "token" | "tokens"));
    // a UUID, or 32 or more letters and digits in one (a hex or base64 key; not a post's slug)
    let token_like = |x: &str| {
        let x = x.split('.').next().unwrap_or(x);
        let uuid = x.len() == 36 && x.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && x.chars().all(|c| c == '-' || c.is_ascii_hexdigit());
        let key = x.len() >= 32 && x.chars().all(|c| c.is_ascii_alphanumeric()) && x.chars().any(|c| c.is_ascii_digit()) && x.chars().any(|c| c.is_ascii_alphabetic());
        uuid || key
    };
    if secret_dir || segments.iter().any(|x| token_like(x)) {
        return true;
    }
    let Some((_, query)) = rest.split_once('?') else { return false };
    let query = query.split('#').next().unwrap_or("");
    const NAMES: [&str; 12] = ["token", "key", "apikey", "api_key", "auth", "secret", "password", "pass", "access", "sig", "signature", "session"];
    query.split('&').any(|kv| {
        let name = kv.split('=').next().unwrap_or("").to_ascii_lowercase();
        NAMES.iter().any(|n| name == *n || name.ends_with(&format!("_{n}")) || name.ends_with(&format!("-{n}")) || name.starts_with(&format!("{n}_")))
    })
}

const PRIVATE_FEED: &str = "This address has a private key or login in it. Followed sites sync to all your devices, so Lunta doesn't follow private feeds.";

pub fn follow(lib: Option<&Library>, files: &Files, fetcher: &dyn Fetcher, address: &str, now: i64) -> std::result::Result<FeedPreview, String> {
    if has_credentials(address) {
        return Err(PRIVATE_FEED.into());
    }
    let f = find(fetcher, address)?;
    if has_credentials(&f.feed_url) {
        return Err(PRIVATE_FEED.into());
    }
    let key = webmeta::url_key(&f.feed_url);
    if read(files).sites.iter().any(|x| webmeta::url_key(&x.feed_url) == key) {
        return Ok(preview(&f, true));
    }
    let site = FollowedSite {
        id: uuid::Uuid::new_v4().to_string().to_uppercase(),
        title: site_title(&f.feed, &f.feed_url),
        site_url: f.feed.site_url.clone(),
        feed_url: f.feed_url.clone(),
        added: now / 1000 * 1000,
        etag: String::new(),
        last_modified: String::new(),
        last_fetched: Some(now / 1000 * 1000),
        extra: Map::new(),
    };
    let s = read(files);
    let shown: HashSet<String> = s.shown.iter().cloned().collect();
    let have: HashSet<String> = s.items.iter().map(|r| r.key.clone()).collect();
    let items = new_items(lib, &site, &f.feed, &shown, &have, true, now);
    let id = site.id.clone();
    let sites = change(files, |s| {
        if !s.sites.iter().any(|x| webmeta::url_key(&x.feed_url) == key) {
            s.sites.push(site);
        }
        merge(s, items, now);
        s.sites.clone()
    })
    .map_err(|e| e.to_string())?;
    keep_validators(files, &sites, HashMap::from([(id, (f.page.etag.clone(), f.page.last_modified.clone()))])).map_err(|e| e.to_string())?;
    Ok(preview(&f, false))
}

/// Stops following a site; its posts leave the list.
pub fn unfollow(files: &Files, id: &str) -> Result<()> {
    let sites = change(files, |s| {
        s.sites.retain(|x| x.id != id);
        s.items.retain(|r| r.site_id != id);
        s.sites.clone()
    })?;
    keep_validators(files, &sites, HashMap::new())
}

/// What a look did.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct SiteFeedsReport {
    /// false when a look was already going on, or no site is followed
    pub ran: bool,
    /// new posts
    pub found: u32,
    /// what went wrong fetching, if anything ("Retraction Watch: … didn't answer in time")
    pub problem: Option<String>,
    /// no site could be reached: the list is as it was and the look is still due
    pub failed: bool,
}

/// A site's answer in a look.
enum Answer {
    Same(ConditionalPage),
    New(ConditionalPage, ParsedFeed),
    Failed(String),
}

/// The validators to ask a site with: this device's from its last answer, else ones an earlier
/// build kept in the synced file.
fn validators(local: &LocalState, site: &FollowedSite) -> (String, String) {
    match local.feed_validators.get(&site.id) {
        Some(v) if v.url == site.feed_url => (v.etag.clone(), v.last_modified.clone()),
        Some(_) => (String::new(), String::new()),
        None => (site.etag.clone(), site.last_modified.clone()),
    }
}

/// Keeps the sites' validators on this device (and forgets those of sites no longer followed).
fn keep_validators(files: &Files, sites: &[FollowedSite], fresh: HashMap<String, (String, String)>) -> Result<()> {
    let mut l = files.local();
    let before = l.feed_validators.clone();
    l.feed_validators.retain(|id, _| sites.iter().any(|x| &x.id == id));
    for (id, (etag, last_modified)) in fresh {
        let Some(site) = sites.iter().find(|x| x.id == id) else { continue };
        if etag.is_empty() && last_modified.is_empty() {
            l.feed_validators.remove(&id);
        } else {
            l.feed_validators.insert(id, FeedValidators { url: site.feed_url.clone(), etag, last_modified });
        }
    }
    if l.feed_validators == before {
        return Ok(());
    }
    files.save_local(&l)
}

fn fetch_site(fetcher: &dyn Fetcher, site: &FollowedSite, local: &LocalState) -> Answer {
    let (etag, last_modified) = validators(local, site);
    let once = |limit| fetcher.fetch(&site.feed_url, &etag, &last_modified, limit);
    // (a site that was slow or didn't answer is asked once more, given longer)
    let page = once(FEED_LIMIT).or_else(|_| {
        std::thread::sleep(FEED_RETRY_PAUSE);
        once(FEED_RETRY_LIMIT)
    });
    match page {
        Ok(p) if p.not_modified => Answer::Same(p),
        Ok(p) => {
            let at = if p.url.is_empty() { site.feed_url.clone() } else { p.url.clone() };
            match parse_feed(&p.body, &at) {
                Some(f) => Answer::New(p, f),
                None => Answer::Failed("its feed couldn’t be read".into()),
            }
        }
        Err(e) => Answer::Failed(said(e)),
    }
}

/// Looks at every site you follow (at once) and puts their new posts in the list.
pub fn run(lib: Option<&Library>, files: &Files, fetcher: &dyn Fetcher, now: i64) -> Result<SiteFeedsReport> {
    let s = read(files);
    if s.sites.is_empty() {
        return Ok(SiteFeedsReport::default());
    }
    let local = files.local();
    let local = &local;
    let answers: Vec<Answer> = std::thread::scope(|sc| {
        let asked: Vec<_> = s.sites.iter().map(|site| sc.spawn(move || fetch_site(fetcher, site, local))).collect();
        asked.into_iter().map(|h| h.join().unwrap_or_else(|_| Answer::Failed("the look failed".into()))).collect()
    });
    let shown: HashSet<String> = s.shown.iter().cloned().collect();
    let have: HashSet<String> = s.items.iter().map(|r| r.key.clone()).collect();
    let mut problems = vec![];
    let mut failed = 0;
    let mut items = vec![];
    // per site: (validators, fetched now)
    let mut fresh: HashMap<String, (String, String)> = HashMap::new();
    for (site, a) in s.sites.iter().zip(answers) {
        match a {
            Answer::Same(p) => {
                fresh.insert(site.id.clone(), (p.etag, p.last_modified));
            }
            Answer::New(p, feed) => {
                items.extend(new_items(lib, site, &feed, &shown, &have, site.last_fetched.is_none(), now));
                fresh.insert(site.id.clone(), (p.etag, p.last_modified));
            }
            Answer::Failed(e) => {
                failed += 1;
                problems.push(format!("{}: {e}.", site.title).replace("..", "."));
            }
        }
    }
    if failed == s.sites.len() {
        let why = format!("Couldn’t reach the sites you follow. {}", problems.join(" "));
        note_problem(files, &why)?;
        return Ok(SiteFeedsReport { ran: true, found: 0, problem: Some(why), failed: true });
    }
    let (found, sites) = change(files, |h| {
        for site in h.sites.iter_mut() {
            if fresh.contains_key(&site.id) {
                site.last_fetched = Some(now / 1000 * 1000);
            }
        }
        let n = merge(h, items, now);
        h.last_run = Some(now / 1000 * 1000);
        (n, h.sites.clone())
    })?;
    keep_validators(files, &sites, fresh)?;
    let problem = problems.join(" ");
    note_problem(files, &problem)?;
    Ok(SiteFeedsReport { ran: true, found, problem: (!problem.is_empty()).then_some(problem), failed: false })
}

/// What went wrong in this device's latest look, kept on this device ("" for nothing).
fn note_problem(files: &Files, problem: &str) -> Result<()> {
    let mut l = files.local();
    if l.feeds_problem == problem {
        return Ok(());
    }
    l.feeds_problem = problem.to_string();
    files.save_local(&l)
}

/// Whether a look is due: the first time, at the morning time each day (a phone leaves the first
/// two hours to a computer), and when the last look is [`REFRESH`] old.
pub fn is_due(files: &Files, now: i64, tz_min: i32, phone: bool) -> bool {
    let s = read(files);
    if s.sites.is_empty() {
        return false;
    }
    let Some(last) = s.last_run else { return true };
    let due = files.state().last_morning(now, tz_min);
    let morning = last < due && !(phone && now < due + 2 * time::HOUR_MS);
    morning || now - last >= REFRESH
}

// ---- feedback ----

/// Not for Me: off the list (and never offered again).
pub fn dismiss(files: &Files, key: &str) -> Result<()> {
    change(files, |s| s.items.retain(|r| r.key != key))
}

/// Added to the library as `id`.
pub fn added(files: &Files, key: &str, id: &str) -> Result<()> {
    change(files, |s| {
        if let Some(r) = s.items.iter_mut().find(|r| r.key == key) {
            r.in_library = Some(id.to_string());
        }
    })
}

// ---- what the apps show ----

/// A site you follow, as the settings list it.
#[derive(Serialize, Clone, Debug, PartialEq, uniffi::Record)]
pub struct FollowedSiteView {
    pub id: String,
    pub title: String,
    pub site_url: String,
    pub feed_url: String,
    /// "retractionwatch.com"
    pub host: String,
    pub last_fetched: Option<i64>,
}

/// A post in "From the sites you follow".
#[derive(Serialize, Clone, Debug, PartialEq, uniffi::Record)]
pub struct SiteItemView {
    pub key: String,
    pub title: String,
    /// the site's title
    pub site: String,
    pub site_id: String,
    /// the post's address (open in the browser; Add adds it as a web page when it has no DOI)
    pub link: String,
    pub date: String,
    /// "Published 24 Dec (yesterday)"
    pub published: Option<String>,
    pub authors: Vec<String>,
    /// "Jane Doe · Retraction Watch"
    pub byline: String,
    /// the post's first lines, about 300 characters
    pub summary: String,
    /// a DOI: the post is a paper (Add adds it by its DOI)
    pub doi: String,
    pub in_library: Option<String>,
}

/// "From the sites you follow".
#[derive(Serialize, Clone, Debug, PartialEq, uniffi::Record)]
pub struct SiteFeedsView {
    /// sites are followed
    pub on: bool,
    pub sites: Vec<FollowedSiteView>,
    /// newest first
    pub items: Vec<SiteItemView>,
    /// "Retraction Watch, The Transmitter and 2 more · last 7 days"
    pub subtitle: String,
    pub last_run: Option<i64>,
    /// what went wrong in this device's latest look (orange, with Retry)
    pub problem: Option<String>,
}

pub fn site_view(x: &FollowedSite) -> FollowedSiteView {
    FollowedSiteView {
        id: x.id.clone(),
        title: x.title.clone(),
        site_url: if is_web_link(&x.site_url) { x.site_url.clone() } else { String::new() },
        feed_url: x.feed_url.clone(),
        host: host_of(if x.site_url.is_empty() { &x.feed_url } else { &x.site_url }),
        last_fetched: x.last_fetched,
    }
}

fn names(sites: &[FollowedSite]) -> String {
    let t: Vec<String> = sites.iter().map(|x| x.title.clone()).collect();
    match t.len() {
        0 => String::new(),
        1..=3 => super::journals::and_list(&t),
        n => format!("{} and {} more", t[..2].join(", "), n - 2),
    }
}

pub fn view(s: &FeedsState, local_problem: Option<&str>, now: i64, tz_min: i32) -> SiteFeedsView {
    let items: Vec<SiteItemView> = s
        .items
        .iter()
        .map(|r| {
            // the local date it was posted on
            let local_date = match r.published {
                Some(p) => {
                    let (y, m, d) = time::civil(time::local_day(p, tz_min));
                    format!("{y:04}-{m:02}-{d:02}")
                }
                None => r.date.clone(),
            };
            let who = match r.authors.first() {
                Some(a) if r.authors.len() > 2 => format!("{a} et al."),
                Some(a) if r.authors.len() == 2 => format!("{a} and {}", r.authors[1]),
                Some(a) => a.clone(),
                None => String::new(),
            };
            SiteItemView {
                key: r.key.clone(),
                title: r.title.clone(),
                site: r.site.clone(),
                site_id: r.site_id.clone(),
                // (an older build kept any link a feed gave)
                link: if is_web_link(&r.link) { r.link.clone() } else { String::new() },
                published: if local_date.is_empty() { None } else { time::published_label(&local_date, now, tz_min) },
                date: local_date,
                authors: r.authors.clone(),
                byline: [who, r.site.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
                summary: r.summary.clone(),
                doi: r.doi.clone(),
                in_library: r.in_library.clone(),
            }
        })
        .collect();
    SiteFeedsView {
        on: !s.sites.is_empty(),
        sites: s.sites.iter().map(site_view).collect(),
        items,
        subtitle: [names(&s.sites), if s.sites.is_empty() { String::new() } else { format!("last {WINDOW_DAYS} days") }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
        last_run: s.last_run,
        problem: local_problem.filter(|p| !p.is_empty()).map(str::to_string),
    }
}

// ---- the handle ----

/// The sites you follow on one library (all apps: UniFFI for Apple and Android, directly from the
/// desktop app's Rust).
#[derive(uniffi::Object)]
pub struct SiteFeeds {
    lib: Arc<Library>,
    files: Files,
    lock: Mutex<()>,
    running: AtomicBool,
}

impl SiteFeeds {
    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn state(&self) -> FeedsState {
        read(&self.files)
    }

    /// Looks with this fetcher (the tests' recorded answers).
    pub fn run_with(&self, fetcher: &dyn Fetcher, now_ms: i64) -> Result<SiteFeedsReport> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(SiteFeedsReport::default());
        }
        let r = run(Some(&self.lib), &self.files, fetcher, now_ms);
        self.running.store(false, Ordering::SeqCst);
        r
    }

    pub fn find_with(&self, fetcher: &dyn Fetcher, address: &str) -> Result<FeedPreview> {
        let f = find(fetcher, address).map_err(CoreError::Invalid)?;
        let key = webmeta::url_key(&f.feed_url);
        let followed = self.state().sites.iter().any(|x| webmeta::url_key(&x.feed_url) == key);
        Ok(preview(&f, followed))
    }

    pub fn follow_with(&self, fetcher: &dyn Fetcher, address: &str, now_ms: i64) -> Result<FeedPreview> {
        let _g = self.lock.lock().unwrap();
        follow(Some(&self.lib), &self.files, fetcher, address, now_ms).map_err(CoreError::Invalid)
    }
}

#[uniffi::export]
impl SiteFeeds {
    /// `library_dir`: the library folder; `local_dir`: this app's own folder (as for NewForYou).
    #[uniffi::constructor]
    pub fn new(library: Arc<Library>, library_dir: String, local_dir: String) -> Arc<Self> {
        Arc::new(SiteFeeds { lib: library, files: Files::new(library_dir, local_dir), lock: Mutex::new(()), running: AtomicBool::new(false) })
    }

    pub fn view(&self, now_ms: i64, tz_min: i32) -> SiteFeedsView {
        let local = self.files.local();
        view(&self.state(), Some(local.feeds_problem.as_str()), now_ms, tz_min)
    }

    /// The sites you follow (for the settings).
    pub fn followed_feeds(&self) -> Vec<FollowedSiteView> {
        self.state().sites.iter().map(site_view).collect()
    }

    /// Finds the feed at a site's or a feed's address, to show before following it (blocking:
    /// network, a few seconds). The error says why there is none ("No feed found at that address.").
    pub fn find_feed(&self, address: String) -> Result<FeedPreview> {
        self.find_with(&NetFetcher, &address)
    }

    /// Follows the feed at a site's or a feed's address (blocking: network); its latest posts are
    /// in the list at once.
    pub fn follow_feed(&self, address: String, now_ms: i64) -> Result<FeedPreview> {
        self.follow_with(&NetFetcher, &address, now_ms)
    }

    pub fn unfollow_feed(&self, id: String) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        unfollow(&self.files, &id)
    }

    /// `phone`: leave the first two hours after the morning time to a computer.
    pub fn is_due(&self, now_ms: i64, tz_min: i32, phone: bool) -> bool {
        is_due(&self.files, now_ms, tz_min, phone)
    }

    /// Looks at every site now (blocking: network, a few seconds).
    pub fn run(&self, now_ms: i64) -> Result<SiteFeedsReport> {
        self.run_with(&NetFetcher, now_ms)
    }

    pub fn dismiss(&self, key: String) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        dismiss(&self.files, &key)
    }

    pub fn added(&self, key: String, id: String) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        added(&self.files, &key, &id)
    }

    /// A post with a DOI as a paper's details, to add it by its DOI (the lookup falls back on
    /// them). None for a post without one: add its link as a web page.
    pub fn item_meta(&self, key: String) -> Option<PaperMeta> {
        self.state().items.into_iter().find(|r| r.key == key && !r.doi.is_empty()).map(|r| PaperMeta {
            title: r.title,
            authors: r.authors,
            date: r.date,
            journal: r.site,
            doi: r.doi,
            url: r.link,
            abstract_text: r.summary,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    //! Feeds read from fixtures (testdata/feeds: shaped like real ones, Dec 2026), discovery from
    //! pages, and follows and looks on recorded answers (no network).

    use super::*;

    #[test]
    fn private_feeds_are_not_followed() {
        for private in ["https://example.substack.com/feed?token=abc123", "https://user:pw@blog.example.org/rss",
                        "https://www.patreon.com/rss/lab?auth=xyz", "https://a.org/feed.xml?x=1&api_key=k", "https://a.org/f?access_token=t",
                        "https://api.substack.com/feed/podcast/1234567/private/0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b.rss",
                        "https://feeds.example.fm/members/9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"] {
            assert!(super::has_credentials(private), "{private}");
        }
        for public in ["https://www.nature.com/nature.rss", "https://a.org/feed?page=2&format=rss", "https://a.org/@lab/feed", "https://keyword.org/rss",
                       "https://feeds.acast.com/public/shows/5e7b5c2f8e3a1b0012345678", "https://blog.example.org/private-practice/feed",
                       "https://a.org/2026/12/a-very-long-post-title-about-microglia-and-sleep/feed",
                       "https://a.org/category/2026-the-year-in-neuroscience-research-reviewed/feed"] {
            assert!(!super::has_credentials(public), "{public}");
        }
    }

    const RSS2: &str = include_str!("testdata/feeds/rss2.xml");
    const RDF: &str = include_str!("testdata/feeds/rdf.xml");
    const ATOM: &str = include_str!("testdata/feeds/atom.xml");
    const BROKEN: &str = include_str!("testdata/feeds/broken.xml");
    const PAGE: &str = include_str!("testdata/feeds/page.html");
    const PAGE_NOLINK: &str = include_str!("testdata/feeds/page-nolink.html");

    const LAB: &str = "https://labnotes.example.org/feed.xml";
    const SCIENCE: &str = "https://www.science.org/rss/news_current.xml";
    const GLIA: &str = "https://glia.example.com/atom.xml";

    /// 2026-12-25T08:00:00Z
    const NOW: i64 = 1_798_185_600_000;
    const CET: i32 = 60;

    fn at(iso: &str) -> i64 {
        time::parse_iso8601(iso).unwrap()
    }

    /// Recorded answers by address, with an ETag each; a 304 when it is given back. `fail`: how
    /// many more times an address doesn't answer.
    struct Net {
        pages: Mutex<HashMap<String, (String, String)>>,
        fail: Mutex<HashMap<String, u32>>,
        calls: Mutex<Vec<String>>,
        /// the ETags asked with, by address
        given: Mutex<Vec<(String, String)>>,
    }

    impl Net {
        fn new() -> Net {
            let mut pages = HashMap::new();
            for (u, body) in [
                ("https://labnotes.example.org", PAGE),
                (LAB, RSS2),
                (SCIENCE, RDF),
                ("https://glia.example.com", PAGE_NOLINK),
                (GLIA, ATOM),
                ("https://nofeed.example.net", PAGE_NOLINK),
                ("https://broken.example.org/feed", BROKEN),
            ] {
                pages.insert(u.to_string(), (body.to_string(), format!("\"{}-v1\"", u.len())));
            }
            Net { pages: Mutex::new(pages), fail: Mutex::new(HashMap::new()), calls: Mutex::new(vec![]), given: Mutex::new(vec![]) }
        }

        fn set(&self, url: &str, body: &str, etag: &str) {
            self.pages.lock().unwrap().insert(url.into(), (body.into(), etag.into()));
        }

        fn calls(&self, url: &str) -> usize {
            self.calls.lock().unwrap().iter().filter(|c| *c == url).count()
        }
    }

    impl Fetcher for Net {
        fn fetch(&self, url: &str, etag: &str, _last_modified: &str, _limit: Duration) -> Result<ConditionalPage> {
            self.calls.lock().unwrap().push(url.to_string());
            self.given.lock().unwrap().push((url.to_string(), etag.to_string()));
            if let Some(n) = self.fail.lock().unwrap().get_mut(url) {
                if *n > 0 {
                    *n -= 1;
                    return Err(CoreError::Network(format!("{} didn't answer in time", host_of(url))));
                }
            }
            match self.pages.lock().unwrap().get(url) {
                Some((_, tag)) if !etag.is_empty() && etag == tag => Ok(ConditionalPage { url: url.into(), not_modified: true, etag: tag.clone(), ..Default::default() }),
                Some((body, tag)) => Ok(ConditionalPage { url: url.into(), body: body.as_bytes().to_vec(), etag: tag.clone(), content_type: "application/xml".into(), ..Default::default() }),
                None => Err(CoreError::Network(format!("{} answered HTTP 404", host_of(url)))),
            }
        }
    }

    fn setup() -> (Arc<SiteFeeds>, Files) {
        let root = std::env::temp_dir().join(format!("lunta-feeds-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let cache = root.parent().unwrap().join(format!("{}-cache", root.file_name().unwrap().to_string_lossy()));
        let lib = Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), "test".into()).unwrap();
        let local = root.join("local");
        let h = SiteFeeds::new(lib, root.to_string_lossy().into(), local.to_string_lossy().into());
        let files = Files::new(&root, &local);
        (h, files)
    }

    #[test]
    fn reads_rss2() {
        let f = parse_feed(RSS2.as_bytes(), LAB).unwrap();
        assert_eq!(f.title, "Lab Notes");
        // the channel's <link>, not the atom:link before it
        assert_eq!(f.site_url, "https://labnotes.example.org/");
        let titles: Vec<&str> = f.entries.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["A new way to clear tissue", "Notes on a preprint about microglia", "Our lab retreat", "Welcome to the blog"]);
        let clearing = &f.entries[0];
        assert_eq!(clearing.published, Some(at("2026-12-22T09:00:00Z")));
        assert_eq!(clearing.date, "2026-12-22");
        assert_eq!(clearing.authors, ["Jane Doe", "Sam Lee"]);
        assert_eq!(clearing.doi, "");
        // the style block and the tags are out, cut at a word near 300 characters
        assert!(clearing.summary.starts_with("This post describes how we clear whole mouse brains"), "{}", clearing.summary);
        assert!(!clearing.summary.contains("font-size") && !clearing.summary.contains('<'));
        assert!(clearing.summary.ends_with('…') && clearing.summary.chars().count() <= SUMMARY_CHARS + 1);
        // a doi.org link: a paper
        let preprint = &f.entries[1];
        assert_eq!(preprint.doi, "10.1101/2026.12.18.623456");
        assert_eq!(preprint.authors, ["Jane Doe"]);
        assert_eq!(preprint.summary, "We read the new preprint on microglia & synapses.");
    }

    #[test]
    fn reads_rdf_with_dois() {
        let f = parse_feed(RDF.as_bytes(), SCIENCE).unwrap();
        assert_eq!(f.title, "Latest News from Science Magazine");
        assert_eq!(f.site_url, "https://www.science.org");
        assert_eq!(f.entries.len(), 3);
        let e = &f.entries[0];
        assert_eq!(e.title, "AI medical advice can turn dangerous when patients push back");
        assert_eq!(e.link, "https://www.science.org/content/article/ai-medical-advice-can-turn-dangerous-when-patients-push-back");
        // dc:date across three lines
        assert_eq!(e.published, Some(at("2026-12-24T02:00:00Z")));
        assert_eq!(e.doi, "10.1126/science.zdu3tv8");
        assert_eq!(e.authors, ["Tom Howarth"]);
        // dc:identifier; a date alone; the item's rdf:about
        assert_eq!(f.entries[1].doi, "10.1126/science.ze6ipml");
        assert_eq!(f.entries[1].published, Some(at("2026-12-23T00:00:00Z")));
        assert_eq!(f.entries[2].doi, "10.1126/science.zpne44r");
        assert_eq!(f.entries[2].published, Some(at("2026-12-20T14:00:00Z")));
        assert_eq!(f.entries[2].summary, "Scientists listen to a lake.");
    }

    #[test]
    fn reads_atom() {
        let f = parse_feed(ATOM.as_bytes(), GLIA).unwrap();
        assert_eq!(f.site_url, "https://glia.example.com/");
        let found = Found { feed_url: GLIA.into(), feed: f.clone(), page: ConditionalPage::default() };
        assert_eq!(preview(&found, false).title, "The Glia Blog");
        // newest first: the second has only an updated date
        assert_eq!(f.entries[0].title, "Reading list for the holidays");
        assert_eq!(f.entries[0].published, Some(at("2026-12-24T08:00:00Z")));
        // a blog post linking a paper isn't the paper
        assert_eq!(f.entries[0].doi, "");
        let e = &f.entries[1];
        assert_eq!(e.title, "Astrocytes & sleep");
        assert_eq!(e.link, "https://glia.example.com/posts/astrocytes-sleep/");
        assert_eq!(e.published, Some(at("2026-12-23T08:30:00Z")));
        assert_eq!(e.authors, ["Ana Ruiz"]);
        assert_eq!(e.summary, "Why astrocytes might keep the score of how long we have been awake.");
    }

    #[test]
    fn not_feeds() {
        assert_eq!(parse_feed(BROKEN.as_bytes(), "https://broken.example.org/feed"), None);
        assert_eq!(parse_feed(PAGE.as_bytes(), "https://labnotes.example.org"), None);
        assert_eq!(parse_feed(b"", "https://x.org"), None);
        assert_eq!(parse_feed(br#"{"version":"https://jsonfeed.org/version/1.1"}"#, "https://x.org"), None);
    }

    #[test]
    fn dates() {
        assert_eq!(parse_date("Wed, 24 Dec 2026 10:00:00 GMT"), Some(at("2026-12-24T10:00:00Z")));
        assert_eq!(parse_date("24 Dec 2026 10:00 +0100"), Some(at("2026-12-24T09:00:00Z")));
        assert_eq!(parse_date("Wed, 2 Dec 2026 10:00:00 EST"), Some(at("2026-12-02T15:00:00Z")));
        assert_eq!(parse_date("2026-12-24T10:00:00.000+01:00"), Some(at("2026-12-24T09:00:00Z")));
        assert_eq!(parse_date("2026-12-24T10:00Z"), Some(at("2026-12-24T10:00:00Z")));
        assert_eq!(parse_date("2026-12-24"), Some(at("2026-12-24T00:00:00Z")));
        assert_eq!(parse_date("someday"), None);
        assert_eq!(parse_date(""), None);
    }

    #[test]
    fn addresses() {
        assert_eq!(normalize_address(" labnotes.example.org "), Some("https://labnotes.example.org".into()));
        assert_eq!(normalize_address("feed://glia.example.com/atom.xml"), Some("https://glia.example.com/atom.xml".into()));
        assert_eq!(normalize_address("http://x.org/blog"), Some("http://x.org/blog".into()));
        assert_eq!(normalize_address("not an address"), None);
        assert_eq!(normalize_address("localhost"), None);
        let c = common_candidates("https://x.org/blog/");
        assert_eq!(c[0], "https://x.org/blog/feed");
        assert!(c.contains(&"https://x.org/index.xml".to_string()));
    }

    #[test]
    fn finds_the_feed_a_page_names() {
        let net = Net::new();
        assert_eq!(feed_links(PAGE, "https://labnotes.example.org"), ["https://labnotes.example.org/feed.xml", "https://labnotes.example.org/comments/feed/"]);
        let f = find(&net, "labnotes.example.org").unwrap();
        assert_eq!(f.feed_url, LAB);
        assert_eq!(preview(&f, false).title, "Lab Notes");
        assert_eq!(preview(&f, false).posts, 4);
        assert_eq!(preview(&f, false).latest, "A new way to clear tissue");
        // (the comments feed wasn't asked for)
        assert_eq!(net.calls("https://labnotes.example.org/comments/feed/"), 0);
        // a feed's own address
        assert_eq!(find(&net, SCIENCE).unwrap().feed_url, SCIENCE);
    }

    #[test]
    fn finds_the_feed_in_the_usual_places() {
        let net = Net::new();
        let f = find(&net, "https://glia.example.com").unwrap();
        assert_eq!(f.feed_url, GLIA);
        assert_eq!(net.calls("https://glia.example.com/feed"), 1);
        // no feed anywhere; a broken one isn't one
        assert_eq!(find(&net, "nofeed.example.net").err().as_deref(), Some(NO_FEED));
        assert_eq!(find(&net, "https://broken.example.org/feed").err().as_deref(), Some(NO_FEED));
        assert!(find(&net, "unknown.example.org").is_err());
        assert_eq!(find(&net, "two words").err().as_deref(), Some("That isn’t a web address."));
    }

    #[test]
    fn follows_and_looks() {
        let (h, files) = setup();
        let net = Net::new();
        assert!(!is_due(&files, NOW, CET, false));
        let p = h.follow_with(&net, "labnotes.example.org", NOW).unwrap();
        assert_eq!((p.title.as_str(), p.feed_url.as_str(), p.followed), ("Lab Notes", LAB, false));
        // again: the same site, followed already
        assert!(h.follow_with(&net, LAB, NOW).unwrap().followed);
        let s = h.state();
        assert_eq!(s.sites.len(), 1);
        assert_eq!(files.local().feed_validators.values().next().unwrap().etag, format!("\"{}-v1\"", LAB.len()));
        // the week's two and, on the first look, the latest older one; not the oldest
        let titles: Vec<&str> = s.items.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["A new way to clear tissue", "Notes on a preprint about microglia", "Our lab retreat"]);
        assert!(s.items[2].first_look);
        assert_eq!(s.items[1].key, "10.1101/2026.12.18.623456");
        assert_eq!(s.items[0].key, "url:labnotes.example.org/2026/12/22/clearing");

        // a look: the feed hasn't changed (304)
        assert!(is_due(&files, NOW, CET, false));
        let r = h.run_with(&net, NOW + 60_000).unwrap();
        assert_eq!((r.ran, r.found, r.failed, r.problem.clone()), (true, 0, false, None));
        assert_eq!(h.state().items.len(), 3);
        assert!(!is_due(&files, NOW + 120_000, CET, false));
        assert!(is_due(&files, NOW + 60_000 + REFRESH, CET, false));

        // another site, by its feed's address; the list newest first across sites
        h.follow_with(&net, SCIENCE, NOW).unwrap();
        let v = h.view(NOW, CET);
        assert_eq!(v.sites.len(), 2);
        assert_eq!(v.sites[1].host, "science.org");
        assert_eq!(v.items[0].title, "AI medical advice can turn dangerous when patients push back");
        assert_eq!(v.items[0].byline, "Tom Howarth · Latest News from Science Magazine");
        assert_eq!(v.items[0].published.as_deref(), Some("Published 24 Dec (yesterday)"));
        assert_eq!(v.items[1].title, "The closest known relative of dinosaurs was a fierce nighttime hunter");
        assert_eq!(v.subtitle, "Lab Notes and Latest News from Science Magazine · last 7 days");
        // a post with a DOI is added as a paper; one without, by its link
        assert_eq!(h.item_meta(v.items[0].key.clone()).unwrap().doi, "10.1126/science.zdu3tv8");
        assert_eq!(h.item_meta("url:labnotes.example.org/2026/12/22/clearing".into()), None);

        // Not for Me: gone, and not offered again when the feed changes
        h.dismiss("10.1126/science.zdu3tv8".into()).unwrap();
        h.added("url:labnotes.example.org/2026/12/22/clearing".into(), "P1".into()).unwrap();
        let newer = RSS2.replace(
            "<generator>Jekyll v3.10.0</generator>",
            "<generator>Jekyll v3.10.0</generator><item><title>Christmas at the lab</title><link>https://labnotes.example.org/2026/12/24/christmas/</link><pubDate>Thu, 24 Dec 2026 18:00:00 GMT</pubDate></item>",
        );
        net.set(LAB, &newer, "\"v2\"");
        let r = h.run_with(&net, NOW + REFRESH).unwrap();
        assert_eq!(r.found, 1);
        let s = h.state();
        assert_eq!(s.items[0].title, "Christmas at the lab");
        assert!(!s.items.iter().any(|r| r.key == "10.1126/science.zdu3tv8"));
        assert_eq!(s.items.iter().find(|r| r.key == "url:labnotes.example.org/2026/12/22/clearing").unwrap().in_library.as_deref(), Some("P1"));
        assert_eq!(files.local().feed_validators[&s.sites[0].id].etag, "\"v2\"");

        // a week on: past the window (the first look's too)
        let r = h.run_with(&net, NOW + 8 * time::DAY_MS).unwrap();
        assert_eq!(r.found, 0);
        assert!(h.state().items.is_empty());

        // unfollowed: its posts go with it
        let id = h.followed_feeds()[0].id.clone();
        h.unfollow_feed(id).unwrap();
        assert_eq!(h.followed_feeds().len(), 1);
    }

    #[test]
    fn validators_are_kept_on_this_device() {
        let (h, files) = setup();
        let net = Net::new();
        h.follow_with(&net, LAB, NOW).unwrap();
        let tag = format!("\"{}-v1\"", LAB.len());
        // not in the synced file
        let synced = std::fs::read_to_string(files.library.join(FILE)).unwrap();
        assert!(!synced.contains(&tag) && !synced.contains("etag") && !synced.contains("lastModified"), "{synced}");
        // and still asked with: the feed answers 304
        net.given.lock().unwrap().clear();
        h.run_with(&net, NOW + 60_000).unwrap();
        assert_eq!(net.given.lock().unwrap().as_slice(), [(LAB.to_string(), tag.clone())]);
        // another device has none of this one's
        let elsewhere = Files::new(&files.library, files.library.join("other-device"));
        assert!(elsewhere.local().feed_validators.is_empty());

        // a file an earlier build wrote, with the validators in it: used, then out of the file
        let id = h.state().sites[0].id.clone();
        let mut l = files.local();
        l.feed_validators.clear();
        files.save_local(&l).unwrap();
        let old = synced.replacen(&format!("\"id\": \"{id}\","), &format!("\"id\": \"{id}\", \"etag\": \"\\\"old\\\"\", \"lastModified\": \"Fri, 25 Dec 2026 10:00:00 GMT\","), 1);
        assert_ne!(old, synced);
        std::fs::write(files.library.join(FILE), &old).unwrap();
        assert_eq!(h.state().sites[0].etag, "\"old\"");
        net.given.lock().unwrap().clear();
        h.run_with(&net, NOW + REFRESH).unwrap();
        assert_eq!(net.given.lock().unwrap()[0].1, "\"old\"");
        let synced = std::fs::read_to_string(files.library.join(FILE)).unwrap();
        assert!(!synced.contains("old") && !synced.contains("etag"), "{synced}");
        assert_eq!(files.local().feed_validators[&id].etag, tag);
        // unfollowed: forgotten here too
        h.unfollow_feed(id).unwrap();
        assert!(files.local().feed_validators.is_empty());
    }

    #[test]
    fn only_web_links_are_opened() {
        let feed = r#"<rss><channel><title>X</title><link>javascript:alert(1)</link>
            <item><title>A</title><link>mailto:lab@x.org</link></item>
            <item><title>B</title><link>data:text/html,&lt;script&gt;alert(1)&lt;/script&gt;</link></item>
            <item><title>C</title><link>lunta://open?id=1</link></item>
            <item><title>D</title><link>file:///etc/passwd</link></item>
            <item><title>E</title><link>/posts/e</link></item>
            <item><title>F</title><link>HTTPS://x.org/posts/f</link></item></channel></rss>"#;
        let f = parse_feed(feed.as_bytes(), "https://x.org/feed").unwrap();
        let got: Vec<(&str, &str)> = f.entries.iter().map(|e| (e.title.as_str(), e.link.as_str())).collect();
        assert_eq!(got, [("E", "https://x.org/posts/e"), ("F", "HTTPS://x.org/posts/f")]);
        assert_eq!(f.site_url, "https://x.org");
        // a post kept by an earlier build: shown, not opened
        let s = FeedsState {
            sites: vec![FollowedSite { id: "S".into(), title: "X".into(), site_url: "javascript:alert(1)".into(), feed_url: "https://x.org/feed".into(), ..Default::default() }],
            items: vec![SiteItem { key: "url:a".into(), site_id: "S".into(), title: "A".into(), link: "data:text/html,hi".into(), ..Default::default() }],
            ..Default::default()
        };
        let v = view(&s, None, NOW, CET);
        assert_eq!((v.items[0].link.as_str(), v.sites[0].site_url.as_str()), ("", ""));
    }

    #[test]
    fn a_slow_site_is_asked_again() {
        let (h, files) = setup();
        let net = Net::new();
        h.follow_with(&net, LAB, NOW).unwrap();
        h.follow_with(&net, SCIENCE, NOW).unwrap();
        // once: asked again, no problem
        net.fail.lock().unwrap().insert(LAB.into(), 1);
        let r = h.run_with(&net, NOW + 60_000).unwrap();
        assert_eq!((r.failed, r.problem.clone()), (false, None));
        // twice: only that site is said
        net.fail.lock().unwrap().insert(LAB.into(), 2);
        let r = h.run_with(&net, NOW + 120_000).unwrap();
        assert!(!r.failed);
        assert_eq!(r.problem.as_deref(), Some("Lab Notes: labnotes.example.org didn't answer in time."));
        assert_eq!(h.view(NOW, CET).problem.as_deref(), Some("Lab Notes: labnotes.example.org didn't answer in time."));
        // none answers: the list is as it was, and the look is still due
        net.fail.lock().unwrap().insert(LAB.into(), 2);
        net.fail.lock().unwrap().insert(SCIENCE.into(), 2);
        let before = h.state();
        let r = h.run_with(&net, NOW + REFRESH + 180_000).unwrap();
        assert!(r.failed);
        assert_eq!(h.state(), before);
        assert!(is_due(&files, NOW + REFRESH + 200_000, CET, false));
        // fine again: the problem goes
        h.run_with(&net, NOW + REFRESH + 240_000).unwrap();
        assert_eq!(h.view(NOW, CET).problem, None);
    }

    #[test]
    fn keeps_what_a_newer_app_wrote() {
        let (h, files) = setup();
        let net = Net::new();
        h.follow_with(&net, LAB, NOW).unwrap();
        let p = files.library.join(FILE);
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        v["future"] = Value::from(1);
        v["sites"][0]["color"] = Value::from("teal");
        std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
        h.dismiss("nothing".into()).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["future"], 1);
        assert_eq!(v["sites"][0]["color"], "teal");
        assert!(v["sites"][0]["added"].as_str().unwrap().ends_with('Z'));
    }

    #[test]
    fn a_file_still_syncing_is_not_written_over() {
        let (h, files) = setup();
        let net = Net::new();
        h.follow_with(&net, LAB, NOW).unwrap();
        let p = files.library.join(FILE);
        let id = h.state().sites[0].id.clone();
        // half-synced: nothing written, the sites stay
        let whole = std::fs::read_to_string(&p).unwrap();
        let half = &whole[..whole.len() / 2];
        std::fs::write(&p, half).unwrap();
        assert!(h.unfollow_feed(id.clone()).is_err());
        assert!(h.dismiss("x".into()).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), half);
        // only an iCloud placeholder here: not made anew with no sites
        std::fs::remove_file(&p).unwrap();
        std::fs::write(files.library.join(format!(".{FILE}.icloud")), b"").unwrap();
        assert!(h.unfollow_feed(id.clone()).is_err());
        assert!(!p.exists());
        // truly none: a follow makes it
        std::fs::remove_file(files.library.join(format!(".{FILE}.icloud"))).unwrap();
        h.follow_with(&net, LAB, NOW).unwrap();
        assert_eq!(h.state().sites.len(), 1);
    }
}
