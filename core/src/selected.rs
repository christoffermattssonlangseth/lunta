//! Selected publications for a grant application or CV: a few of the researcher's own papers,
//! numbered, in one of the built-in citation styles, with the researcher's name in bold and an
//! optional contribution statement under each ("I designed the study and wrote the first draft").
//!
//! The name is the app's to keep (on the device, never in the library); it is only passed in here
//! to find the researcher in each author list. Contribution statements are kept in the library's
//! logs (`OpKind::SetContribution`), so they sync and can be used again for the next application.

use crate::export::{ascii_fold, citation, split_name};
use crate::model::*;
use crate::store::OpKind;
use crate::Library;

/// The list in three forms, for the clipboard and for files.
#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct SelectedPublications {
    /// "1. Kukanja, P., **Langseth, C. M.**, … *Cell*…", a contribution line under each.
    pub markdown: String,
    /// The same as a whole HTML document Word, Pages and Google Docs open as it is (a numbered
    /// list, the name in <b>, titles of journals in <i>).
    pub html: String,
    /// Plain text without the markup (for a grant portal's text box).
    pub plain: String,
    /// Papers among them whose authors don't include the name (none, or check the name).
    pub not_found: Vec<String>,
}

/// One paper of the list: its details and the researcher's contribution to it ("" for none).
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct SelectedPaper {
    pub paper: Paper,
    pub contribution: String,
}

/// Letters folded to ASCII, lower case, hyphens and dots as spaces: "Mattsson-Langseth" →
/// "mattsson langseth".
fn fold(s: &str) -> String {
    ascii_fold(s)
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The ways the researcher writes their name, from what they typed: variants separated by ";"
/// ("Christoffer Mattsson Langseth; C. M. Langseth"). Each is (family, given), folded.
fn variants(my_name: &str) -> Vec<(String, String)> {
    my_name
        .split(';')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| {
            let (f, g) = split_name(v);
            (fold(&f), fold(&g))
        })
        .filter(|(f, _)| !f.is_empty())
        .collect()
}

/// Whether an author (as the paper's record gives it) is the researcher: the same last word of the
/// family name ("Langseth" in "Mattsson Langseth", accents and hyphens aside) and, where both
/// have given names, the same first initial.
fn is_me(author: &str, me: &[(String, String)]) -> bool {
    let (f, g) = split_name(author);
    let (f, g) = (fold(&f), fold(&g));
    let last = |s: &str| s.rsplit(' ').next().unwrap_or("").to_string();
    me.iter().any(|(mf, mg)| {
        if last(&f) != last(mf) || f.is_empty() {
            return false;
        }
        let (gi, mi) = (g.chars().next(), mg.chars().next());
        match (gi, mi) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    })
}

/// Where the researcher is in the paper's author list (from 0), if they are.
pub fn author_position(meta: &PaperMeta, my_name: &str) -> Option<usize> {
    let me = variants(my_name);
    if me.is_empty() {
        return None;
    }
    meta.authors.iter().position(|a| is_me(a, &me))
}

/// Whether the name is among the paper's authors (for listing "your papers").
#[uniffi::export]
pub fn is_author_of(meta: PaperMeta, my_name: String) -> bool {
    author_position(&meta, &my_name).is_some()
}

const OPEN: char = '\u{E010}';
const CLOSE: char = '\u{E011}';

