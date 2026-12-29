//! **Shared datasets**: the repository accessions and dataset DOIs a paper names (GEO, SRA/ENA,
//! BioProject, ArrayExpress, PRIDE, EGA, dbGaP, Zenodo, Figshare, Dryad, OSF, PDB, …), each
//! with the section and the sentence it is in, and the identifiers several papers share. For an
//! agent to see, before writing "three independent studies", whether apparently separate
//! results rest on the same data (lunta-mcp's `dataset_ids`).
//!
//! Every section is read, the ones claims and passages leave out too (`claims::skipped` drops
//! Data availability, references and the like there; it is not used here, and its behaviour
//! elsewhere is unchanged): Methods, Data availability statements, the reference list's dataset
//! entries (the converter keeps a JATS data citation's accession, `convert/jats.rs`), and any
//! other mention. Each mention says what kind of section it is in, so the agent can tell a
//! deposition from a reuse or a citation; Lunta decides none of that.
//!
//! Only identifiers whose form names their repository are taken, and a few that need the
//! repository's name beside them (a PDB code, an OpenNeuro or Synapse id). A DOI is taken as a
//! dataset's when its prefix is a data repository's, or when it is in a Data availability
//! statement (the paper's own DOI aside). Nothing is looked up: no network. So a GSM sample
//! inside a GSE series, a Zenodo version and its concept record, or the same cohort under two
//! accessions are not seen as one: no shared identifier says nothing about independence.

use super::{bare_title, re, PaperText, Section};
use crate::Library;
use std::collections::BTreeMap;

/// What kind of section a mention is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SectionKind {
    DataAvailability,
    Methods,
    References,
    Supplementary,
    Results,
    Other,
}

impl SectionKind {
    pub fn key(self) -> &'static str {
        match self {
            SectionKind::DataAvailability => "data_availability",
            SectionKind::Methods => "methods",
            SectionKind::References => "references",
            SectionKind::Supplementary => "supplementary",
            SectionKind::Results => "results",
            SectionKind::Other => "other",
        }
    }
}

/// One place a paper names an identifier.
#[derive(Clone, Debug, PartialEq)]
pub struct DatasetMention {
    /// The section's heading as written ("" before the first heading) and id ("s7").
    pub section: String,
    pub section_id: String,
    pub kind: SectionKind,
    /// The sentence it is in (a long one cut around it), word for word.
    pub text: String,
    /// The identifier as the paper writes it ("GSE12345", "phs000424.v8.p2", a URL).
    pub as_written: String,
}

/// An identifier a paper names, with every place it does (up to `MAX_MENTIONS`).
#[derive(Clone, Debug, PartialEq)]
pub struct DatasetId {
    /// Written the one way, for comparing papers: accessions in upper case (versions of a dbGaP
    /// study or a Figshare item left out), DOIs in lower case ("10.5281/zenodo.123").
    pub id: String,
    /// "GEO", "SRA/ENA/DDBJ", "Zenodo", …; "DOI" for another DOI in a Data availability statement.
    pub repository: &'static str,
    pub mentions: Vec<DatasetMention>,
    /// All its mentions, also those past `MAX_MENTIONS`.
    pub mentions_total: usize,
}

pub const MAX_MENTIONS: usize = 5;

/// The identifiers a paper names, in the order it first names them.
pub fn dataset_ids_in(text: &PaperText, own_doi: &str) -> Vec<DatasetId> {
    let own = own_doi.trim().to_lowercase();
    let mut out: Vec<DatasetId> = vec![];
    for (s, kind) in text.sections.iter().zip(section_kinds(&text.sections)) {
        for line in &s.lines {
            let kind = if kind != SectionKind::References && line_is_statement(line) { SectionKind::DataAvailability } else { kind };
            for (start, end, id, repository) in find_ids(line, kind == SectionKind::DataAvailability) {
                if !own.is_empty() && id == own {
                    continue;
                }
                let m = DatasetMention {
                    section: s.title.clone(),
                    section_id: s.id.clone(),
                    kind,
                    text: sentence_around(line, start, end),
                    as_written: line[start..end].to_string(),
                };
                match out.iter_mut().find(|d| d.id == id) {
                    // the same sentence again (a reading view can repeat a statement): one mention
                    Some(d) if d.mentions.iter().any(|x| x.section_id == m.section_id && x.text == m.text) => {}
                    Some(d) => {
                        d.mentions_total += 1;
                        if d.mentions.len() < MAX_MENTIONS {
                            d.mentions.push(m);
                        }
                    }
                    None => out.push(DatasetId { id, repository, mentions: vec![m], mentions_total: 1 }),
                }
            }
        }
    }
    out
}

