//! Quick Cite in any app: a citation in the form a plain-text document wants (Pandoc `[@key]`,
//! Typst `@key`, LaTeX `\cite{key}`, or "(Smith et al., 2021)" for Pages, mail and slides), and
//! the CSL-JSON file Lunta keeps for Pandoc and Quarto ("Keep CSL-JSON File Updated…").

use crate::model::*;
use crate::Library;

/// How Quick Cite writes a citation.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiteForm {
    /// `[@key]`, `[@a; @b]`: Pandoc, Quarto, Obsidian.
    Pandoc,
    /// `@key`, `@a @b`: Typst.
    AtKey,
    /// `\cite{a,b}`.
    Latex,
    /// "(Smith et al., 2021)", "(Smith et al., 2021; Lee, 2020)": author and year, APA-like.
    AuthorYear,
}

/// The citation of papers (with their keys, in order) in a form. "" when there is none.
pub fn cite_as(papers: &[(Paper, String)], form: CiteForm) -> String {
    if papers.is_empty() {
        return String::new();
    }
    let keys: Vec<String> = papers.iter().map(|(_, k)| k.clone()).collect();
    match form {
        CiteForm::Pandoc => format!("[{}]", keys.iter().map(|k| format!("@{k}")).collect::<Vec<_>>().join("; ")),
        CiteForm::AtKey => keys.iter().map(|k| format!("@{k}")).collect::<Vec<_>>().join(" "),
        CiteForm::Latex => crate::export::latex_cite(&keys),
        CiteForm::AuthorYear => {
            let parts: Vec<String> = papers
                .iter()
                .map(|(p, _)| {
                    let one = crate::export::in_text_citation(&crate::worktype::for_export(&p.meta));
                    one.trim_start_matches('(').trim_end_matches(')').to_string()
                })
                .collect();
            format!("({})", parts.join("; "))
        }
    }
}

/// CSL-JSON (an array, one item per paper, ids their citation keys) as Pandoc and Quarto read it.
pub fn csl_json(papers: &[(Paper, String)]) -> String {
    let items: Vec<serde_json::Value> = papers.iter().map(|(p, k)| crate::csl::csl_json(p, k)).collect();
    let mut s = serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".into());
    s.push('\n');
    s
}

#[uniffi::export]
impl Library {
    /// The papers' citation in a Quick Cite form (`CiteForm`), their keys fixed as they are used.
    /// Unknown ids are left out; "" if none is known.
    pub fn cite_as(&self, ids: Vec<String>, form: CiteForm) -> String {
        cite_as(&self.keyed(ids), form)
    }

    /// The papers as CSL-JSON, with their citation keys as ids (which this fixes).
    pub fn export_csl_json(&self, ids: Vec<String>) -> String {
        csl_json(&self.keyed(ids))
    }

    /// The CSL-JSON file Lunta keeps for a folder (or the whole library, `None`): its papers
    /// sorted by citation key. None when there is nothing to write yet (an empty library, a folder
    /// that isn't there): leave the file as it is.
    pub fn kept_csl_json(&self, collection: Option<String>) -> Option<String> {
        if let Some(c) = &collection {
            if !self.collections().iter().any(|x| &x.id == c) {
                return None;
            }
        }
        let filter = PaperFilter { collection: collection.clone(), ..Default::default() };
        let papers = self.full_papers(filter, SortKey::Added);
        if papers.is_empty() && collection.is_none() {
            return None;
        }
        let mut keyed = self.keyed(papers.into_iter().map(|p| p.id).collect());
        keyed.sort_by_key(|(_, k)| k.to_lowercase());
        Some(csl_json(&keyed))
    }
}

impl Library {
    /// The papers in the library among `ids`, with their (now fixed) citation keys.
    fn keyed(&self, ids: Vec<String>) -> Vec<(Paper, String)> {
        let keys = self.cite_keys(ids.clone());
        let papers: Vec<Paper> = ids.into_iter().filter_map(|i| self.paper(i)).collect();
        papers.into_iter().zip(keys).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, authors: &[&str], date: &str, title: &str) -> Paper {
        Paper {
            id: id.into(),
            meta: PaperMeta { title: title.into(), authors: authors.iter().map(|a| a.to_string()).collect(), date: date.into(), journal: "Nature Methods".into(), doi: "10.1/x&y".into(), ..Default::default() },
            added: 0,
            modified: 0,
            has_pdf: false,
            has_epub: false,
            has_audio: false,
            read: false,
            starred: false,
            must_read: false,
            collections: vec![],
            tags: vec!["weak methods".into()],
            annotation_count: 0,
            cite_key: String::new(),
            keep_from_ai: false, no_lookups: false,
        }
    }

