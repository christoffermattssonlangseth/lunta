//! Shared datasets and response letters, for agents: the repository accessions and dataset DOIs
//! a set of papers names and the ones they share (`dataset_ids`, logic in
//! `lunta_core::evidence::datasets`); quotations located in a PDF by page and line, and a
//! response letter's stated places checked against the final typeset PDF (`verify_quotes` with
//! `locate: "pdf"`, logic in `lunta_core::comments::PdfLocator`); and a prompt for each
//! (`shared_datasets`, `response_letter`).
//!
//! Read-only and on this computer: nothing is looked up online. Papers kept away from AI aren't
//! in the agent's library (`Library::open_for_agent`) and are never read; a manuscript PDF named
//! by path is never one in the library's folder (`manuscript_pdf`).

use super::*;
use lunta_core::comments::{check_claim, PdfLocator, PdfQuote, PdfQuoteStatus, PdfSpot};
use lunta_core::evidence::datasets::DatasetScan;

/// At most this many papers per dataset_ids call.
const MAX_PAPERS: usize = 500;

pub(crate) fn amend_tools(list: &mut Vec<Value>) {
    if let Some(v) = list.iter_mut().find(|t| t["name"] == "verify_quotes") {
        let d = v["description"].as_str().unwrap_or("").to_string();
        v["description"] = json!(format!(
            "{d} With locate \"pdf\": where each quote is in a PDF, by page and line, for a response letter's \"page 12, line 4\": a \
             typeset manuscript at `path` (a PDF the user gave you; never one in the Lunta library's folder), else the paper's own PDF \
             (paper_id). Each quote is exact, near (the PDF's actual_text), ambiguous (there more than once: every place a candidate) or \
             missing, with the page printed on it (else the PDF's) and the manuscript's line numbers from its margin (else lines counted \
             from the top of the page); give `claimed` (the place as the letter states it) to have it checked: correct, close, \
             other_numbering (the right place counted another way), wrong or not_found. Contiguous quotations work best."
        ));
        let p = &mut v["inputSchema"]["properties"];
        p["locate"] = json!({"type": "string", "enum": ["text", "pdf"], "default": "text",
            "description": "text: the paper's reading view (and PDF text); pdf: pages and lines in a PDF (path, or paper_id's PDF)"});
        p["path"] = json!({"type": "string", "description": "With locate pdf: the absolute path of the typeset manuscript PDF (\"~/\" for the home folder)"});
        p["quotes"]["items"]["anyOf"][1]["properties"]["claimed"] =
            json!({"type": "string", "description": "With locate pdf: the place as stated, e.g. \"page 12, line 4\" or \"p. 3, ll. 10-12\""});
    }
    let scope = json!({"collection": {"type": "string", "description": "Only the papers in this collection (folder)"},
        "tag": {"type": "string"}, "ids": {"type": "array", "items": {"type": "string"}, "description": "Paper ids"}});
    let mut props = scope;
    props["shared_only"] = json!({"type": "boolean", "default": false, "description": "Only the identifiers two papers or more name"});
    list.push(json!({
        "name": "dataset_ids",
        "description": "The data repository identifiers a set of papers names, to see whether apparently independent studies rest on the \
            same data before you call them independent: accessions (GEO GSE/GSM/GDS, SRA/ENA/DDBJ runs and studies, BioProject, \
            BioSample, ArrayExpress, BioStudies and the BioImage Archive, PRIDE/ProteomeXchange, MassIVE, MetaboLights, EGA, dbGaP, \
            EMDB, EMPIAR, PDB codes named as such, OpenNeuro, Synapse) and dataset DOIs (Zenodo, Figshare, Dryad, OSF, Mendeley Data, \
            Dataverse, PANGAEA, ICPSR, …; any DOI in a Data availability statement), from every section: Methods, Data availability, \
            the reference list's data citations and the rest. Each with its paper, section, section_kind (data_availability, methods, \
            references, supplementary, results, other) and the sentence word for word (paper_text), to judge whether the paper \
            deposited, reused or only cited the data; `shared` lists the identifiers two papers or more name. Lunta decides none of \
            that, and looks nothing up: a GSM inside a GSE, a Zenodo version and its concept record, or one cohort under two \
            accessions aren't matched, and papers with no shared identifier may still share data. Scope: collection, tag or ids (else \
            the whole library), at most 500 papers. Papers kept away from AI are never read. Read-only, on this computer.",
        "inputSchema": {"type": "object", "properties": props, "required": []},
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
    }));
}