/// Each section's kind. A heading that names no kind ("RNA-seq analysis") takes its parent's
/// (a deeper heading under "Methods"), else the kind of the section before it: a full text's
/// headings are all at one level, and its subsections follow their section.
fn section_kinds(sections: &[Section]) -> Vec<SectionKind> {
    let mut stack: Vec<(u32, SectionKind)> = vec![];
    let mut prev: Option<SectionKind> = None;
    sections
        .iter()
        .map(|s| {
            if s.level == 0 {
                return SectionKind::Other;
            }
            while stack.last().is_some_and(|(l, _)| *l >= s.level) {
                stack.pop();
            }
            let k = kind_of(s).or_else(|| stack.last().map(|x| x.1)).or(prev).unwrap_or(SectionKind::Other);
            stack.push((s.level, k));
            prev = Some(k);
            k
        })
        .collect()
}

/// The kind a heading names; None for a heading that names none (a subsection's own topic).
fn kind_of(s: &Section) -> Option<SectionKind> {
    if s.is_reference_list() {
        return Some(SectionKind::References);
    }
    let t = bare_title(&s.title);
    let has = |w: &[&str]| w.iter().any(|x| t.contains(x));
    Some(if has(&["data availab", "code availab", "availability of data", "data and code", "data access", "accession", "data deposition", "data sharing", "resource availab"]) {
        SectionKind::DataAvailability
    } else if has(&["method", "materials", "experimental procedures", "experimental design", "study design", "participants", "patients", "subjects", "statistical analys"]) || t.starts_with("star") && t.contains("methods") {
        SectionKind::Methods
    } else if has(&["supplement", "supporting information", "extended data"]) {
        SectionKind::Supplementary
    } else if has(&["result"]) {
        SectionKind::Results
    } else if has(&["abstract", "summary", "introduction", "background", "discussion", "conclusion", "acknowledg", "funding", "contribution", "competing", "conflict", "declaration", "ethic", "figure", "legend", "table", "appendix", "keywords", "highlights", "limitations", "abbreviations", "notes"]) {
        SectionKind::Other
    } else {
        return None;
    })
}

/// A paragraph that is a Data availability statement of its own ("Data availability: …",
/// "Accession numbers. …") inside another section.
fn line_is_statement(line: &str) -> bool {
    re!(r"(?i)^\s*(?:data(?:\s+and\s+(?:code|materials?))?|code|materials?(?:,\s*data)?(?:\s+and\s+data)?)\s+(?:availability|access|sharing)|^\s*(?:accession\s+(?:numbers?|codes?)|data\s+deposition)\b")
        .is_match(line)
}

/// Accessions whose form names the repository: (pattern, repository).
const ACCESSIONS: &[(&str, &str)] = &[
    (r"\bG(?:SE|SM|DS)\d{3,8}\b", "GEO"),
    (r"\b[SED]R[PRXSA]\d{6,9}\b", "SRA/ENA/DDBJ"),
    (r"\bPRJ(?:NA|EB|DB)\d{3,9}\b", "BioProject"),
    (r"\bSAM(?:N|EA|D)\d{5,10}\b", "BioSample"),
    (r"\bE-(?:MTAB|GEOD|MEXP|TABM|ERAD|PROT|ATMX|CURD|AFMX|SMDB|MARS)-\d{1,6}\b", "ArrayExpress"),
    (r"\bS-(?:BIAD|BSST|EPMC|SCDT|HECA)\d{1,7}\b", "BioStudies"),
    (r"\bPXD\d{6}\b", "ProteomeXchange"),
    (r"\bMSV\d{9}\b", "MassIVE"),
    (r"\bJPST\d{6}\b", "jPOST"),
    (r"\bMTBLS\d{1,6}\b", "MetaboLights"),
    (r"\bEGA[SDCN]\d{11}\b", "EGA"),
    (r"\bphs\d{6}(?:\.v\d+(?:\.p\d+)?)?\b", "dbGaP"),
    (r"\bEMD-\d{4,5}\b", "EMDB"),
    (r"\bEMPIAR-\d{5}\b", "EMPIAR"),
    (r"\bHPA\d{6}\b", "Human Protein Atlas"),
];

