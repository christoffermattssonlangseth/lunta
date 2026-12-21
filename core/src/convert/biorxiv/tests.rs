//! Offline: recorded answers of api.biorxiv.org and a recorded bioRxiv XML (10.1101/657197, CC BY).

use super::*;
use crate::convert::resolver::Source;
use crate::convert::{build, fail, Options};
use std::sync::Mutex;

const TD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/convert/testdata/");

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{TD}{name}")).unwrap()
}

fn json(name: &str) -> Value {
    serde_json::from_slice(&fixture(name)).unwrap()
}

fn ok(data: Vec<u8>) -> Result<Response> {
    Ok(Response { data, status: 200, content_type: String::new() })
}

fn status(n: u16) -> Result<Response> {
    Ok(Response { data: b"Too Many Requests".to_vec(), status: n, content_type: "text/plain".into() })
}

fn jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(8, 8, image::Rgb([200, 30, 30]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
    out
}

fn no_epmc(_: &Options) -> Result<Source> {
    Err(fail("Europe PMC does not know it"))
}

#[test]
fn which_dois_and_versions() {
    for d in ["10.1101/2025.06.26.661135", "10.1101/657197", "10.1101/2020.04.14.20062463", "10.64898/2026.03.10.710790"] {
        assert!(is_biorxiv_doi(d), "{d}");
    }
    for d in ["10.1101/gr.275224.120", "10.1101/cshperspect.a000001", "10.1038/nature12373", "10.48550/arXiv.1706.03762"] {
        assert!(!is_biorxiv_doi(d), "{d}");
    }
    assert_eq!(version_in("https://www.biorxiv.org/content/10.1101/2025.06.26.661135v1.full"), Some(1));
    assert_eq!(version_in("https://www.medrxiv.org/content/10.1101/2020.04.14.20062463v2.full-text"), Some(2));
    assert_eq!(version_in("10.1101/657197v3"), Some(3));
    assert_eq!(version_in("10.1101/2025.06.26.661135"), None);
    // a link's version is kept; the DOI itself is without it
    assert_eq!(crate::convert::resolver::doi_in("https://www.biorxiv.org/content/10.1101/2025.06.26.661135v1.full").as_deref(), Some("10.1101/2025.06.26.661135"));
    let c = crate::convert::resolver::candidates("https://www.biorxiv.org/content/10.1101/2025.06.26.661135v1").unwrap();
    let labels: Vec<_> = c.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["bioRxiv XML for 10.1101/2025.06.26.661135", "Europe PMC full text for 10.1101/2025.06.26.661135"]);
    // other DOIs: as before
    let c = crate::convert::resolver::candidates("10.1101/gr.275224.120").unwrap();
    assert_eq!(c.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Europe PMC full text for 10.1101/gr.275224.120"]);
    assert_eq!(servers("10.1101/2020.04.14.20062463"), ["medrxiv", "biorxiv"]);
    assert_eq!(servers("10.1101/2025.06.26.661135"), ["biorxiv", "medrxiv"]);
}

#[test]
fn versions_and_details() {
    let d = json("biorxiv-661135-details.json");
    let latest = pick(&d, None).unwrap();
    assert_eq!(s(&latest, "version"), "2");
    assert_eq!(s(&latest, "jatsxml"), "https://www.biorxiv.org/content/early/2025/07/10/2025.06.26.661135.source.xml");
    let v1 = pick(&d, Some(1)).unwrap();
    assert_eq!(s(&v1, "date"), "2025-06-27");
    // a version it doesn't have: the latest
    assert_eq!(s(&pick(&d, Some(9)).unwrap(), "version"), "2");
    assert!(pick(&serde_json::json!({"messages": [{"status": "no posts found"}], "collection": []}), None).is_none());

    let m = meta(&latest);
    assert_eq!(m.title, "Predicting cellular responses to perturbation across diverse contexts with STATE");
    assert_eq!(m.authors.len(), 27);
    assert_eq!(m.authors[0], "A. K. Adduri");
    assert_eq!(m.authors[26], "Y. H. Roohani");
    assert_eq!(m.date, "2025-07-10");
    assert_eq!(m.doi, "10.1101/2025.06.26.661135");
    assert_eq!(m.journal, "bioRxiv");
    assert_eq!(m.license, "http://creativecommons.org/licenses/by/4.0/");
    assert_eq!(m.url, "https://www.biorxiv.org/content/10.1101/2025.06.26.661135v2");
    assert!(m.abstract_text.starts_with("Cellular responses"));
    assert!(m.abstract_text.contains("we introduce STATE, a transformer"), "{}", m.abstract_text);
    assert!(!m.abstract_text.contains("SCPLOW"));

    let med = meta(&pick(&json("medrxiv-20062463-details.json"), None).unwrap());
    assert_eq!(med.journal, "medRxiv");
    assert_eq!(med.license, "http://creativecommons.org/licenses/by-nc-nd/4.0/");
    assert_eq!(med.url, "https://www.medrxiv.org/content/10.1101/2020.04.14.20062463v2");
    assert_eq!(license_url("cc0"), "http://creativecommons.org/publicdomain/zero/1.0/");
    assert_eq!(license_url("none"), "No reuse allowed without permission (all rights reserved)");

    assert_eq!(
        locations("https://www.biorxiv.org/content/early/2025/07/10/2025.06.26.661135.source.xml").unwrap(),
        (
            "https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135.source.xml".to_string(),
            "https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135".to_string()
        )
    );
    assert_eq!(
        locations("https://www.medrxiv.org/content/early/2020/04/30/2020.04.14.20062463.source.xml").unwrap().1,
        "https://www.medrxiv.org/content/medrxiv/early/2020/04/30/2020.04.14.20062463"
    );
}

/// An excerpt of 10.1101/2025.06.26.661135v2 (CC BY): a figure, a display equation, an inline one.
const EQUATIONS: &str = r#"<article xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:hwp="org.highwire.hpp"><front><article-meta><title-group><article-title>STATE</article-title></title-group></article-meta></front><body><sec id="s1" hwp:id="sec-1"><title>Results</title><p hwp:id="p-13">we approximate <italic toggle="yes">X</italic> as
<disp-formula id="eqn1" hwp:id="disp-formula-1" hwp:rev-id="xref-disp-formula-1-1">
<graphic xlink:href="661135v2_eqn1.gif" position="float" orientation="portrait" hwp:id="graphic-2"/>
</disp-formula>
where</p><p hwp:id="p-15"><inline-formula hwp:id="inline-formula-1"><inline-graphic xlink:href="661135v2_inline1.gif" hwp:id="inline-graphic-1"/></inline-formula>: True effect caused by perturbation.</p>
<fig id="fig1" position="float" fig-type="figure" orientation="portrait" hwp:id="F1"><label>Figure 1:</label><caption hwp:id="caption-1"><title hwp:id="title-5">The model.</title></caption><graphic xlink:href="661135v2_fig1" position="float" orientation="portrait" hwp:id="graphic-1"/><graphic xlink:href="661135v2_fig1a" position="float" orientation="portrait" hwp:id="graphic-9"/></fig>
</sec></body></article>"#;

const BASE: &str = "https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135";

#[test]
fn image_addresses() {
    let g = graphics(EQUATIONS, BASE);
    assert_eq!(
        g,
        vec![
            ("661135v2_fig1".to_string(), Kind::Figure, format!("{BASE}/F1.large.jpg")),
            ("661135v2_eqn1.gif".to_string(), Kind::Equation, format!("{BASE}/embed/graphic-2.gif")),
            ("661135v2_inline1.gif".to_string(), Kind::Inline, format!("{BASE}/embed/inline-graphic-1.gif")),
        ]
    );
    // the recorded paper: four tables and five figures, each by its own hwp:id
    let xml = String::from_utf8(fixture("biorxiv-657197v1.source.xml")).unwrap();
    let base = "https://www.biorxiv.org/content/biorxiv/early/2019/06/03/657197";
    let g = graphics(&xml, base);
    assert_eq!(g.len(), 9);
    assert!(g.iter().all(|x| x.1 == Kind::Figure));
    assert_eq!(g[0], ("657197v1_tbl1".to_string(), Kind::Figure, format!("{base}/T1.large.jpg")));
    assert_eq!(g[2], ("657197v1_fig1".to_string(), Kind::Figure, format!("{base}/F1.large.jpg")));
    assert_eq!(g[8].2, format!("{base}/T4.large.jpg"));

    // equations without images say so; the figure keeps its graphic (its caption stays anyway)
    let marked = mark_missing(EQUATIONS, &graphics(EQUATIONS, BASE), &HashMap::new());
    assert!(marked.contains("as\n<disp-formula id=\"eqn1\" hwp:id=\"disp-formula-1\" hwp:rev-id=\"xref-disp-formula-1-1\">\n<italic>[Equation image not available]</italic>"), "{marked}");
    assert!(marked.contains("<inline-formula hwp:id=\"inline-formula-1\"><italic>[equation]</italic></inline-formula>"));
    assert!(marked.contains("xlink:href=\"661135v2_fig1\""));
}

/// The whole source: details, XML, images one at a time until the site answers 429.
#[test]
fn source_from_recorded_answers() {
    let asked = Mutex::new(Vec::<String>::new());
    let img = jpeg();
    let fetch = |u: &str| -> Result<Response> {
        asked.lock().unwrap().push(u.to_string());
        // the first five images (two tables, a figure, a table, a figure), then "too many requests"
        let allowed = ["/T1.large.jpg", "/T2.large.jpg", "/F1.large.jpg", "/T3.large.jpg", "/F2.large.jpg"];
        match u {
            "https://api.biorxiv.org/details/biorxiv/10.1101/657197" => ok(fixture("biorxiv-657197-details.json")),
            "https://www.biorxiv.org/content/biorxiv/early/2019/06/03/657197.source.xml" => ok(fixture("biorxiv-657197v1.source.xml")),
            _ if allowed.iter().any(|a| u.ends_with(a)) => ok(img.clone()),
            _ if u.ends_with(".large.jpg") => status(429),
            _ => status(404),
        }
    };
    let src = source_with("10.1101/657197", None, &fetch, &no_epmc, &Options::default()).unwrap();
    let Source::Jats { meta: m, label, .. } = &src else { panic!("not JATS") };
    assert_eq!(label, "bioRxiv XML (version 1)");
    assert_eq!(m.url, "https://www.biorxiv.org/content/10.1101/657197v1");
    // one XML request (no redirect), images four at a time: the second four were refused (one
    // taken), nothing more is asked
    let mut a = asked.lock().unwrap().clone();
    assert_eq!(a.len(), 1 + 1 + 8, "{a:?}");
    a.sort();
    assert!(!a.iter().any(|u| u.ends_with("/T4.large.jpg")), "{a:?}");

    let book = build(src, None, &Options::default(), &[]).unwrap();
    assert_eq!(book.meta.title, "Comparative metagenome-assembled genome analysis of Lachnovaginosum genomospecies, formerly known as BVAB1");
    assert_eq!(book.meta.doi, "10.1101/657197");
    assert_eq!(book.meta.journal, "bioRxiv");
    assert_eq!(book.meta.license, "http://creativecommons.org/licenses/by/4.0/");
    assert_eq!(book.meta.url, "https://www.biorxiv.org/content/10.1101/657197v1");
    assert!(!book.meta.authors.is_empty());
    assert_eq!(book.images.len(), 5);
    let html: String = book.chapters.iter().map(|c| c.html.as_str()).collect();
    assert_eq!(html.matches("<figure").count(), 5, "five figures");
    assert_eq!(html.matches("class=\"table-wrap\"").count(), 4, "four tables (images)");
    assert_eq!(html.matches("<img ").count(), 5, "three tables' and two figures' images, before the limit");
    assert_eq!(html.matches("Figure image not available").count(), 3, "the figures after the limit keep their captions");
    assert!(book.notes.iter().any(|n| n.contains("could not be downloaded; captions are kept")), "{:?}", book.notes);
    let refs = html.split("<ol class=\"refs\">").nth(1).unwrap_or("");
    assert_eq!(refs.matches("<li").count(), 49);
    assert!(book.chapters.iter().any(|c| c.title.to_lowercase().contains("method") || c.title.to_lowercase().contains("result")));
}

/// When the site refuses images, Europe PMC's copy is used if it is the same version (its
/// figures have no limit); it isn't asked otherwise.
#[test]
fn europe_pmc_copy_when_images_are_refused() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let refuse = AtomicBool::new(false);
    let img = jpeg();
    let fetch = |u: &str| -> Result<Response> {
        match u {
            "https://api.biorxiv.org/details/medrxiv/10.1101/2020.04.14.20062463" => ok(fixture("medrxiv-20062463-details.json")),
            // (another paper's XML will do: what matters is where it comes from)
            "https://www.medrxiv.org/content/medrxiv/early/2020/04/30/2020.04.14.20062463.source.xml"
            | "https://www.medrxiv.org/content/medrxiv/early/2020/04/17/2020.04.14.20062463.source.xml" => ok(fixture("biorxiv-657197v1.source.xml")),
            _ if u.ends_with(".large.jpg") && refuse.load(Ordering::SeqCst) => status(429),
            _ if u.ends_with(".large.jpg") => ok(img.clone()),
            _ => status(404),
        }
    };
    let epmc_xml = |v: &str| {
        format!(r#"<article><front><article-meta><article-version-alternatives><article-version article-version-type="status">preprint</article-version><article-version article-version-type="number">{v}</article-version></article-version-alternatives></article-meta></front></article>"#)
    };
    let asked_epmc = AtomicUsize::new(0);
    let epmc = |v: &'static str| {
        let (asked_epmc, epmc_xml) = (&asked_epmc, &epmc_xml);
        move |_: &Options| -> Result<Source> {
            asked_epmc.fetch_add(1, Ordering::SeqCst);
            Ok(Source::Jats {
                data: epmc_xml(v).into_bytes(),
                assets: AssetLocator::None,
                meta: PaperMeta { title: "From Europe PMC".into(), ..Default::default() },
                label: "Europe PMC preprint XML".into(),
            })
        }
    };
    let label = |s: &Source| match s {
        Source::Jats { label, .. } => label.clone(),
        _ => String::new(),
    };
    // every image came: medRxiv's XML, Europe PMC not asked
    let src = source_with("10.1101/2020.04.14.20062463", None, &fetch, &epmc("2"), &Options::default()).unwrap();
    assert_eq!(label(&src), "medRxiv XML (version 2)");
    assert_eq!(asked_epmc.load(Ordering::SeqCst), 0);

    // refused: Europe PMC's version 2, with medRxiv's details where it has none
    refuse.store(true, Ordering::SeqCst);
    let src = source_with("10.1101/2020.04.14.20062463", None, &fetch, &epmc("2"), &Options::default()).unwrap();
    let Source::Jats { label: l, meta: m, .. } = src else { panic!() };
    assert_eq!(l, "Europe PMC preprint XML");
    assert_eq!(m.title, "COVID-19 Antibody Seroprevalence in Santa Clara County, California");
    assert_eq!(m.url, "https://www.medrxiv.org/content/10.1101/2020.04.14.20062463v2");
    assert_eq!(m.license, "http://creativecommons.org/licenses/by-nc-nd/4.0/");

    // Europe PMC has version 1, the latest is 2: medRxiv's XML with the images it got (none)
    let src = source_with("10.1101/2020.04.14.20062463", None, &fetch, &epmc("1"), &Options::default()).unwrap();
    let Source::Jats { label: l, assets, .. } = src else { panic!() };
    assert_eq!(l, "medRxiv XML (version 2)");
    assert!(matches!(assets, AssetLocator::Fetched(ref got) if got.is_empty()));
    // ...unless version 1 is the one asked for
    let src = source_with("10.1101/2020.04.14.20062463", Some(1), &fetch, &epmc("1"), &Options::default()).unwrap();
    assert_eq!(label(&src), "Europe PMC preprint XML");
    assert_eq!(xml_version(epmc_xml("12").as_bytes()).as_deref(), Some("12"));
}

