//! bioRxiv / medRxiv preprints through their official API (mirrors `BioRxiv.swift`).
//!
//! The servers' article pages and PDFs sit behind a bot check that only a browser passes (the
//! browser extension can read them; the app doesn't try). What apps may use: `api.biorxiv.org`
//! (`/details/{server}/{doi}`: one entry per version, with the licence and the address of the
//! version's JATS XML) and the XML itself, whose figures are served next to it
//! (`…/{doi suffix}/F1.large.jpg` for the figure with `hwp:id="F1"`, `T1.large.jpg` for a table,
//! `embed/graphic-2.gif` for an equation's graphic, `embed/inline-graphic-1.gif` inline).
//!
//! The site may answer "too many requests" (HTTP 429; seen after about fifteen quick requests
//! from curl, not from the apps' clients, which keep their connection): images are fetched a few
//! at a time, figures and tables first, then display equations, then inline ones, and no more
//! once it answers 429. Then Europe PMC's copy is used if it is the same version (Europe PMC has
//! many of these preprints, with figures it serves without a limit); else an equation whose image
//! wasn't downloaded says so in the text ("[equation]"), and a figure keeps its caption.

use super::net::{self, sniff, Response};
use super::resolver::{AssetLocator, Source};
use super::{fail, Options, PaperMeta, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// A GET returning the response whatever its status (tests pass recorded answers).
pub type Fetch<'a> = &'a (dyn Fn(&str) -> Result<Response> + Sync);

/// A bioRxiv / medRxiv DOI: 10.1101/ with a date-numbered ("2025.06.26.661135") or, before
/// December 2019, six-digit ("657197") suffix, or 10.64898/ (bioRxiv's since 2025). Not Cold
/// Spring Harbor's journals ("10.1101/gr.275224.120").
pub fn is_biorxiv_doi(doi: &str) -> bool {
    crate::metadata::is_biorxiv_doi(doi)
}

/// The version a bioRxiv / medRxiv link or DOI names ("…/2025.06.26.661135v1.full" → 1).
pub fn version_in(s: &str) -> Option<u32> {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)10\.(?:1101|64898)/[\d.]+v(\d+)").unwrap())
        .captures(s)
        .and_then(|c| c[1].parse().ok())
}

/// The servers to ask, likelier first (a medRxiv DOI's last part has eight digits).
fn servers(doi: &str) -> [&'static str; 2] {
    if crate::metadata::preprint_server(doi) == "medRxiv" {
        ["medrxiv", "biorxiv"]
    } else {
        ["biorxiv", "medrxiv"]
    }
}