/// DOI prefixes of data repositories: (prefix, repository).
const DATA_DOIS: &[(&str, &str)] = &[
    ("10.5281/zenodo.", "Zenodo"),
    ("10.6084/m9.figshare.", "Figshare"),
    ("10.5061/dryad.", "Dryad"),
    ("10.17605/osf.io/", "OSF"),
    ("10.17632/", "Mendeley Data"),
    ("10.7910/dvn/", "Harvard Dataverse"),
    ("10.1594/pangaea.", "PANGAEA"),
    ("10.3886/icpsr", "ICPSR"),
    ("10.18112/openneuro.", "OpenNeuro"),
    ("10.7303/syn", "Synapse"),
    ("10.15468/", "GBIF"),
    ("10.5066/", "USGS ScienceBase"),
    ("10.25345/", "MassIVE"),
    ("10.6019/", "EMBL-EBI"),
];

/// The identifiers in a line: (start, end) in bytes, the identifier written the one way, its
/// repository. `statement`: the line is a Data availability statement (any DOI in it counts).
fn find_ids(line: &str, statement: bool) -> Vec<(usize, usize, String, &'static str)> {
    let mut out: Vec<(usize, usize, String, &'static str)> = vec![];
    let push = |s: usize, e: usize, id: String, r: &'static str, out: &mut Vec<(usize, usize, String, &'static str)>| {
        if !out.iter().any(|x| s < x.1 && x.0 < e) {
            out.push((s, e, id, r));
        }
    };
    // DOIs (bare, doi:, or in a doi.org link): the repository's by prefix, else only in a statement
    for m in re!(r"(?i)\b10\.\d{4,9}/[^\s,;()\[\]<>]+").find_iter(line) {
        let raw = m.as_str().trim_end_matches(['.', ':', '\'', '"', '”', '’']);
        let doi = raw.to_lowercase();
        // one item whatever its version: Figshare's ".v2", Mendeley Data's ".1"
        let doi = re!(r"\.v\d+$").replace(&doi, "").to_string();
        let doi = if doi.starts_with("10.17632/") { re!(r"\.\d+$").replace(&doi, "").to_string() } else { doi };
        match DATA_DOIS.iter().find(|(p, _)| doi.starts_with(p)) {
            Some((_, r)) => push(m.start(), m.start() + raw.len(), doi, *r, &mut out),
            None if statement => push(m.start(), m.start() + raw.len(), doi, "DOI", &mut out),
            None => {}
        }
    }
    // repository links without a DOI: zenodo.org/record(s)/N, osf.io/abcde
    for c in re!(r"(?i)\bzenodo\.org/(?:records?|deposit)/(\d+)").captures_iter(line) {
        let m = c.get(0).unwrap();
        push(m.start(), m.end(), format!("10.5281/zenodo.{}", &c[1]), "Zenodo", &mut out);
    }
    for c in re!(r"(?i)\bosf\.io/([a-z0-9]{5})\b").captures_iter(line) {
        let m = c.get(0).unwrap();
        push(m.start(), m.end(), format!("10.17605/osf.io/{}", c[1].to_lowercase()), "OSF", &mut out);
    }
    static ACC: std::sync::OnceLock<Vec<(regex::Regex, &'static str)>> = std::sync::OnceLock::new();
    for (p, r) in ACC.get_or_init(|| ACCESSIONS.iter().map(|(p, r)| (regex::Regex::new(p).unwrap(), *r)).collect()) {
        for m in p.find_iter(line) {
            let mut id = m.as_str().to_string();
            if *r == "dbGaP" {
                id = id.split('.').next().unwrap_or(&id).to_string();
            } else {
                id = id.to_uppercase();
            }
            push(m.start(), m.end(), id, *r, &mut out);
        }
    }
    // the ones that need their repository named beside them
    let low = line.to_lowercase();
    if low.contains("openneuro") {
        for m in re!(r"\bds\d{6}\b").find_iter(line) {
            push(m.start(), m.end(), m.as_str().to_string(), "OpenNeuro", &mut out);
        }
    }
    if low.contains("synapse") {
        for m in re!(r"\bsyn\d{7,9}\b").find_iter(line) {
            push(m.start(), m.end(), m.as_str().to_string(), "Synapse", &mut out);
        }
    }
    for m in re!(r"(?i)\brcsb\.org/(?:structure|pdb/explore[^/\s]*)/([1-9][a-z0-9]{3})\b").captures_iter(line) {
        let w = m.get(0).unwrap();
        push(w.start(), w.end(), m[1].to_uppercase(), "PDB", &mut out);
    }
    // "PDB ID 1ABC", "PDB: 6VSB, 6VXX and 7KRQ", "(PDB entries 2HHB and 4HHB)"
    for k in re!(r"\b(?:PDB|Protein Data Bank)\b").find_iter(line) {
        let tail = &line[k.end()..];
        let window = tail.char_indices().nth(120).map(|(i, _)| &tail[..i]).unwrap_or(tail);
        let mut seen_code = false;
        for w in re!(r"[A-Za-z0-9_]+").find_iter(window) {
            let t = w.as_str();
            let code = t.len() == 4 && t.starts_with(|c: char| ('1'..='9').contains(&c)) && t.chars().any(|c| c.is_ascii_alphabetic()) && t.chars().all(|c| c.is_ascii_alphanumeric());
            let joiner = ["ID", "IDs", "id", "ids", "code", "codes", "entry", "entries", "accession", "accessions", "number", "numbers", "and", "or", "no"].contains(&t);
            if code {
                seen_code = true;
                push(k.end() + w.start(), k.end() + w.end(), t.to_uppercase(), "PDB", &mut out);
            } else if !joiner || (seen_code && !["and", "or"].contains(&t)) {
                break;
            }
        }
    }
    out.sort_by_key(|x| x.0);
    out
}

/// The sentence of `line` that bytes [start, end) are in; a long one cut to about 300
/// characters around them, at words.
fn sentence_around(line: &str, start: usize, end: usize) -> String {
    let chars: Vec<char> = line.chars().collect();
    let cs = line[..start].chars().count();
    let ce = cs + line[start..end].chars().count();
    let (a, b) = crate::claims::sentence_bounds(&chars).into_iter().find(|&(a, b)| cs >= a && cs < b.max(a + 1)).unwrap_or((0, chars.len()));
    let (a, b) = (a.min(cs), b.max(ce).min(chars.len()));
    const MAX: usize = 300;
    if b - a <= MAX {
        return chars[a..b].iter().collect::<String>().trim().to_string();
    }
    let mut lo = cs.saturating_sub(MAX / 2).max(a);
    let mut hi = (ce + MAX / 2).min(b);
    while lo > a && !chars[lo - 1].is_whitespace() {
        lo -= 1;
    }
    while hi < b && !chars[hi].is_whitespace() {
        hi += 1;
    }
    format!("{}{}{}", if lo > a { "… " } else { "" }, chars[lo..hi].iter().collect::<String>().trim(), if hi < b { " …" } else { "" })
}

/// One paper's identifiers.
#[derive(Clone, Debug, PartialEq)]
pub struct PaperDatasets {
    pub paper_id: String,
    pub ids: Vec<DatasetId>,
}

/// An identifier several papers name.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedDataset {
    pub id: String,
    pub repository: &'static str,
    /// The papers, in the order asked about.
    pub papers: Vec<String>,
}