/// The tools here, or verify_quotes with locate "pdf"; None for the others.
pub(crate) fn call_tool(lib: &Library, name: &str, a: &Value) -> Option<Result<Value, String>> {
    match name {
        "dataset_ids" => Some(dataset_ids(lib, a)),
        "verify_quotes" if arg_str(a, "locate").is_some_and(|l| l.trim().eq_ignore_ascii_case("pdf")) => Some(locate_quotes(lib, a)),
        "verify_quotes" => match arg_str(a, "locate").as_deref().map(str::trim) {
            None | Some("") | Some("text") => None,
            Some(o) => Some(Err(format!("locate: \"text\" (the default) or \"pdf\", not \"{o}\""))),
        },
        _ => None,
    }
}

// ---------------------------------------------------------------- dataset_ids

fn scope(lib: &Library, a: &Value) -> Result<Vec<String>, String> {
    let collection = match arg_str(a, "collection") {
        Some(c) => Some(collection_id(lib, &c, false)?),
        None => None,
    };
    let tag = arg_str(a, "tag");
    let ids = arg_ids(a);
    if !ids.is_empty() {
        for id in &ids {
            lib.paper(id.clone()).ok_or(format!("no paper with id {id}"))?;
        }
        if collection.is_none() && tag.is_none() {
            return Ok(ids);
        }
    }
    let f = PaperFilter { collection, tag, ..Default::default() };
    let mut all: Vec<String> = lib.papers(f, SortKey::Added).into_iter().map(|p| p.id).collect();
    if !ids.is_empty() {
        all.retain(|id| ids.contains(id));
    }
    Ok(all)
}