/// The entry for `version` (else the latest) of a `/details` answer.
pub fn pick(details: &Value, version: Option<u32>) -> Option<Value> {
    let entries = details.get("collection")?.as_array()?;
    let v = |e: &Value| -> u32 {
        match e.get("version") {
            Some(Value::String(s)) => s.parse().unwrap_or(0),
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
            _ => 0,
        }
    };
    if let Some(want) = version {
        if let Some(e) = entries.iter().find(|e| v(e) == want) {
            return Some(e.clone());
        }
    }
    entries.iter().max_by_key(|e| v(e)).cloned()
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

/// A licence code of the API as Lunta records licences (a Creative Commons licence's address).
pub fn license_url(code: &str) -> String {
    let c = code.trim().to_lowercase().replace('-', "_");
    let cc = |k: &str| format!("http://creativecommons.org/licenses/{k}/4.0/");
    match c.as_str() {
        "cc_by" => cc("by"),
        "cc_by_nc" => cc("by-nc"),
        "cc_by_nd" => cc("by-nd"),
        "cc_by_nc_nd" => cc("by-nc-nd"),
        "cc_by_sa" => cc("by-sa"),
        "cc_by_nc_sa" => cc("by-nc-sa"),
        "cc0" | "cc0_ng" => "http://creativecommons.org/publicdomain/zero/1.0/".into(),
        "" => String::new(),
        _ => "No reuse allowed without permission (all rights reserved)".into(),
    }
}

/// The paper's details from an API entry: title, authors ("Adduri, A. K." → "A. K. Adduri"),
/// the version's date, DOI, server, licence, abstract, the version's page.
pub fn meta(e: &Value) -> PaperMeta {
    let server = if s(e, "server").is_empty() { "bioRxiv".to_string() } else { s(e, "server") };
    let authors = s(e, "authors")
        .split(';')
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .map(|a| match a.split_once(", ") {
            Some((sur, given)) => format!("{} {}", given.trim(), sur.trim()),
            None => a,
        })
        .collect();
    let doi = s(e, "doi");
    let host = if server.eq_ignore_ascii_case("medrxiv") { "www.medrxiv.org" } else { "www.biorxiv.org" };
    let version = s(e, "version");
    PaperMeta {
        title: clean(&s(e, "title")),
        authors,
        date: s(e, "date"),
        doi: doi.clone(),
        journal: server,
        abstract_text: clean(&s(e, "abstract")),
        license: license_url(&s(e, "license")),
        url: if doi.is_empty() || version.is_empty() { String::new() } else { format!("https://{host}/content/{doi}v{version}") },
        ..Default::default()
    }
}

/// The API's text without its markers for small capitals and the like ("SO_SCPLOWTATEC_SCPLOW"
/// → "STATE").
fn clean(t: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"[OC]_(?:SCPLOW|FIGEXPANSION|FIG|LINKOUT|TBLEXPANSION|TBL|LIST|LI)").unwrap());
    re.replace_all(t, "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where the version's XML is served without a redirect, and the folder of its figures:
/// "https://www.biorxiv.org/content/early/2025/07/10/2025.06.26.661135.source.xml" →
/// ("https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135.source.xml",
/// "https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135").
pub fn locations(jatsxml: &str) -> Option<(String, String)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^https?://(www\.(biorxiv|medrxiv)\.org)/content/(?:(?:biorxiv|medrxiv)/)?(early/.+)\.source\.xml$").unwrap()
    });
    let c = re.captures(jatsxml.trim())?;
    let base = format!("https://{}/content/{}/{}", &c[1], &c[2], &c[3]);
    Some((format!("{base}.source.xml"), base))
}

/// What a graphic of the XML shows, in the order its images are fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A figure's or table's image.
    Figure,
    /// A display equation's.
    Equation,
    /// An inline formula's.
    Inline,
}

