use super::*;
use crate::model::{CitationStyle, PaperFilter, SortKey};
use std::path::PathBuf;
use std::sync::Arc;

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("lunta-sw-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d.join("lib")
}

fn open(root: &PathBuf, device: &str) -> Arc<Library> {
    let cache = root.parent().unwrap().join(format!("cache-{device}"));
    Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), device.into()).unwrap()
}

fn scanpy() -> PaperMeta {
    PaperMeta {
        title: "SCANPY: large-scale single-cell gene expression data analysis".into(),
        authors: vec!["F. Alexander Wolf".into(), "Philipp Angerer".into(), "Fabian J. Theis".into()],
        date: "2018-02-06".into(),
        journal: "Genome Biology".into(),
        volume: "19".into(),
        pages: "15".into(),
        doi: "10.1186/s13059-017-1382-0".into(),
        ..Default::default()
    }
}

fn release() -> SoftwareVersion {
    SoftwareVersion {
        name: "Scanpy".into(),
        version: "1.9.3".into(),
        doi: "https://doi.org/10.5281/zenodo.7552986".into(),
        url: "https://github.com/scverse/scanpy".into(),
        used: "2026-03-12".into(),
        released: "2023-01-18".into(),
        ..Default::default()
    }
}

#[test]
fn software_versions_sync_and_get_keys() {
    let root = tmp();
    let mac = open(&root, "mac");
    let p = mac.add_paper(scanpy(), None, None, None).unwrap();
    let kept = mac.set_software_versions(p.id.clone(), vec![release(), SoftwareVersion { name: "  ".into(), ..Default::default() }]).unwrap();
    assert_eq!(kept.len(), 1, "an entry without a name is left out");
    assert_eq!(kept[0].id.len(), 8);
    assert_eq!(kept[0].doi, "10.5281/zenodo.7552986");
    // the same again writes nothing new
    let again = mac.set_software_versions(p.id.clone(), kept.clone()).unwrap();
    assert_eq!(again, kept);

    // another device sees it, with the same id and key
    let phone = open(&root, "phone");
    assert_eq!(phone.software_versions(p.id.clone()), kept);
    let cited = phone.software_papers(p.id.clone());
    assert_eq!(cited.len(), 1);
    assert_eq!(cited[0].id, format!("{}~sw-{}", p.id, kept[0].id));
    assert_eq!(cited[0].cite_key, "Wolf2018scanpy-scanpy-1.9.3");
    assert_eq!(cited[0].meta.work_type, "software");
    assert_eq!(cited[0].meta.authors, scanpy().authors, "the paper's authors when it has none of its own");
    assert_eq!(phone.paper(cited[0].id.clone()).unwrap().cite_key, "Wolf2018scanpy-scanpy-1.9.3");
    assert_eq!(phone.cite_keys(vec![p.id.clone(), cited[0].id.clone()]), vec!["Wolf2018scanpy".to_string(), "Wolf2018scanpy-scanpy-1.9.3".into()]);
    assert_eq!(phone.latex_cite(vec![cited[0].id.clone()]), "\\cite{Wolf2018scanpy-scanpy-1.9.3}");

    // a second entry with the same name and version gets a key of its own; its authors are its own
    let mut two = phone.software_versions(p.id.clone());
    two.push(SoftwareVersion { name: "Scanpy".into(), version: "v1.9.3".into(), authors: vec!["Isaac Virshup".into()], ..Default::default() });
    let two = phone.set_software_versions(p.id.clone(), two).unwrap();
    assert_ne!(two[0].id, two[1].id);
    let mac = open(&root, "mac");
    let keys: Vec<String> = mac.software_papers(p.id.clone()).into_iter().map(|s| s.cite_key).collect();
    assert_eq!(keys, ["Wolf2018scanpy-scanpy-1.9.3", "Wolf2018scanpy-scanpy-1.9.3a"]);
    assert_eq!(mac.software_papers(p.id.clone())[1].meta.authors, ["Isaac Virshup"]);
    // unknown ids
    assert!(mac.paper(format!("{}~sw-nothere", p.id)).is_none());
    assert!(mac.paper("nothere~sw-abc".into()).is_none());
    // cleared (a later millisecond than the phone's change: a tie goes by device name, and "mac" < "phone")
    std::thread::sleep(std::time::Duration::from_millis(5));
    mac.set_software_versions(p.id.clone(), vec![]).unwrap();
    assert!(open(&root, "phone").software_versions(p.id.clone()).is_empty());
}