/// The identifiers of a set of papers, and the ones they share.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DatasetScan {
    /// Papers that name at least one identifier.
    pub papers: Vec<PaperDatasets>,
    /// Identifiers named by two papers or more, most papers first.
    pub shared: Vec<SharedDataset>,
    /// Papers whose text was read.
    pub searched: usize,
    /// Papers with no reading view or full text on this device.
    pub without_text: Vec<String>,
    /// Papers asked about that aren't in the library, are kept away from AI or in Recently Deleted.
    pub not_scanned: usize,
}

impl Library {
    /// The repository accessions and dataset DOIs of `ids` (see the module's doc), on this
    /// device. Papers kept away from AI are never read, whoever asks.
    pub fn dataset_ids(&self, ids: &[String]) -> DatasetScan {
        let mut scan = DatasetScan::default();
        for id in ids {
            let Some(p) = self.paper(id.clone()).filter(|p| !p.keep_from_ai) else {
                scan.not_scanned += 1;
                continue;
            };
            let Some(text) = self.paper_text(id) else {
                scan.without_text.push(id.clone());
                continue;
            };
            scan.searched += 1;
            let found = dataset_ids_in(&text, &p.meta.doi);
            if !found.is_empty() {
                scan.papers.push(PaperDatasets { paper_id: id.clone(), ids: found });
            }
        }
        scan.shared = shared(&scan.papers);
        scan
    }
}