/// Every graphic of the XML with the address of its image: (href, kind, url), figures and
/// tables first, each kind in the order of the text. A figure's second graphic has no address
/// the site serves and is left out.
pub fn graphics(xml: &str, base: &str) -> Vec<(String, Kind, String)> {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| {
        Regex::new(r"<(/?)(fig|table-wrap|disp-formula|inline-formula|graphic|inline-graphic)\b([^>]*)>").unwrap()
    });
    static ATTRS: OnceLock<[Regex; 2]> = OnceLock::new();
    let [hwp_id, href_re] = ATTRS.get_or_init(|| {
        [Regex::new(r#"(?:^|\s)hwp:id\s*=\s*"([^"]*)""#).unwrap(), Regex::new(r#"(?:^|\s)xlink:href\s*=\s*"([^"]*)""#).unwrap()]
    });
    let attr = |a: &str, re: &Regex| re.captures(a).map(|c| c[1].to_string());
    // open containers: (name, hwp:id, a graphic of it taken)
    let mut stack: Vec<(String, String, bool)> = Vec::new();
    let mut out: Vec<(String, Kind, String)> = Vec::new();
    let mut seen = HashSet::new();
    for c in tag.captures_iter(xml) {
        let (close, name, attrs) = (&c[1] == "/", &c[2], &c[3]);
        if name != "graphic" && name != "inline-graphic" {
            if close {
                if let Some(i) = stack.iter().rposition(|x| x.0 == name) {
                    stack.truncate(i);
                }
            } else if !attrs.trim_end().ends_with('/') {
                stack.push((name.to_string(), attr(attrs, hwp_id).unwrap_or_default(), false));
            }
            continue;
        }
        if close {
            continue;
        }
        let Some(href) = attr(attrs, href_re).filter(|h| !h.is_empty()) else { continue };
        if !seen.insert(href.clone()) {
            continue;
        }
        let own = attr(attrs, hwp_id).unwrap_or_default();
        let formula = stack.iter().rev().find(|x| x.0 == "disp-formula" || x.0 == "inline-formula").map(|x| x.0.clone());
        let float = stack.iter_mut().rev().find(|x| x.0 == "fig" || x.0 == "table-wrap");
        match (float, formula) {
            (Some(f), None) => {
                if !f.2 && !f.1.is_empty() {
                    f.2 = true;
                    out.push((href, Kind::Figure, format!("{base}/{}.large.jpg", f.1)));
                }
            }
            (_, f) => {
                if own.is_empty() {
                    continue;
                }
                let kind = if name == "inline-graphic" || f.as_deref() == Some("inline-formula") { Kind::Inline } else { Kind::Equation };
                out.push((href, kind, format!("{base}/embed/{own}.gif")));
            }
        }
    }
    out.sort_by_key(|x| x.1);
    out
}

/// Images downloaded at a time.
pub const AT_A_TIME: usize = 4;

/// Downloads the images in order, [`AT_A_TIME`] at a time, until the site says "too many
/// requests": href → image data, and whether the site said so.
pub fn download(list: &[(String, Kind, String)], fetch: Fetch, o: &Options) -> (HashMap<String, Vec<u8>>, bool) {
    let mut got = HashMap::new();
    if !list.is_empty() {
        o.log(&format!("Downloading {} image(s) from the preprint server", list.len()));
    }
    for chunk in list.chunks(AT_A_TIME) {
        let answers = net::par_map(chunk, AT_A_TIME, |(_, _, url)| fetch(url).ok());
        let mut refused = false;
        for ((href, _, _), r) in chunk.iter().zip(answers) {
            match r {
                Some(r) if r.status == 429 => refused = true,
                Some(r) if (200..300).contains(&r.status) && super::images::is_image(&r.data) => {
                    got.insert(href.clone(), r.data);
                }
                _ => {}
            }
        }
        if refused {
            o.log("The preprint server allows no more downloads for now; the rest of the images are left out");
            return (got, true);
        }
    }
    (got, false)
}

/// The XML with each equation graphic that has no image replaced by a word saying so (else
/// the formula would simply be missing from the text).
pub fn mark_missing(xml: &str, list: &[(String, Kind, String)], got: &HashMap<String, Vec<u8>>) -> String {
    let missing: HashMap<&str, Kind> =
        list.iter().filter(|x| x.1 != Kind::Figure && !got.contains_key(&x.0)).map(|x| (x.0.as_str(), x.1)).collect();
    if missing.is_empty() {
        return xml.to_string();
    }
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r#"<(?:inline-)?graphic\b[^>]*\bxlink:href="([^"]*)"[^>]*/>"#).unwrap());
    tag.replace_all(xml, |c: &regex::Captures| match missing.get(&c[1]) {
        Some(Kind::Inline) => "<italic>[equation]</italic>".to_string(),
        Some(_) => "<italic>[Equation image not available]</italic>".to_string(),
        None => c[0].to_string(),
    })
    .into_owned()
}

/// The reading view's source for a bioRxiv / medRxiv DOI (`version`, else the latest): the
/// version's JATS XML with its images; when the site stops answering for images, Europe PMC's
/// copy of that version if it has one (its figures come without a limit), else the XML with the
/// images it got.
/// Words in the XML's body, without its headings: a new preprint's XML can have a body with nothing but an empty
/// "Main text" section (and a supplementary-material pointer) until bioRxiv has its full text.
pub fn body_words(xml: &str) -> usize {
    static TAG: OnceLock<Regex> = OnceLock::new();
    static TITLE: OnceLock<Regex> = OnceLock::new();
    let Some(start) = xml.find("<body") else { return 0 };
    let end = xml[start..].find("</body>").map_or(xml.len(), |e| start + e);
    let body = TITLE.get_or_init(|| Regex::new(r"(?s)<title\b[^>]*>.*?</title>").unwrap()).replace_all(&xml[start..end], " ");
    super::webpage::words(&TAG.get_or_init(|| Regex::new(r"<[^>]*>").unwrap()).replace_all(&body, " "))
}

pub fn source(doi: &str, version: Option<u32>, o: &Options) -> Result<Source> {
    let d = doi.to_string();
    let epmc = move |o: &Options| super::resolver::europe_pmc_by_query(&format!("DOI:\"{d}\""), &d, true, o);
    source_with(doi, version, &|u| net::fetch(u, None, 60.0), &epmc, o)
}

/// The version number Europe PMC's XML gives (`<article-version article-version-type="number">`).
pub fn xml_version(xml: &[u8]) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#"<article-version\b[^>]*article-version-type="number"[^>]*>\s*(\d+)\s*<"#).unwrap());
    let head = String::from_utf8_lossy(&xml[..xml.len().min(20_000)]).into_owned();
    re.captures(&head).map(|c| c[1].to_string())
}