/// The paper's citation with the researcher's name between `OPEN` and `CLOSE`. The citation is
/// made again with a stand-in for the researcher; where the two differ is the
/// name as the style writes it ("Langseth, C. M.", "Langseth CM", "C. M. Langseth"). When the
/// style leaves them out ("Kukanja, P. et al."), the name and their place are added after the
/// authors' part: "[**Christoffer M. Langseth**, author 12 of 30]".
fn marked_citation(p: &Paper, style: CitationStyle, my_name: &str) -> (String, bool) {
    let plain = citation(p, style);
    let Some(i) = author_position(&p.meta, my_name) else { return (plain, false) };
    // two stand-ins (letters, or the details' clean-up would drop the author): a name can share
    // its first or last letters with one of them, not with both
    let a: Vec<char> = plain.chars().collect();
    let (mut pre, mut suf) = (a.len(), a.len());
    for stand_in in ["Qxqx Qxqx", "Jzjz Jzjz"] {
        let mut other = p.clone();
        other.meta.authors[i] = stand_in.into();
        let b: Vec<char> = citation(&other, style).chars().collect();
        let pr = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let max_suf = a.len().min(b.len()) - pr;
        let sf = a.iter().rev().zip(b.iter().rev()).take(max_suf).take_while(|(x, y)| x == y).count();
        pre = pre.min(pr);
        suf = suf.min(sf);
    }
    if pre + suf > a.len() {
        suf = a.len() - pre;
    }
    let (start, mut end) = (pre, a.len() - suf);
    if start >= end {
        // left out of the shortened author list
        let n = p.meta.authors.len();
        let note = format!(" [{OPEN}{}{CLOSE}, author {} of {n}]", p.meta.authors[i].trim(), i + 1);
        return (format!("{}{note}", plain.trim_end()), true);
    }
    // the stand-in's "." after its initial matches the name's last one: "C. M." not "C. M"
    if a.get(end) == Some(&'.') && end >= 1 && a[end - 1].is_alphabetic() && (end == 1 || matches!(a[end - 2], ' ' | '.' | '-')) {
        end += 1;
    }
    let mut out: String = a[..start].iter().collect();
    out.push(OPEN);
    out.extend(&a[start..end]);
    out.push(CLOSE);
    out.extend(&a[end..]);
    (out, true)
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A citation as the styles write it (*italics*, **bold**) with the name marks, as HTML.
fn citation_html(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let (mut em, mut strong) = (false, false);
    let mut i = 0;
    while i < cs.len() {
        match cs[i] {
            OPEN => out += "<b>",
            CLOSE => out += "</b>",
            '*' if cs.get(i + 1) == Some(&'*') => {
                out += if strong { "</b>" } else { "<b>" };
                strong = !strong;
                i += 1;
            }
            '*' => {
                out += if em { "</i>" } else { "<i>" };
                em = !em;
            }
            c => out += &html_escape(&c.to_string()),
        }
        i += 1;
    }
    if em {
        out += "</i>";
    }
    if strong {
        out += "</b>";
    }
    out
}

fn citation_plain(s: &str) -> String {
    s.chars().filter(|c| !matches!(*c, '*' | OPEN | CLOSE)).collect()
}

fn citation_markdown(s: &str) -> String {
    s.replace([OPEN, CLOSE], "**")
}

/// One line of text: a statement typed with line breaks reads as one.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The list, numbered in the given order. `my_name` as the researcher typed it (variants
/// separated by ";"); empty: no name in bold.
#[uniffi::export]
pub fn selected_publications(papers: Vec<SelectedPaper>, my_name: String, style: CitationStyle) -> SelectedPublications {
    let mut out = SelectedPublications::default();
    let mut items = Vec::new();
    for (n, sp) in papers.iter().enumerate() {
        let (cite, found) = marked_citation(&sp.paper, style, &my_name);
        if !found && !my_name.trim().is_empty() {
            out.not_found.push(sp.paper.id.clone());
        }
        let statement = one_line(&sp.contribution);
        let num = n + 1;
        out.markdown += &format!("{num}. {}\n", citation_markdown(&cite));
        out.plain += &format!("{num}. {}\n", citation_plain(&cite));
        let mut li = format!("<li><p style=\"margin:0 0 4pt 0\">{}</p>", citation_html(&cite));
        if !statement.is_empty() {
            // indented under the item (a Markdown list item's own paragraph)
            out.markdown += &format!("\n   *Contribution:* {}\n", statement.replace('*', "\\*"));
            out.plain += &format!("   Contribution: {statement}\n");
            li += &format!("<p style=\"margin:0 0 4pt 0\"><i>Contribution:</i> {}</p>", html_escape(&statement));
        }
        out.markdown += "\n";
        out.plain += "\n";
        items.push(li + "</li>");
    }
    out.markdown = out.markdown.trim_end().to_string() + "\n";
    out.plain = out.plain.trim_end().to_string() + "\n";
    out.html = format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Selected publications</title></head>\n\
         <body style=\"font-family: Calibri, Arial, Helvetica, sans-serif; font-size: 11pt\">\n<ol>\n{}\n</ol>\n</body></html>\n",
        items.join("\n")
    );
    out
}

#[uniffi::export]
impl Library {
    /// The researcher's contribution to the paper, as they wrote it for a selected-publications
    /// list ("" for none).
    pub fn contribution(&self, id: String) -> String {
        self.inner.lock().unwrap().state.contributions.get(&id).cloned().unwrap_or_default()
    }