fn dataset_ids(lib: &Library, a: &Value) -> Result<Value, String> {
    let mut ids = scope(lib, a)?;
    let in_scope = ids.len();
    ids.truncate(MAX_PAPERS);
    let shared_only = arg_bool(a, "shared_only").unwrap_or(false);
    let scan: DatasetScan = lib.dataset_ids(&ids);
    let label = |id: &str| lib.paper(id.to_string()).map(|p| lunta_core::outline::author_year(&p.meta)).unwrap_or_default();
    let title = |id: &str| lib.paper(id.to_string()).map(|p| p.meta.title).unwrap_or_default();
    let shared_ids: Vec<&str> = scan.shared.iter().map(|s| s.id.as_str()).collect();
    let truncated = in_scope > ids.len();
    let papers: Vec<Value> = scan
        .papers
        .iter()
        .filter_map(|p| {
            let ds: Vec<Value> = p
                .ids
                .iter()
                .filter(|d| !shared_only || shared_ids.contains(&d.id.as_str()))
                .map(|d| {
                    json!({
                        "id": d.id, "repository": d.repository, "shared": shared_ids.contains(&d.id.as_str()),
                        "mentions": d.mentions.iter().map(|m| json!({
                            "section": m.section, "section_id": m.section_id, "section_kind": m.kind.key(),
                            "as_written": m.as_written, "paper_text": m.text,
                            "open_in_app": lunta_core::claims::passage_link(&p.paper_id, &m.text),
                        })).collect::<Vec<_>>(),
                        "mentions_total": d.mentions_total,
                    })
                })
                .collect();
            (!ds.is_empty()).then(|| json!({"paper_id": p.paper_id, "label": label(&p.paper_id), "title": title(&p.paper_id), "identifiers": ds}))
        })
        .collect();
    Ok(json!({
        "shared": scan.shared.iter().map(|s| json!({
            "id": s.id, "repository": s.repository,
            "papers": s.papers.iter().map(|id| json!({"paper_id": id, "label": label(id)})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "papers": papers,
        "coverage": {
            "in_scope": in_scope, "searched": scan.searched, "with_identifiers": scan.papers.len(),
            "without_text": scan.without_text.len(), "without_text_ids": scan.without_text.iter().take(50).collect::<Vec<_>>(),
            "truncated": truncated,
        },
        "note": "Identifiers are matched as written, after only the obvious normalising (case, a DOI's version). Read each mention's \
            paper_text and section_kind before saying a paper deposited (\"have been deposited\", usually Data availability), reused \
            (\"downloaded from\", \"publicly available\", Methods) or only cited the data (the reference list), and say when it's unclear. \
            A shared identifier means the papers name the same record, not that their samples overlap entirely. No shared identifier \
            says nothing about independence: the same samples can be under another accession, a series and its samples, a cohort \
            without one, or in a paper without text here (coverage).",
    }))
}

// ---------------------------------------------------------------- verify_quotes, locate "pdf"

/// The folders a manuscript PDF is never read from: the library's, and Lunta's own for agents.
fn refused_folders() -> Vec<PathBuf> {
    vec![library_root(), agent_home::handoff_dir(), agent_home::agent_cache_dir()]
}

/// Whether `p` is `dir` or inside it, by whole components (case aside on the Mac and Windows,
/// where the disks usually ignore it: the careful answer).
fn inside(p: &std::path::Path, dir: &std::path::Path) -> bool {
    let fold = cfg!(any(target_os = "macos", windows));
    let key = |c: std::path::Component| {
        let s = c.as_os_str().to_string_lossy().to_string();
        if fold { s.to_lowercase() } else { s }
    };
    let mut pc = p.components();
    dir.components().all(|d| pc.next().is_some_and(|x| key(x) == key(d)))
}

/// The one check of a manuscript PDF an agent names by path; the file to read, made canonical
/// (links and `..` resolved). An absolute path ("~/" for the home folder) to a PDF under 200 MB,
/// not inside `refused` (the library's folder: papers there, the confidential ones too, are
/// read through Lunta's tools, which leave out the ones kept away from AI).
///
/// Approved manuscript folders (branch agent-files, `lunta_core::agent_folders`) will make this
/// stricter: once they are in, swap the checks before the extension's for
/// `read_scope(lib).check(&path)?`, which also refuses the library.
fn manuscript_pdf(path: &str, refused: &[PathBuf]) -> Result<PathBuf, String> {
    let path = path.trim();
    let p = match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    };
    if !p.is_absolute() {
        return Err("path: the manuscript PDF's absolute path".into());
    }
    let c = std::fs::canonicalize(&p).map_err(|_| format!("can't open {}", p.display()))?;
    for r in refused.iter().filter(|r| r.is_absolute()) {
        let rc = std::fs::canonicalize(r).unwrap_or_else(|_| r.clone());
        if inside(&c, &rc) || inside(&p, r) {
            return Err("path: that file is in Lunta's own folders (the library); a paper in the library is checked by its paper_id, \
                and papers kept away from AI not at all"
                .into());
        }
    }
    let ext = c.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if ext != "pdf" {
        return Err(format!("path: a PDF (the typeset manuscript), not {}", if ext.is_empty() { "a file without an extension".to_string() } else { format!(".{ext}") }));
    }
    let meta = std::fs::metadata(&c).map_err(|e| format!("can't read {}: {e}", c.display()))?;
    if !meta.is_file() || meta.len() > 200_000_000 {
        return Err(format!("{} isn't a PDF file under 200 MB", p.display()));
    }
    Ok(c)
}

fn spot_json(s: &PdfSpot) -> Value {
    let mut v = json!({
        "place": s.label, "page": s.page, "pdf_page": s.pdf_page,
        "line": s.line, "line_end": s.line_end, "line_numbers": s.line_kind.key(),
        "counted_line": s.counted_line, "counted_line_end": s.counted_line_end,
        "pdf_text": s.text,
    });
    if s.pdf_page_end != s.pdf_page {
        v["page_end"] = json!(s.page_end);
        v["pdf_page_end"] = json!(s.pdf_page_end);
    }
    if s.column > 0 {
        v["column"] = json!(if s.column == 1 { "left" } else { "right" });
    }
    v
}

fn quote_json(quote: &str, q: &PdfQuote, claimed: Option<&str>) -> Value {
    let mut v = json!({"quote": quote, "status": q.status.key()});
    match q.status {
        PdfQuoteStatus::Exact | PdfQuoteStatus::Near => v["location"] = spot_json(&q.spots[0]),
        PdfQuoteStatus::Ambiguous => {
            v["occurrences"] = json!(q.occurrences);
            v["candidates"] = json!(q.spots.iter().map(spot_json).collect::<Vec<_>>());
        }
        PdfQuoteStatus::Missing => {}
    }
    if q.status == PdfQuoteStatus::Near {
        v["actual_text"] = json!(q.actual);
        v["similarity"] = json!((q.similarity * 100.0).round() / 100.0);
        if !q.differences.is_empty() {
            v["differences"] = json!(q.differences);
        }
    }
    if let Some(c) = claimed.map(str::trim).filter(|c| !c.is_empty()) {
        let k = check_claim(q, c);
        let mut check = json!({"verdict": k.verdict, "page": k.page, "line": k.line});
        if q.status == PdfQuoteStatus::Ambiguous {
            check["candidate"] = json!(k.spot);
        }
        v["claimed"] = json!(c);
        v["claimed_check"] = check;
    }
    v
}

fn locate_quotes(lib: &Library, a: &Value) -> Result<Value, String> {
    let quotes: Vec<(String, Option<String>)> = match a.get("quotes") {
        Some(Value::Array(v)) => v
            .iter()
            .filter_map(|q| match q {
                Value::String(s) => Some((s.clone(), None)),
                Value::Object(_) => Some((q.get("quote")?.as_str()?.to_string(), arg_str(q, "claimed"))),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
            Ok(v @ Value::Array(_)) => {
                let mut b = a.clone();
                b["quotes"] = v;
                return locate_quotes(lib, &b);
            }
            _ => vec![(s.clone(), None)],
        },
        _ => vec![],
    };
    let quotes: Vec<(String, Option<String>)> = quotes.into_iter().map(|(q, c)| (q.trim().to_string(), c)).filter(|(q, _)| !q.is_empty()).collect();
    if quotes.is_empty() {
        return Err("quotes is required: a list of {quote, claimed} (or strings)".into());
    }
    if quotes.len() > 100 {
        return Err("at most 100 quotes per call".into());
    }
    let (lines, source) = if let Some(path) = arg_str(a, "path").filter(|p| !p.trim().is_empty()) {
        let c = manuscript_pdf(&path, &refused_folders())?;
        (pdf_lines(&c.display().to_string())?, json!({"path": c.display().to_string()}))
    } else if let Some(id) = arg_str(a, "paper_id") {
        let p = lib.paper(id.clone()).ok_or(format!("no paper with id {id}"))?;
        let path = lib.file_path(id.clone(), FileKind::Pdf).ok_or("This paper has no PDF in Lunta")?;
        if lib.file_status(id.clone(), FileKind::Pdf) != FileStatus::Local {
            return Err("The PDF isn't downloaded on this computer yet (open it in Lunta once)".into());
        }
        (pdf_lines(&path)?, json!({"paper_id": id, "title": p.meta.title}))
    } else {
        return Err("locate \"pdf\" needs path (the typeset manuscript PDF) or paper_id (a paper's own PDF)".into());
    };
    let loc = PdfLocator::new(&lines);
    if loc.is_empty() {
        return Err("The PDF has no text layer (a scanned PDF?): its quotations can't be located".into());
    }
    let results: Vec<Value> = quotes.iter().map(|(q, c)| quote_json(q, &loc.locate(q), c.as_deref())).collect();
    let count = |k: &str| results.iter().filter(|r| r["status"] == k).count();
    let page_numbers = if loc.pages_printed() { "printed" } else { "pdf" };
    let line_numbers = if loc.lines_printed() { "printed" } else { "counted" };
    let verdicts = |k: &str| results.iter().filter(|r| r["claimed_check"]["verdict"] == k).count();
    Ok(json!({
        "source": source,
        "page_numbers": page_numbers,
        "line_numbers": line_numbers,
        "how_to_read": loc.how_to_read(),
        "exact": count("exact"), "near": count("near"), "ambiguous": count("ambiguous"), "missing": count("missing"),
        "claimed": {"correct": verdicts("correct"), "close": verdicts("close"), "other_numbering": verdicts("other_numbering"),
            "wrong": verdicts("wrong"), "not_found": verdicts("not_found"), "no_place_given": verdicts("no_place_given")},
        "quotes": results,
        "note": "exact: in the PDF word for word (spacing, hyphens at line ends, punctuation and case aside). near: the PDF says nearly \
            that (actual_text): the letter's quote isn't the final wording. ambiguous: there more than once; candidates lists the places \
            (with claimed, the one that fits best). missing: not in this PDF, so the change may not have been made or was reworded: \
            read the pages around the stated place before saying so. Place: \"p.\" and \"l.\" as how_to_read says; counted_line is always \
            the line counted on the page.",
    }))
}

// ---------------------------------------------------------------- prompts

const PROMPTS: &[(&str, &str, &str, &[(&str, &str, bool)])] = &[
    ("shared_datasets", "Check for shared datasets",
     "Before calling studies independent: which papers in a folder name the same data repository records (GEO, SRA, PRIDE, Zenodo, …), and what that does and doesn't show.",
     &[("folder", "The Lunta folder (collection) with the studies; empty for the whole library", false),
       ("claim", "The synthesis sentence you want to write, e.g. \"three independent cohorts replicated this\"", false)]),
    ("response_letter", "Check a response letter",
     "Check each revision a response to reviewers promises (\"page 12, line 4\") against the final typeset PDF: is the quoted text there, and at the place stated?",
     &[("response_letter", "The response letter: its text, or the path of a file you can read", true),
       ("manuscript_pdf", "Absolute path of the final typeset manuscript PDF", true)]),
];

pub(crate) fn prompts() -> Vec<Value> {
    PROMPTS
        .iter()
        .map(|(name, title, desc, args)| {
            json!({
                "name": name, "title": title, "description": desc,
                "arguments": args.iter().map(|(n, d, r)| json!({"name": n, "description": d, "required": r})).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// A prompt's messages; None for a prompt not here.
pub(crate) fn get_prompt(name: &str, args: &Value) -> Option<Result<Value, String>> {
    let (_, title, _, defs) = PROMPTS.iter().find(|p| p.0 == name)?;
    let arg = |k: &str| arg_str(args, k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    for (k, _, required) in defs.iter() {
        if *required && arg(k).is_none() {
            return Some(Err(format!("{k} is required")));
        }
    }
    let text = match name {
        "shared_datasets" => format!(
            "Check whether the studies {} share underlying data{}. Use dataset_ids{}. For each identifier in `shared`, read every \
             paper's mentions (paper_text, section_kind) and say, for each paper, whether it deposited the data, reused it or only cited \
             it, quoting the sentence; say \"unclear\" when the text doesn't tell. Then group the papers that rest on the same records. \
             Be explicit about the limits: no shared identifier says nothing about independence (the same samples can be under other \
             accessions, a GEO series and its samples aren't matched, a cohort may have no accession at all, and papers without text \
             in Lunta weren't read: give coverage). Look at Methods for named cohorts or biobanks the papers share, and list them as \
             possible overlaps to check, not as findings. Don't look anything up online unless I ask, and don't call studies \
             independent on this evidence alone.",
            match arg("folder") { Some(f) => format!("in my Lunta folder \"{f}\""), None => "in my Lunta library".into() },
            match arg("claim") { Some(c) => format!(" before I write: \"{c}\""), None => String::new() },
            match arg("folder") { Some(f) => format!(" with collection \"{f}\""), None => String::new() }),
        "response_letter" => {
            let letter = arg("response_letter").unwrap_or_default();
            let what = if letter.starts_with('/') || letter.starts_with("~/") || letter.chars().nth(1) == Some(':') {
                format!("the file at {letter} (read it yourself; Lunta doesn't)")
            } else {
                format!("this text:\n\n{letter}\n\n")
            };
            format!(
                "Check my response to the reviewers, {what}, against the final typeset manuscript PDF at {}.\n\n\
                 1. Go through the letter comment by comment and list every revision it promises: the reviewer's request, what the reply \
                 says was changed, the place it states (\"page 12, line 4\") and any new or changed text it quotes.\n\
                 2. For the quoted text, call verify_quotes with locate \"pdf\", path set to the PDF, and each quote with claimed set to \
                 the stated place (up to 100 per call). Quote the letter's text exactly as it gives it.\n\
                 3. Report a table, in the letter's order: comment, promised change, stated place, where it is in the PDF (place), and \
                 the result: correct; close (a line or two off); other numbering (the letter counted pages or lines another way: say \
                 which, from how_to_read); wrong place (give the right one); near (the final wording differs: show it); ambiguous (say \
                 which candidate fits); missing (the text isn't in the PDF).\n\
                 4. For promised changes the letter doesn't quote, say they can't be checked automatically and where to look; read the \
                 PDF there yourself only if you can open it.\n\
                 5. End with the list I must fix before submitting, most serious first: promises with no change in the PDF, then wrong \
                 places, then wording that differs.\n\n\
                 Never say a revision is missing with certainty: a missing quote may have been reworded. Don't change any file. This \
                 is for my own manuscript; manuscripts I review for a journal are confidential and stay out of it.",
                arg("manuscript_pdf").unwrap_or_default()
            )
        }
        _ => return None,
    };
    Some(Ok(json!({"description": title, "messages": [{"role": "user", "content": {"type": "text", "text": text}}]})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lunta-mcp-dl-{name}-{}", uuid_like()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn dataset_ids_lists_shared_records_with_their_sentences() {
        let dir = temp("datasets");
        let lib = Library::open(dir.join("lib").display().to_string(), dir.join("cache").display().to_string(), "t".into()).unwrap();
        let add = |t: &str, text: &str| lib.add_paper(PaperMeta { title: t.into(), authors: vec!["Ann Berg".into()], date: "2024".into(), ..Default::default() }, None, None, Some(text.into())).unwrap().id;
        let a = add("Microglia atlas", "Methods\nWe reanalysed the public data set GSE123456 from GEO.\n");
        let b = add("Second atlas", "Data availability\nThe data have been deposited in GEO under accession GSE123456 and at 10.5281/zenodo.42.\n");
        let c = add("Unrelated", "Methods\nNo accession here.\n");
        let r = call(&lib, "dataset_ids", &json!({"ids": [a, b, c]})).unwrap();
        assert_eq!(r["shared"][0]["id"], json!("GSE123456"), "{r}");
        assert_eq!(r["shared"][0]["papers"].as_array().unwrap().len(), 2);
        assert_eq!((r["coverage"]["searched"].as_u64(), r["coverage"]["with_identifiers"].as_u64()), (Some(3), Some(2)));
        let pb = r["papers"].as_array().unwrap().iter().find(|p| p["paper_id"] == json!(b)).unwrap();
        assert_eq!(pb["identifiers"][0]["mentions"][0]["section_kind"], json!("data_availability"));
        assert!(pb["identifiers"][0]["mentions"][0]["paper_text"].as_str().unwrap().starts_with("The data have been deposited"));
        assert_eq!(pb["identifiers"].as_array().unwrap().len(), 2);
        let r = call(&lib, "dataset_ids", &json!({"ids": [b], "shared_only": true})).unwrap();
        assert!(r["papers"].as_array().unwrap().is_empty(), "{r}");
        assert!(call(&lib, "dataset_ids", &json!({"ids": ["nope"]})).unwrap_err().contains("no paper with id nope"));
        let t = tools().as_array().unwrap().iter().find(|t| t["name"] == "dataset_ids").cloned().unwrap();
        assert_eq!(t["annotations"]["readOnlyHint"], json!(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_quotes_takes_locate_and_claimed() {
        let t = tools().as_array().unwrap().iter().find(|t| t["name"] == "verify_quotes").cloned().unwrap();
        assert_eq!(t["inputSchema"]["properties"]["locate"]["enum"], json!(["text", "pdf"]));
        assert!(t["inputSchema"]["properties"]["quotes"]["items"]["anyOf"][1]["properties"]["claimed"].is_object());
        assert!(t["description"].as_str().unwrap().contains("locate \"pdf\""));
        let dir = temp("locate");
        let lib = Library::open(dir.join("lib").display().to_string(), dir.join("cache").display().to_string(), "t".into()).unwrap();
        assert!(call(&lib, "verify_quotes", &json!({"quotes": ["x"], "locate": "pdf"})).unwrap_err().contains("needs path"));
        assert!(call(&lib, "verify_quotes", &json!({"quotes": ["x"], "locate": "pages"})).unwrap_err().contains("not \"pages\""));
        assert!(call(&lib, "verify_quotes", &json!({"quotes": ["x"], "locate": "pdf", "path": "draft.pdf"})).unwrap_err().contains("absolute path"));
        // the plain check is untouched
        assert!(call(&lib, "verify_quotes", &json!({"quotes": ["x y z"], "locate": "text"})).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_manuscript_pdf_is_never_read_from_the_library_folder() {
        let dir = temp("paths");
        let library = dir.join("Library");
        let papers = library.join("papers/abc");
        let ms = dir.join("Revision");
        std::fs::create_dir_all(&papers).unwrap();
        std::fs::create_dir_all(&ms).unwrap();
        std::fs::write(papers.join("paper.pdf"), b"%PDF-1.4").unwrap();
        std::fs::write(ms.join("final.pdf"), b"%PDF-1.4").unwrap();
        std::fs::write(ms.join("letter.docx"), b"PK").unwrap();
        let refused = [library.clone()];
        assert_eq!(manuscript_pdf(&ms.join("final.pdf").display().to_string(), &refused).unwrap(), std::fs::canonicalize(ms.join("final.pdf")).unwrap());
        for bad in [papers.join("paper.pdf"), ms.join("../Library/papers/abc/paper.pdf")] {
            let e = manuscript_pdf(&bad.display().to_string(), &refused).unwrap_err();
            assert!(e.contains("Lunta's own folders"), "{}: {e}", bad.display());
        }
        // by a link from outside, too
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(papers.join("paper.pdf"), ms.join("linked.pdf")).unwrap();
            assert!(manuscript_pdf(&ms.join("linked.pdf").display().to_string(), &refused).unwrap_err().contains("Lunta's own folders"));
        }
        assert!(manuscript_pdf(&ms.join("letter.docx").display().to_string(), &refused).unwrap_err().contains("not .docx"));
        assert!(manuscript_pdf(&ms.join("missing.pdf").display().to_string(), &refused).unwrap_err().contains("can't open"));
        assert!(manuscript_pdf("Revision/final.pdf", &refused).unwrap_err().contains("absolute path"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_prompts_need_their_arguments_and_say_the_limits() {
        assert_eq!(prompts().len(), PROMPTS.len());
        assert!(get_prompt("evidence_table", &json!({})).is_none());
        assert!(get_prompt("response_letter", &json!({"response_letter": "We changed it."})).unwrap().unwrap_err().contains("manuscript_pdf is required"));
        let p = get_prompt("response_letter", &json!({"response_letter": "~/Revision/letter.docx", "manuscript_pdf": "/tmp/final.pdf"})).unwrap().unwrap();
        let text = p["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(text.contains("locate \"pdf\"") && text.contains("claimed") && text.contains("/tmp/final.pdf") && text.contains("read it yourself"), "{text}");
        let p = get_prompt("shared_datasets", &json!({"folder": "MS cohorts"})).unwrap().unwrap();
        let text = p["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(text.contains("no shared identifier says nothing about independence") && text.contains("collection \"MS cohorts\""), "{text}");
    }
}