/// `epmc`: Europe PMC's full text for the DOI.
pub fn source_with(doi: &str, version: Option<u32>, fetch: Fetch, epmc: &dyn Fn(&Options) -> Result<Source>, o: &Options) -> Result<Source> {
    o.log(&format!("Looking up {doi} at bioRxiv"));
    let mut entry = None;
    let mut versions = 0;
    let mut last = fail(format!("bioRxiv and medRxiv don't know {doi}"));
    for server in servers(doi) {
        let url = format!("https://api.biorxiv.org/details/{server}/{doi}");
        match fetch(&url) {
            Ok(r) if (200..300).contains(&r.status) => {
                let j: Value = serde_json::from_slice(&r.data).map_err(|e| fail(format!("api.biorxiv.org: {e}")))?;
                if let Some(e) = pick(&j, version) {
                    versions = j["collection"].as_array().map(|a| a.len()).unwrap_or(0);
                    entry = Some(e);
                    break;
                }
            }
            Ok(r) => last = fail(format!("api.biorxiv.org answered HTTP {}", r.status)),
            Err(e) => last = e,
        }
    }
    let Some(e) = entry else { return Err(last) };
    let mut m = meta(&e);
    let v = s(&e, "version");
    let server = m.journal.clone();

    let jatsxml = s(&e, "jatsxml");
    if jatsxml.is_empty() {
        return Err(fail(format!("{server} has no XML version of {doi}")));
    }
    let (direct, base) = locations(&jatsxml).unwrap_or_else(|| (jatsxml.clone(), jatsxml.trim_end_matches(".source.xml").to_string()));
    o.log(&format!("Downloading the XML of {doi} v{v} from {server}"));
    let mut xml = None;
    for u in [&direct, &jatsxml] {
        if let Ok(r) = fetch(u) {
            if (200..300).contains(&r.status) && sniff(&r.data) == "jats" {
                xml = Some(r.data);
                break;
            }
            if r.status == 429 {
                return Err(fail(format!("{server} allows no more downloads for now; try again in a few minutes.")));
            }
        }
        if direct == jatsxml {
            break;
        }
    }
    let Some(xml) = xml else { return Err(fail(format!("{server} returned no XML for {doi}"))) };
    let text = String::from_utf8_lossy(&xml).into_owned();
    if body_words(&text) < 250 {
        // a new preprint's XML can have a body with only an empty "Main text" section: then the PDF is used
        return Err(fail(format!("{server}'s XML of {doi} has only the abstract")));
    }
    let list = graphics(&text, &base);
    let (got, refused) = download(&list, fetch, o);
    if refused {
        // Europe PMC's copy of the same version: all its figures, no limit
        if let Ok(Source::Jats { data, assets, meta: their, label }) = epmc(o) {
            let same = match xml_version(&data) {
                Some(n) => n == v,
                None => versions == 1,
            };
            if same {
                o.log(&format!("Europe PMC has version {v} of {doi}"));
                let mut mm = m.clone();
                mm.merge(&their);
                return Ok(Source::Jats { data, assets, meta: mm, label });
            }
            o.log(&format!("Europe PMC's copy of {doi} isn't version {v}"));
        }
    }
    let text = mark_missing(&text, &list, &got);
    if m.url.is_empty() {
        m.url = format!("https://doi.org/{doi}");
    }
    Ok(Source::Jats { data: text.into_bytes(), assets: AssetLocator::Fetched(got), meta: m, label: format!("{server} XML (version {v})") })
}

#[cfg(test)]
mod tests;