    /// Keeps the researcher's contribution to the paper (synced; empty: none).
    pub fn set_contribution(&self, id: String, text: String) -> Result<()> {
        let text = text.trim().to_string();
        {
            let g = self.inner.lock().unwrap();
            if !g.state.papers.contains_key(&id) {
                return Err(CoreError::NotFound(id));
            }
            if g.state.contributions.get(&id).cloned().unwrap_or_default() == text {
                return Ok(());
            }
        }
        self.op(OpKind::SetContribution { paper: id, text })
    }

    /// The papers in the library the name is an author of, newest first.
    pub fn papers_by_author(&self, my_name: String) -> Vec<Paper> {
        let mut ps: Vec<Paper> =
            self.full_papers(PaperFilter::default(), SortKey::Added).into_iter().filter(|p| author_position(&p.meta, &my_name).is_some()).collect();
        ps.sort_by(|a, b| b.meta.date.cmp(&a.meta.date).then(b.added.cmp(&a.added)));
        ps
    }

    /// The selected-publications list of the papers (in this order), with their contribution
    /// statements. Unknown ids are left out.
    pub fn selected_publications(&self, ids: Vec<String>, my_name: String, style: CitationStyle) -> SelectedPublications {
        let papers = ids
            .into_iter()
            .filter_map(|id| self.paper(id.clone()).map(|paper| SelectedPaper { contribution: self.contribution(id), paper }))
            .collect();
        selected_publications(papers, my_name, style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, authors: &[&str]) -> Paper {
        Paper {
            id: id.into(),
            meta: PaperMeta {
                title: "Cellular architecture of lesions".into(),
                authors: authors.iter().map(|a| a.to_string()).collect(),
                date: "2024".into(),
                journal: "Cell".into(),
                volume: "187".into(),
                pages: "1990-2009".into(),
                doi: "10.1016/j.cell.2024.02.030".into(),
                ..Default::default()
            },
            added: 0,
            modified: 0,
            has_pdf: false,
            has_epub: false,
            has_audio: false,
            read: false,
            starred: false,
            must_read: false,
            collections: vec![],
            tags: vec![],
            annotation_count: 0,
            cite_key: String::new(),
            keep_from_ai: false, no_lookups: false,
        }
    }

    fn sp(p: Paper, c: &str) -> SelectedPaper {
        SelectedPaper { paper: p, contribution: c.into() }
    }

    #[test]
    fn selected_publications_bold_the_name_in_every_style() {
        let p = paper("a", &["Petra Kukanja", "Christoffer M. Langseth", "Gonçalo Castelo-Branco"]);
        for style in CitationStyle::ALL {
            let r = selected_publications(vec![sp(p.clone(), "")], "Christoffer Langseth".into(), style);
            assert!(r.not_found.is_empty(), "{style:?}");
            let bold = r.markdown.split("**").nth(1).unwrap_or("").to_string();
            assert!(bold.contains("Langseth") && !bold.contains("Kukanja") && !bold.contains("Castelo"), "{style:?}: {}", r.markdown);
            assert!(r.html.contains("<b>") && r.html.contains("Langseth"), "{style:?}");
            assert!(!r.plain.contains('*') && !r.plain.contains(OPEN), "{style:?}");
        }
        let apa = selected_publications(vec![sp(p.clone(), "")], "Langseth, C.".into(), CitationStyle::Apa);
        assert!(apa.markdown.starts_with("1. Kukanja, P., **Langseth, C. M.**, & Castelo-Branco, G. (2024)."), "{}", apa.markdown);
        let van = selected_publications(vec![sp(p, "")], "C Langseth".into(), CitationStyle::Vancouver);
        assert!(van.markdown.starts_with("1. Kukanja P, **Langseth CM**, Castelo-Branco G."), "{}", van.markdown);
    }

    #[test]
    fn selected_publications_match_accents_hyphens_and_variants() {
        let p = paper("a", &["José Müller-Lüdenscheidt", "Anna Smith"]);
        let r = selected_publications(vec![sp(p.clone(), "")], "Jose Muller Ludenscheidt".into(), CitationStyle::Apa);
        assert!(r.markdown.contains("**Müller-Lüdenscheidt, J.**"), "{}", r.markdown);
        // a family name in two words, written with or without the first
        let q = paper("b", &["Christoffer Mattsson Langseth", "Anna Smith"]);
        assert!(author_position(&q.meta, "Christoffer Langseth").is_some());
        assert!(author_position(&paper("c", &["C. M. Langseth"]).meta, "Christoffer Mattsson Langseth").is_some());
        // another initial is someone else
        assert!(author_position(&paper("d", &["Kari Langseth"]).meta, "Christoffer Langseth").is_none());
        // variants separated by ";"
        assert_eq!(author_position(&q.meta, "Nobody; A. Smith"), Some(1));
        let none = selected_publications(vec![sp(paper("e", &["Anna Smith"]), "")], "Christoffer Langseth".into(), CitationStyle::Apa);
        assert_eq!(none.not_found, vec!["e".to_string()]);
        assert!(!none.markdown.contains("**"));
    }

    #[test]
    fn selected_publications_keep_a_name_cut_by_et_al() {
        let mut authors: Vec<String> = (1..=30).map(|i| format!("Given{i} Family{i}")).collect();
        authors[11] = "Christoffer Langseth".into();
        let refs: Vec<&str> = authors.iter().map(String::as_str).collect();
        let p = paper("a", &refs);
        let r = selected_publications(vec![sp(p, "")], "Christoffer Langseth".into(), CitationStyle::Nature);
        assert!(r.markdown.contains("et al.") && r.markdown.contains("[**Christoffer Langseth**, author 12 of 30]"), "{}", r.markdown);
        assert!(r.not_found.is_empty());
    }

    #[test]
    fn selected_publications_statements_and_escaping() {
        let mut p = paper("a", &["Anna Smith", "Ola Nordmann"]);
        p.meta.journal = "R&D <Letters>".into();
        let q = paper("b", &["Ola Nordmann"]);
        let r = selected_publications(
            vec![sp(p, "I designed the study\nand wrote <the> first *draft*."), sp(q, "")],
            "Ola Nordmann".into(),
            CitationStyle::Apa,
        );
        assert!(r.markdown.contains("\n   *Contribution:* I designed the study and wrote <the> first \\*draft\\*.\n"), "{}", r.markdown);
        assert!(r.markdown.contains("\n\n2. **Nordmann, O.**"), "{}", r.markdown);
        assert!(r.plain.contains("   Contribution: I designed the study and wrote <the> first *draft*.\n"), "{}", r.plain);
        assert!(r.html.contains("<i>R&amp;D &lt;Letters&gt;</i>"), "{}", r.html);
        assert!(r.html.contains("<i>Contribution:</i> I designed the study and wrote &lt;the&gt; first *draft*.</p>"), "{}", r.html);
        assert!(r.html.contains("<ol>") && r.html.matches("<li>").count() == 2);
        // no name: nothing in bold, nothing missing
        let plain = selected_publications(vec![sp(paper("c", &["Ola Nordmann"]), "")], String::new(), CitationStyle::Apa);
        assert!(plain.not_found.is_empty() && !plain.markdown.contains("**"));
    }

    #[test]
    fn contributions_sync_and_go_with_the_paper() {
        let root = std::env::temp_dir().join(format!("lunta-test-{}", uuid::Uuid::new_v4())).join("lib");
        std::fs::create_dir_all(&root).unwrap();
        let open = |dev: &str| {
            let cache = root.parent().unwrap().join(format!("cache-{dev}"));
            Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), dev.into()).unwrap()
        };
        let mac = open("mac");
        let p = mac.add_paper(paper("x", &["Ola Nordmann"]).meta, None, None, None).unwrap();
        mac.set_contribution(p.id.clone(), "  I wrote it.  ".into()).unwrap();
        assert_eq!(mac.contribution(p.id.clone()), "I wrote it.");
        let phone = open("iphone");
        assert_eq!(phone.contribution(p.id.clone()), "I wrote it.");
        assert_eq!(phone.papers_by_author("O. Nordmann".into()).len(), 1);
        let r = phone.selected_publications(vec![p.id.clone(), "missing".into()], "Ola Nordmann".into(), CitationStyle::Apa);
        assert!(r.markdown.contains("Contribution:* I wrote it.") && !r.markdown.contains("2. "), "{}", r.markdown);
        phone.set_contribution(p.id.clone(), String::new()).unwrap();
        mac.refresh().unwrap();
        assert_eq!(mac.contribution(p.id.clone()), "");
        mac.set_contribution(p.id.clone(), "Again.".into()).unwrap();
        mac.delete_paper(p.id.clone()).unwrap();
        assert_eq!(mac.contribution(p.id.clone()), "");
        mac.restore_paper(p.id.clone()).unwrap();
        assert_eq!(mac.contribution(p.id.clone()), "Again.");
        assert!(mac.set_contribution("missing".into(), "x".into()).is_err());
    }
}