/// The identifiers two papers or more name.
pub fn shared(papers: &[PaperDatasets]) -> Vec<SharedDataset> {
    let mut by: BTreeMap<String, SharedDataset> = BTreeMap::new();
    for p in papers {
        for d in &p.ids {
            let e = by.entry(d.id.clone()).or_insert_with(|| SharedDataset { id: d.id.clone(), repository: d.repository, papers: vec![] });
            if !e.papers.contains(&p.paper_id) {
                e.papers.push(p.paper_id.clone());
            }
        }
    }
    let mut v: Vec<SharedDataset> = by.into_values().filter(|s| s.papers.len() > 1).collect();
    v.sort_by(|a, b| b.papers.len().cmp(&a.papers.len()).then(a.id.cmp(&b.id)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::from_plain;

    fn ids(t: &str, own: &str) -> Vec<DatasetId> {
        dataset_ids_in(&from_plain(t), own)
    }

    const PAPER: &str = "Introduction\n\
        Microglia respond to injury (GSE99999 was not used here).\n\
        Methods\n\
        RNA-seq analysis\n\
        Reads were downloaded from GEO (GSE123456) and SRA (SRR1234567), BioProject PRJNA556789.\n\
        Proteomics data are in PRIDE (PXD012345). Structures were taken from the PDB (PDB IDs 6VSB and 7KRQ).\n\
        Genotypes came from dbGaP study phs000424.v8.p2 and EGA (EGAS00001004567).\n\
        Data availability\n\
        Raw data have been deposited at ArrayExpress under E-MTAB-12345, code at https://doi.org/10.5281/zenodo.7654321. \
        Images: https://osf.io/AB12C and doi:10.6084/m9.figshare.1234567.v2; tables at 10.5061/dryad.abc123 and 10.1234/journal.own.5. \
        The source data are at 10.17632/xyz987.1.\n\
        References\n\
        1. Smith J. Mouse spinal cord atlas. BioImage Archive. 2023. S-BIAD1513.\n\
        2. Lee K. A paper. Nature. 2020;5:1-2. doi:10.1038/s41586-020-0001-1.\n";

    #[test]
    fn accessions_and_dataset_dois_with_their_sections() {
        let found = ids(PAPER, "10.1234/journal.own.5");
        let get = |id: &str| found.iter().find(|d| d.id == id).unwrap_or_else(|| panic!("{id} not in {:?}", found.iter().map(|d| &d.id).collect::<Vec<_>>()));
        for (id, repo, kind) in [
            ("GSE123456", "GEO", SectionKind::Methods),
            ("SRR1234567", "SRA/ENA/DDBJ", SectionKind::Methods),
            ("PRJNA556789", "BioProject", SectionKind::Methods),
            ("PXD012345", "ProteomeXchange", SectionKind::Methods),
            ("6VSB", "PDB", SectionKind::Methods),
            ("7KRQ", "PDB", SectionKind::Methods),
            ("phs000424", "dbGaP", SectionKind::Methods),
            ("EGAS00001004567", "EGA", SectionKind::Methods),
            ("E-MTAB-12345", "ArrayExpress", SectionKind::DataAvailability),
            ("10.5281/zenodo.7654321", "Zenodo", SectionKind::DataAvailability),
            ("10.17605/osf.io/ab12c", "OSF", SectionKind::DataAvailability),
            ("10.6084/m9.figshare.1234567", "Figshare", SectionKind::DataAvailability),
            ("10.5061/dryad.abc123", "Dryad", SectionKind::DataAvailability),
            ("10.17632/xyz987", "Mendeley Data", SectionKind::DataAvailability),
            ("S-BIAD1513", "BioStudies", SectionKind::References),
            ("GSE99999", "GEO", SectionKind::Other),
        ] {
            let d = get(id);
            assert_eq!((d.repository, d.mentions[0].kind), (repo, kind), "{id}");
        }
        // as written, the sentence it is in
        assert_eq!(get("phs000424").mentions[0].as_written, "phs000424.v8.p2");
        assert_eq!(get("GSE123456").mentions[0].text, "Reads were downloaded from GEO (GSE123456) and SRA (SRR1234567), BioProject PRJNA556789.");
        assert_eq!(get("GSE123456").mentions[0].section, "RNA-seq analysis");
        // the paper's own DOI and an article's DOI in the references are not datasets
        assert!(!found.iter().any(|d| d.id.contains("journal.own") || d.id.contains("s41586")), "{found:?}");
    }

    #[test]
    fn forms_that_need_their_repository_named_are_left_alone_without_it() {
        let found = ids("Methods\nWe used 1ABC buffer, 2X SSC, ds000117 and syn12345678, sample 4G8 antibody, GSE without a number and GPL570.\n", "");
        assert!(found.is_empty(), "{found:?}");
        let found = ids("Methods\nData came from OpenNeuro (ds000117) and Synapse (syn12345678); see rcsb.org/structure/1HHO and PDB entry 2hhb.\n", "");
        let got: Vec<(&str, &str)> = found.iter().map(|d| (d.id.as_str(), d.repository)).collect();
        assert_eq!(got, [("ds000117", "OpenNeuro"), ("syn12345678", "Synapse"), ("1HHO", "PDB"), ("2HHB", "PDB")]);
        // a DOI outside a Data availability statement is only a dataset's by its prefix
        assert!(ids("Results\nAs shown before (doi:10.1101/2020.01.01.123456).\n", "").is_empty());
        // a statement inside another section counts as one
        let found = ids("Declarations\nData availability: the counts are at 10.1101/2020.01.01.123456.\n", "");
        assert_eq!((found[0].repository, found[0].mentions[0].kind), ("DOI", SectionKind::DataAvailability));
    }

    #[test]
    fn mentions_are_counted_and_capped() {
        let mut t = String::from("Methods\n");
        for i in 0..8 {
            t.push_str(&format!("Batch {i} of GSE111111 was normalised again.\n"));
        }
        t.push_str("Batch 0 of GSE111111 was normalised again.\n");
        let found = ids(&t, "");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].mentions.len(), found[0].mentions_total), (MAX_MENTIONS, 8));
    }

    #[test]
    fn a_long_sentence_is_cut_around_the_identifier() {
        let long = format!("Methods\n{} the data (GSE222222) {}.\n", "word ".repeat(120), "more ".repeat(120));
        let m = &ids(&long, "")[0].mentions[0];
        assert!(m.text.starts_with("… ") && m.text.ends_with(" …") && m.text.contains("GSE222222"), "{}", m.text);
        assert!(m.text.chars().count() < 330, "{}", m.text.len());
    }

    #[test]
    fn shared_identifiers_across_papers_and_kept_away_papers_never_read() {
        let dir = std::env::temp_dir().join(format!("lunta-datasets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Library::open(dir.join("lib").display().to_string(), dir.join("cache").display().to_string(), "t".into()).unwrap();
        let add = |title: &str, text: &str| {
            lib.add_paper(crate::model::PaperMeta { title: title.into(), ..Default::default() }, None, None, Some(text.into())).unwrap().id
        };
        let a = add("Atlas one", "Methods\nWe reanalysed GSE123456 and PXD000001.\n");
        let b = add("Atlas two", "Data availability\nData are in GEO under GSE123456.\n");
        let c = add("Atlas three", "Methods\nNew data, deposited as GSE765432.\n");
        let d = add("Atlas four", "Methods\nNo identifiers here at all.\n");
        let locked = add("Confidential manuscript", "Methods\nAlso GSE123456 and PXD000001.\n");
        lib.set_keep_from_ai(locked.clone(), true).unwrap();
        let s = lib.dataset_ids(&[a.clone(), b.clone(), c.clone(), d.clone(), locked.clone(), "nope".into()]);
        assert_eq!((s.searched, s.not_scanned), (4, 2));
        assert_eq!(s.papers.len(), 3);
        assert_eq!(s.shared, vec![SharedDataset { id: "GSE123456".into(), repository: "GEO", papers: vec![a, b] }]);
        assert!(!s.papers.iter().any(|p| p.paper_id == locked));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