#[test]
fn software_versions_follow_their_paper_to_recently_deleted() {
    let root = tmp();
    let lib = open(&root, "mac");
    let p = lib.add_paper(scanpy(), None, None, None).unwrap();
    let kept = lib.set_software_versions(p.id.clone(), vec![release()]).unwrap();
    let sw = entry_id(&p.id, &kept[0].id);
    lib.delete_paper(p.id.clone()).unwrap();
    assert!(lib.paper(sw.clone()).is_none());
    assert!(lib.software_versions(p.id.clone()).is_empty());
    lib.restore_paper(p.id.clone()).unwrap();
    assert_eq!(lib.software_versions(p.id.clone()), kept);
    assert!(lib.paper(sw.clone()).is_some());
    lib.delete_paper_now(p.id.clone()).unwrap();
    assert!(lib.paper(sw).is_none());
}

#[test]
fn software_versions_in_exports() {
    let root = tmp();
    let lib = open(&root, "mac");
    let p = lib.add_paper(scanpy(), None, None, None).unwrap();
    let kept = lib.set_software_versions(p.id.clone(), vec![release()]).unwrap();
    let sw = entry_id(&p.id, &kept[0].id);

    // BibTeX: the paper, then its software right after it
    let bib = lib.export_bibtex(vec![p.id.clone()]);
    let at_paper = bib.find("@article{Wolf2018scanpy,").expect(&bib);
    let at_sw = bib.find("@software{Wolf2018scanpy-scanpy-1.9.3,").expect(&bib);
    assert!(at_paper < at_sw, "{bib}");
    let entry = &bib[at_sw..];
    for f in ["  title = {Scanpy},\n", "  author = {Wolf, F. Alexander and Angerer, Philipp and Theis, Fabian J.},\n", "  year = {2023},\n",
              "  version = {1.9.3},\n", "  publisher = {Zenodo},\n", "  doi = {10.5281/zenodo.7552986},\n",
              "  url = {https://github.com/scverse/scanpy},\n", "  date = {2023-01-18},\n", "  urldate = {2026-03-12},\n"] {
        assert!(entry.contains(f), "{f} missing in\n{entry}");
    }
    assert!(!entry.contains("volume"), "{entry}");
    // the entry alone, and both asked for: once each
    assert_eq!(lib.export_bibtex(vec![sw.clone()]).matches("@").count(), 1);
    assert_eq!(lib.export_bibtex(vec![p.id.clone(), sw.clone()]).matches("@").count(), 2);
    // the kept .bib file of the whole library has it too
    assert!(lib.kept_bibtex(None).unwrap().contains("@software{Wolf2018scanpy-scanpy-1.9.3,"));

    // RIS
    let ris = lib.export_ris(vec![p.id.clone()]);
    let sw_ris = &ris[ris.find("TY  - COMP").expect(&ris)..];
    for l in ["TI  - Scanpy\r\n", "ET  - 1.9.3\r\n", "PY  - 2023\r\n", "PB  - Zenodo\r\n", "DO  - 10.5281/zenodo.7552986\r\n", "Y2  - 2026/03/12\r\n"] {
        assert!(sw_ris.contains(l), "{l} missing in\n{sw_ris}");
    }
    assert!(!sw_ris.contains("VL  -"));

    // the built-in styles
    let apa = lib.citation(sw.clone(), CitationStyle::Apa).unwrap();
    assert_eq!(apa, "Wolf, F. A., Angerer, P., & Theis, F. J. (2023). *Scanpy* (Version 1.9.3) [Computer software]. Zenodo. https://doi.org/10.5281/zenodo.7552986");
    for style in [CitationStyle::Vancouver, CitationStyle::Nature, CitationStyle::Harvard, CitationStyle::Chicago, CitationStyle::Mla, CitationStyle::Cell,
                  CitationStyle::Ieee, CitationStyle::Ama, CitationStyle::Science, CitationStyle::Pnas, CitationStyle::Acs] {
        let s = lib.citation(sw.clone(), style).unwrap();
        assert!(s.contains("Scanpy, version 1.9.3"), "{style:?}: {s}");
        assert!(!s.to_lowercase().contains("data set") && !s.contains("Dataset"), "{style:?}: {s}");
    }
    // a software DOI added as a paper (DataCite's "Software") is cited as software too
    let z = lib.add_paper(PaperMeta { title: "napari".into(), authors: vec!["Nicholas Sofroniew".into()], date: "2022".into(), volume: "0.4.17".into(),
                                      doi: "10.5281/zenodo.3555620".into(), publisher: "Zenodo".into(), work_type: "software".into(), ..Default::default() }, None, None, None).unwrap();
    assert!(lib.export_bibtex(vec![z.id.clone()]).contains("@software{"));
    assert!(lib.export_ris(vec![z.id.clone()]).contains("TY  - COMP"));
    assert!(lib.citation(z.id, CitationStyle::Apa).unwrap().contains("*napari* (Version 0.4.17) [Computer software]"));
}