/// Not on bioRxiv: the other server is asked, then the answer says neither knows it.
#[test]
fn unknown_doi() {
    let asked = Mutex::new(Vec::<String>::new());
    let fetch = |u: &str| -> Result<Response> {
        asked.lock().unwrap().push(u.to_string());
        ok(br#"{"messages":[{"status":"no posts found"}], "collection":[]}"#.to_vec())
    };
    let e = source_with("10.1101/2099.01.01.000001", None, &fetch, &no_epmc, &Options::default()).err().unwrap();
    assert_eq!(e.to_string(), "bioRxiv and medRxiv don't know 10.1101/2099.01.01.000001");
    assert_eq!(asked.lock().unwrap().len(), 2);
}

/// A new preprint whose XML body is only an empty "Main text" section is abstract-only, so Lunta makes the reading
/// view from the PDF (a user's 70-page preprint got a reading view with the abstract alone).
#[test]
fn an_empty_main_text_is_only_the_abstract() {
    let empty = r#"<article><front><article-meta><abstract><p>Tissues are organized across spatial scales.</p></abstract></article-meta></front><body><sec id="s1"><title>Main text</title></sec><sec id="s2"><title>Supplementary Material</title><supplementary-material><media xlink:href="media-1.pdf"/></supplementary-material></sec></body></article>"#;
    assert_eq!(body_words(empty), 0);
    assert_eq!(body_words("<article><front/></article>"), 0);
    let full = String::from_utf8(fixture("biorxiv-657197v1.source.xml")).unwrap();
    assert!(body_words(&full) > 2000, "{}", body_words(&full));

    let fetch = |u: &str| -> Result<Response> {
        match u {
            "https://api.biorxiv.org/details/biorxiv/10.1101/657197" => ok(fixture("biorxiv-657197-details.json")),
            "https://www.biorxiv.org/content/biorxiv/early/2019/06/03/657197.source.xml" => ok(empty.as_bytes().to_vec()),
            _ => status(404),
        }
    };
    let e = source_with("10.1101/657197", None, &fetch, &no_epmc, &Options::default()).err().unwrap();
    assert!(e.to_string().contains("has only the abstract"), "{e}");
}