    #[test]
    fn quick_cite_forms() {
        let a = (paper("1", &["Jane Smith", "Bo Lee", "Al Wu"], "2021-03", "Signals <10 Hz & more"), "Smith2021signals".to_string());
        let b = (paper("2", &["Bo Lee"], "2020", "Maps"), "Lee2020maps".to_string());
        let one = [a.clone()];
        let two = [a, b];
        assert_eq!(cite_as(&one, CiteForm::Pandoc), "[@Smith2021signals]");
        assert_eq!(cite_as(&two, CiteForm::Pandoc), "[@Smith2021signals; @Lee2020maps]");
        assert_eq!(cite_as(&two, CiteForm::AtKey), "@Smith2021signals @Lee2020maps");
        assert_eq!(cite_as(&two, CiteForm::Latex), "\\cite{Smith2021signals,Lee2020maps}");
        assert_eq!(cite_as(&one, CiteForm::AuthorYear), "(Smith et al., 2021)");
        assert_eq!(cite_as(&two, CiteForm::AuthorYear), "(Smith et al., 2021; Lee, 2020)");
        assert_eq!(cite_as(&[], CiteForm::Pandoc), "");
    }

    #[test]
    fn csl_json_file_for_pandoc() {
        let a = (paper("1", &["Jane Smith", "Ludwig van Beethoven"], "2021-03", "Signals <10 Hz & more"), "Smith2021signals".to_string());
        let text = csl_json(&[a]);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let it = &v[0];
        assert_eq!(it["id"], "Smith2021signals");
        assert_eq!(it["type"], "article-journal");
        // no stand-ins for the engine left in the file
        assert_eq!(it["title"], "Signals <10 Hz & more");
        assert_eq!(it["DOI"], "10.1/x&y");
        assert_eq!(it["author"][0]["family"], "Smith");
        assert_eq!(it["author"][1]["non-dropping-particle"], "van");
        assert_eq!(it["issued"]["date-parts"][0][1], 3);
        assert_eq!(it["container-title"], "Nature Methods");
        // tags stay private
        assert!(!text.contains("weak methods"));
        assert!(text.chars().all(|c| !('\u{E000}'..='\u{E003}').contains(&c)));
    }

    #[test]
    fn quick_cite_in_a_library() {
        let dir = std::env::temp_dir().join(format!("lunta-quickcite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lib = Library::open(dir.join("lib").to_string_lossy().into(), dir.join("cache").to_string_lossy().into(), "dev".into()).unwrap();
        assert!(lib.kept_csl_json(None).is_none(), "an empty library leaves the file as it was");
        let meta = |t: &str, a: &str, y: &str| PaperMeta { title: t.into(), authors: vec![a.into()], date: y.into(), ..Default::default() };
        let z = lib.add_paper(meta("Zebrafish atlas", "Zed Young", "2019"), None, None, None).unwrap();
        let a = lib.add_paper(meta("Atlas of cells", "Ann Ash", "2022"), None, None, None).unwrap();
        assert_eq!(lib.cite_as(vec![z.id.clone(), "nope".into(), a.id.clone()], CiteForm::Pandoc), "[@Young2019zebrafish; @Ash2022atlas]");
        assert_eq!(lib.cite_as(vec![a.id.clone()], CiteForm::AuthorYear), "(Ash, 2022)");
        let all: serde_json::Value = serde_json::from_str(&lib.kept_csl_json(None).unwrap()).unwrap();
        let ids: Vec<&str> = all.as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["Ash2022atlas", "Young2019zebrafish"]);
        let c = lib.create_collection("Fish".into(), None).unwrap();
        lib.set_membership(c.id.clone(), z.id.clone(), true).unwrap();
        let fish: serde_json::Value = serde_json::from_str(&lib.kept_csl_json(Some(c.id.clone())).unwrap()).unwrap();
        assert_eq!(fish.as_array().unwrap().len(), 1);
        assert!(lib.kept_csl_json(Some("gone".into())).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