const TEST_SOFTWARE_STYLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0" default-locale="en-US">
  <info><title>Test Software</title><id>http://www.zotero.org/styles/test-software</id><updated>2024-01-01T00:00:00+00:00</updated></info>
  <citation><layout prefix="(" suffix=")"><names variable="author"><name form="short" et-al-min="3" et-al-use-first="1"/></names><date variable="issued" prefix=", "><date-part name="year"/></date></layout></citation>
  <bibliography>
    <layout suffix="."><names variable="author"><name initialize-with=". "/></names><text prefix=". " variable="title"/><choose><if type="software"><text value=" [Software]"/></if><else><text value=" [Other]"/></else></choose><text prefix=", version " variable="version"/><text prefix=", vol. " variable="volume"/><date variable="accessed" prefix=", used "><date-part name="year"/><date-part name="month" form="numeric" prefix="-"/><date-part name="day" prefix="-"/></date><text prefix=". " variable="publisher"/></layout>
  </bibliography>
</style>"#;

#[test]
fn software_versions_in_csl_styles_and_the_add_ins_search() {
    let root = tmp();
    let lib = open(&root, "mac");
    let p = lib.add_paper(scanpy(), None, None, None).unwrap();
    let kept = lib.set_software_versions(p.id.clone(), vec![release()]).unwrap();
    let sw = entry_id(&p.id, &kept[0].id);
    let cache = root.parent().unwrap().join("csl-cache");
    std::fs::create_dir_all(cache.join("csl")).unwrap();
    std::fs::write(cache.join("csl/test-software.csl"), TEST_SOFTWARE_STYLE).unwrap();
    let r = lib.cite_csl(cache.to_string_lossy().into(), "test-software".into(), vec![vec![p.id.clone()], vec![sw.clone()]]).unwrap();
    assert_eq!(r.citations[1].text, "(Wolf et al., 2023)", "{:?}", r.citations);
    let entry = &r.bibliography.iter().find(|e| e.id == sw).expect("the software's entry").text;
    assert!(entry.contains("Scanpy [Software], version 1.9.3, used 2026-3-12. Zenodo."), "{entry}");
    let paper = &r.bibliography.iter().find(|e| e.id == p.id).unwrap().text;
    assert!(paper.contains("[Other]") && paper.contains("vol. 19"), "{paper}");

    // the search Word and Google Docs use: the paper, its software right after it
    let found: Vec<String> = lib.search_citable("SCANPY gene expression".into(), 10).into_iter().map(|p| p.id).collect();
    assert_eq!(found, [p.id.clone(), sw.clone()]);
    // by the name and version, and by the release's DOI, though the paper's title doesn't match
    let by_name: Vec<String> = lib.search_citable("scanpy 1.9".into(), 10).into_iter().map(|p| p.id).collect();
    assert_eq!(by_name.first(), Some(&sw));
    let by_doi: Vec<String> = lib.search_citable("10.5281/zenodo.7552986".into(), 10).into_iter().map(|p| p.id).collect();
    assert_eq!(by_doi, [sw.clone()]);
    assert!(lib.search_citable("  ".into(), 10).is_empty());
    // the library's own lists don't show software versions as papers
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
}
