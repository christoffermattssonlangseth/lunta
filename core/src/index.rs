//! Local full-text index (SQLite FTS5). Lives in the device's cache folder, never in iCloud;
//! it is derived from the library and can be deleted at any time.

use crate::model::*;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub struct Index {
    db: Connection,
}

/// What a paper's index row was built from; when it changes the row is rebuilt.
pub fn signature(meta: &PaperMeta, notes: &str, fulltext_len: u64) -> String {
    let mut h: u64 = 0xcbf29ce484222325; // FNV-1a
    for b in serde_json::to_string(meta).unwrap_or_default().bytes().chain(notes.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}-{fulltext_len}")
}

impl Index {
    pub fn open(path: &Path) -> Result<Index> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE VIRTUAL TABLE IF NOT EXISTS docs USING fts5(
                 paper_id UNINDEXED, title, authors, abstract, journal, notes, fulltext,
                 tokenize = 'unicode61 remove_diacritics 2');
             CREATE TABLE IF NOT EXISTS indexed(paper_id TEXT PRIMARY KEY, sig TEXT NOT NULL);
             CREATE VIRTUAL TABLE IF NOT EXISTS figures USING fts5(
                 paper_id UNINDEXED, kind UNINDEXED, ord UNINDEXED, image UNINDEXED, label, caption,
                 tokenize = 'unicode61 remove_diacritics 2');
             CREATE TABLE IF NOT EXISTS figures_indexed(paper_id TEXT PRIMARY KEY, sig TEXT NOT NULL);",
        )?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 1 {
            // Before version 1 a full text that could not be read was indexed as empty under its
            // file's signature, so it was never read again. Those rows (a full text on disk, none
            // in the index) are forgotten here and indexed again.
            db.execute_batch(
                "DELETE FROM indexed WHERE sig NOT LIKE 'quick-%' AND sig NOT LIKE '%-0'
                     AND paper_id IN (SELECT paper_id FROM docs WHERE fulltext = '');
                 PRAGMA user_version = 1;",
            )?;
        }
        if version < 2 {
            Self::keep_rowids(&db)?;
        }
        Ok(Index { db })
    }

    /// Version 2: `indexed` keeps each paper's `docs` rowid and `figures_indexed` the rowids of
    /// its figures, so a paper's rows are replaced or removed by rowid. `paper_id` is UNINDEXED in
    /// the FTS tables: deleting `WHERE paper_id = ?` read the whole table, for every paper, and
    /// opening a large library that was new or replaced took minutes on an iPhone (issue #7).
    /// The rowids are read from one pass over each table; rows no paper claims (or a second row
    /// of a paper) are deleted, and a paper without its row is indexed again.
    fn keep_rowids(db: &Connection) -> Result<()> {
        use std::collections::HashMap;
        let tx = db.unchecked_transaction()?;
        // (already there if the version was set back: the ids are then read again)
        let has = |table: &str, col: &str| -> Result<bool> {
            let mut st = tx.prepare(&format!("SELECT count(*) FROM pragma_table_info('{table}') WHERE name = ?1"))?;
            Ok(st.query_row([col], |r| r.get::<_, i64>(0))? > 0)
        };
        if !has("indexed", "docid")? {
            tx.execute_batch("ALTER TABLE indexed ADD COLUMN docid INTEGER;")?;
        }
        if !has("figures_indexed", "rowids")? {
            tx.execute_batch("ALTER TABLE figures_indexed ADD COLUMN rowids TEXT;")?;
        }
        // docs: one row per paper
        let mut rows: HashMap<String, Vec<i64>> = HashMap::new();
        {
            let mut st = tx.prepare("SELECT rowid, paper_id FROM docs")?;
            for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.flatten() {
                rows.entry(r.1).or_default().push(r.0);
            }
        }
        let indexed: Vec<String> = {
            let mut st = tx.prepare("SELECT paper_id FROM indexed")?;
            let v = st.query_map([], |r| r.get::<_, String>(0))?.flatten().collect();
            v
        };
        for id in indexed {
            match rows.remove(&id) {
                Some(mut ids) => {
                    ids.sort_unstable();
                    let keep = ids.pop().expect("one at least");
                    for extra in ids {
                        tx.execute("DELETE FROM docs WHERE rowid = ?1", [extra])?;
                    }
                    tx.execute("UPDATE indexed SET docid = ?1 WHERE paper_id = ?2", params![keep, id])?;
                }
                None => {
                    tx.execute("DELETE FROM indexed WHERE paper_id = ?1", [&id])?;
                }
            }
        }
        for extra in rows.into_values().flatten() {
            tx.execute("DELETE FROM docs WHERE rowid = ?1", [extra])?;
        }
        // figures: any number of rows per paper
        let mut figs: HashMap<String, Vec<i64>> = HashMap::new();
        {
            let mut st = tx.prepare("SELECT rowid, paper_id FROM figures")?;
            for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.flatten() {
                figs.entry(r.1).or_default().push(r.0);
            }
        }
        let listed: Vec<String> = {
            let mut st = tx.prepare("SELECT paper_id FROM figures_indexed")?;
            let v = st.query_map([], |r| r.get::<_, String>(0))?.flatten().collect();
            v
        };
        for id in listed {
            let ids = figs.remove(&id).unwrap_or_default();
            tx.execute("UPDATE figures_indexed SET rowids = ?1 WHERE paper_id = ?2", params![join_rowids(&ids), id])?;
        }
        for extra in figs.into_values().flatten() {
            tx.execute("DELETE FROM figures WHERE rowid = ?1", [extra])?;
        }
        tx.execute_batch("PRAGMA user_version = 2;")?;
        tx.commit()?;
        Ok(())
    }

    /// Writes that follow go into one transaction, until `end_batch` (indexing a whole library
    /// committed once instead of once per paper: each commit waits for the disk).
    pub fn begin_batch(&mut self) -> Result<()> {
        self.db.execute_batch("BEGIN")?;
        Ok(())
    }

    /// Ends `begin_batch`: commits if `ok`, otherwise rolls back (the rows are then as before,
    /// and `indexed` with them).
    pub fn end_batch(&mut self, ok: bool) -> Result<()> {
        self.db.execute_batch(if ok { "COMMIT" } else { "ROLLBACK" })?;
        Ok(())
    }

    /// The paper's `docs` row, if it has one.
    fn docid(&self, id: &str) -> Result<Option<i64>> {
        Ok(self.db.query_row("SELECT docid FROM indexed WHERE paper_id = ?1", [id], |r| r.get::<_, Option<i64>>(0)).optional()?.flatten())
    }

    pub fn signature_of(&self, id: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT sig FROM indexed WHERE paper_id = ?1", [id], |r| r.get(0)).optional()?)
    }

    pub fn upsert(&mut self, id: &str, meta: &PaperMeta, notes: &str, fulltext: &str, sig: &str) -> Result<()> {
        let old = self.docid(id)?;
        // a savepoint: inside `begin_batch` as well as on its own
        let tx = self.db.savepoint()?;
        if let Some(old) = old {
            tx.execute("DELETE FROM docs WHERE rowid = ?1", [old])?;
        }
        tx.execute(
            "INSERT INTO docs(paper_id, title, authors, abstract, journal, notes, fulltext) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![id, meta.title, meta.authors.join("; "), meta.abstract_text, meta.journal, notes, fulltext],
        )?;
        let docid = tx.last_insert_rowid();
        tx.execute("INSERT OR REPLACE INTO indexed(paper_id, sig, docid) VALUES (?1, ?2, ?3)", params![id, sig, docid])?;
        tx.commit()?;
        Ok(())
    }

    /// Takes a paper out of the index.
    pub fn remove(&mut self, id: &str) -> Result<()> {
        if let Some(old) = self.docid(id)? {
            self.db.execute("DELETE FROM docs WHERE rowid = ?1", [old])?;
        }
        self.db.execute("DELETE FROM indexed WHERE paper_id = ?1", [id])?;
        Ok(())
    }

    pub fn remove_missing(&mut self, keep: &std::collections::BTreeSet<String>) -> Result<()> {
        let ids: Vec<String> = {
            let mut st = self.db.prepare("SELECT paper_id FROM indexed")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let gone: Vec<String> = ids.into_iter().filter(|i| !keep.contains(i)).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let tx = self.db.savepoint()?;
        for id in gone {
            let old: Option<i64> = tx.query_row("SELECT docid FROM indexed WHERE paper_id = ?1", [&id], |r| r.get(0)).optional()?.flatten();
            if let Some(old) = old {
                tx.execute("DELETE FROM docs WHERE rowid = ?1", [old])?;
            }
            tx.execute("DELETE FROM indexed WHERE paper_id = ?1", [&id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Returns (paper id, snippet, score); lower bm25 is better, so the score is negated.
    pub fn search(&self, query: &str, limit: u32) -> Result<Vec<(String, String, f64)>> {
        self.search_where(query, limit, None)
    }

    /// `search` among the papers `keep` allows only: the whole ranking is filtered before the
    /// best `limit` are taken (and given snippets), so a small collection finds its matches
    /// even when the rest of the library has many better ones.
    pub fn search_where(&self, query: &str, limit: u32, keep: Option<&dyn Fn(&str) -> bool>) -> Result<Vec<(String, String, f64)>> {
        let (q, only_not) = fts_query_parts(query);
        if q.is_empty() {
            let Some(not) = only_not else { return Ok(vec![]) };
            // "-mouse": every paper but those that match, as they come (there's nothing to rank by)
            let mut st = self.db.prepare("SELECT paper_id FROM docs WHERE paper_id NOT IN (SELECT paper_id FROM docs WHERE docs MATCH ?1)")?;
            let ids: Vec<String> = st.query_map(params![not], |r| r.get::<_, String>(0))?.filter_map(|r| r.ok()).collect();
            return Ok(ids.into_iter().filter(|id| keep.map_or(true, |k| k(id))).take(limit as usize).map(|id| (id, String::new(), 0.0)).collect());
        }
        // Ranking first, without snippets: making a snippet reads through the paper's full text,
        // which for a few hundred hits took most of a second per keystroke (seconds for a
        // one-letter search). Snippets are then made for the top hits only; the rest get none.
        let mut st = self.db.prepare(
            "SELECT rowid, paper_id, bm25(docs, 0.0, 10.0, 6.0, 3.0, 2.0, 3.0, 1.0)
             FROM docs WHERE docs MATCH ?1 ORDER BY 3 LIMIT ?2",
        )?;
        // filtered: rank every match (cheap without snippets), keep the allowed, then cut
        let sql_limit: i64 = if keep.is_some() { -1 } else { limit as i64 };
        let ranked: Vec<(i64, String, f64)> = st
            .query_map(params![q, sql_limit], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, -r.get::<_, f64>(2)?)))?
            .filter_map(|r| r.ok())
            .filter(|(_, id, _)| keep.map_or(true, |k| k(id.as_str())))
            .take(limit as usize)
            .collect();
        let top: Vec<String> = ranked.iter().take(SNIPPETS).map(|(rowid, _, _)| rowid.to_string()).collect();
        let mut snippets = std::collections::HashMap::new();
        if !top.is_empty() {
            let mut st = self.db.prepare(&format!(
                "SELECT rowid, snippet(docs, -1, '[', ']', '…', 14) FROM docs WHERE docs MATCH ?1 AND rowid IN ({})",
                top.join(",")
            ))?;
            for row in st.query_map(params![q], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.flatten() {
                snippets.insert(row.0, row.1);
            }
        }
        Ok(ranked
            .into_iter()
            .map(|(rowid, id, score)| (id, snippets.remove(&rowid).unwrap_or_default(), score))
            .collect())
    }
}

impl Index {
    // ---- figures and tables of the reading views (figures.rs) ----

    /// What the paper's figures were read from (its reading view's size and date), if they were.
    pub fn figures_signature(&self, id: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT sig FROM figures_indexed WHERE paper_id = ?1", [id], |r| r.get(0)).optional()?)
    }

    /// Replaces the paper's figures; `sig` "" with none: forgets them.
    pub fn set_figures(&mut self, id: &str, figs: &[crate::figures::PaperFigure], sig: &str) -> Result<()> {
        let old: Option<String> = self.db.query_row("SELECT rowids FROM figures_indexed WHERE paper_id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        let tx = self.db.savepoint()?;
        for rowid in old.as_deref().map(split_rowids).unwrap_or_default() {
            tx.execute("DELETE FROM figures WHERE rowid = ?1", [rowid])?;
        }
        if sig.is_empty() {
            // forgotten: no rows kept without the entry that lists them
            tx.execute("DELETE FROM figures_indexed WHERE paper_id = ?1", [id])?;
        } else {
            let mut rowids = Vec::with_capacity(figs.len());
            for f in figs {
                tx.execute(
                    "INSERT INTO figures(paper_id, kind, ord, image, label, caption) VALUES (?1,?2,?3,?4,?5,?6)",
                    params![id, f.kind.as_str(), f.order, f.image, f.label, f.caption],
                )?;
                rowids.push(tx.last_insert_rowid());
            }
            tx.execute("INSERT OR REPLACE INTO figures_indexed(paper_id, sig, rowids) VALUES (?1, ?2, ?3)", params![id, sig, join_rowids(&rowids)])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove_missing_figures(&mut self, keep: &std::collections::BTreeSet<String>) -> Result<()> {
        let ids: Vec<String> = {
            let mut st = self.db.prepare("SELECT paper_id FROM figures_indexed")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        for id in ids.into_iter().filter(|i| !keep.contains(i)) {
            self.set_figures(&id, &[], "")?;
        }
        Ok(())
    }

    fn figure_row(r: &rusqlite::Row) -> rusqlite::Result<crate::figures::PaperFigure> {
        Ok(crate::figures::PaperFigure {
            paper_id: r.get(0)?,
            kind: crate::figures::FigureKind::parse(&r.get::<_, String>(1)?),
            order: r.get::<_, i64>(2)? as u32,
            image: r.get(3)?,
            label: r.get(4)?,
            caption: r.get(5)?,
        })
    }

    /// The paper's figures in reading order.
    pub fn figures_of(&self, id: &str) -> Result<Vec<crate::figures::PaperFigure>> {
        let mut st = self.db.prepare("SELECT paper_id, kind, ord, image, label, caption FROM figures WHERE paper_id = ?1 ORDER BY CAST(ord AS INTEGER)")?;
        let rows = st.query_map([id], Self::figure_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Figures whose label or caption match, best first (label weighs more), among the papers
    /// `keep` allows: (figure, snippet of the caption, score).
    pub fn search_figures(&self, query: &str, limit: u32, keep: &dyn Fn(&str) -> bool) -> Result<Vec<(crate::figures::PaperFigure, String, f64)>> {
        let q = fts_query(query);
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut st = self.db.prepare(
            "SELECT paper_id, kind, ord, image, label, caption, bm25(figures, 0.0, 0.0, 0.0, 0.0, 4.0, 1.0),
                    snippet(figures, 5, '[', ']', '…', 16)
             FROM figures WHERE figures MATCH ?1 ORDER BY 7",
        )?;
        let rows = st.query_map(params![q], |r| Ok((Self::figure_row(r)?, r.get::<_, f64>(6)?, r.get::<_, String>(7)?)))?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter(|(f, _, _)| keep(&f.paper_id))
            .take(limit as usize)
            .map(|(f, score, snippet)| (f, snippet, -score))
            .collect())
    }
}

/// Snippets are made for this many of the best hits (the rest of a long result list gets none).
const SNIPPETS: usize = 40;

/// Turns free text into an FTS5 query: every word must match, as a prefix; "quoted phrases" stay phrases.
/// A word with punctuation inside (a DOI, "single-cell") is a phrase of its parts.
/// A single letter matches only itself (as a prefix it matched nearly every word, and was slow).
/// Fields: `author:lee`, `title:"cell atlas"`, `title:(atlas OR census)`. Boolean search (issue #2):
/// `AND`, `OR` and `NOT` in capitals (lower case they are words), `-word` for NOT word, and
/// brackets. A part with nothing but NOTs can't be an FTS5 query: see [`fts_query_parts`].
fn join_rowids(ids: &[i64]) -> String {
    ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")
}

fn split_rowids(s: &str) -> Vec<i64> {
    s.split(',').filter_map(|x| x.trim().parse().ok()).collect()
}

pub fn fts_query(input: &str) -> String {
    fts_query_parts(input).0
}

/// (the FTS5 query, and for a search of only NOTs — `-mouse`, `NOT review` — the query its results
/// must not match: every paper but those). Brackets that don't close end at the end; a stray `)`
/// and an operator with nothing beside it are left out.
pub fn fts_query_parts(input: &str) -> (String, Option<String>) {
    let toks = query_tokens(input);
    let mut at = 0;
    let tree = parse_or(&toks, &mut at, None);
    // what's left after a stray ")" is read on as more of the search
    let mut all = vec![tree];
    while at < toks.len() {
        at += 1;
        all.push(parse_or(&toks, &mut at, None));
    }
    let tree = Node::And(all);
    match emit(&tree) {
        Some((q, _)) => (q, None),
        None => (String::new(), only_not(&tree)),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Open,
    Close,
    And,
    Or,
    Not,
    Field(&'static str),
    /// a word or phrase, as FTS5 has it ("\"cell\"*", "\"cell atlas\"")
    Term(String),
}

fn query_tokens(input: &str) -> Vec<Tok> {
    use regex::Regex;
    use std::sync::OnceLock;
    static FIELD: OnceLock<Regex> = OnceLock::new();
    let field = FIELD.get_or_init(|| Regex::new(r"(?i)^(title|authors?|abstract|journal|notes?|text|fulltext):").unwrap());
    let mut out = Vec::new();
    let mut rest = input.trim();
    while !rest.is_empty() {
        if let Some(m) = field.captures(rest) {
            out.push(Tok::Field(match m[1].to_lowercase().as_str() {
                "title" => "title",
                "author" | "authors" => "authors",
                "abstract" => "abstract",
                "journal" => "journal",
                "note" | "notes" => "notes",
                _ => "fulltext",
            }));
            rest = rest[m[0].len()..].trim_start();
            continue;
        }
        if let Some(r) = rest.strip_prefix('(') {
            out.push(Tok::Open);
            rest = r.trim_start();
            continue;
        }
        if let Some(r) = rest.strip_prefix(')') {
            out.push(Tok::Close);
            rest = r.trim_start();
            continue;
        }
        // "-mouse", "-\"cell atlas\"", "-(a OR b)": NOT (a lone "-" or "-5" is not)
        if let Some(r) = rest.strip_prefix('-') {
            if r.starts_with(|c: char| c.is_alphabetic() || c == '"' || c == '(') {
                out.push(Tok::Not);
                rest = r;
                continue;
            }
        }
        if let Some(stripped) = rest.strip_prefix('"') {
            let end = stripped.find('"').unwrap_or(stripped.len());
            let phrase: String = stripped[..end].chars().filter(|c| *c != '"').collect();
            if !phrase.trim().is_empty() {
                out.push(Tok::Term(format!("\"{}\"", phrase.trim())));
            }
            rest = stripped.get(end + 1..).unwrap_or("").trim_start();
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || c == '"' || c == '(' || c == ')').unwrap_or(rest.len());
        let raw = &rest[..end];
        rest = rest[end..].trim_start();
        match raw {
            "AND" => out.push(Tok::And),
            "OR" => out.push(Tok::Or),
            "NOT" => out.push(Tok::Not),
            _ => {
                // Punctuation inside a word stays: in a quoted string FTS5 splits the word into its
                // parts as a phrase, as it did the text ("10.1038/nmeth.2563" → 10 1038 nmeth 2563,
                // "Hebb's" → hebb s). Taken out, the parts ran together into a word found nowhere.
                let word = raw.trim_matches(|c: char| !c.is_alphanumeric());
                if word.chars().filter(|c| c.is_alphanumeric()).count() == 1 {
                    out.push(Tok::Term(format!("\"{word}\"")));
                } else if !word.is_empty() {
                    out.push(Tok::Term(format!("\"{word}\"*")));
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
enum Node {
    Term(String),
    And(Vec<Node>),
    Or(Vec<Node>),
    Not(Box<Node>),
}

fn parse_or(t: &[Tok], at: &mut usize, col: Option<&'static str>) -> Node {
    let mut parts = vec![parse_and(t, at, col)];
    while t.get(*at) == Some(&Tok::Or) {
        *at += 1;
        parts.push(parse_and(t, at, col));
    }
    if parts.len() == 1 { parts.pop().unwrap() } else { Node::Or(parts) }
}

fn parse_and(t: &[Tok], at: &mut usize, col: Option<&'static str>) -> Node {
    let mut parts = vec![];
    loop {
        match t.get(*at) {
            None | Some(Tok::Close) | Some(Tok::Or) => break,
            Some(Tok::And) => *at += 1,
            _ => {
                if let Some(n) = parse_unary(t, at, col) {
                    parts.push(n);
                }
            }
        }
    }
    Node::And(parts)
}

fn parse_unary(t: &[Tok], at: &mut usize, col: Option<&'static str>) -> Option<Node> {
    let tok = t.get(*at)?.clone();
    *at += 1;
    match tok {
        Tok::Not => parse_unary(t, at, col).map(|n| Node::Not(Box::new(n))),
        Tok::Field(c) => parse_unary(t, at, Some(c)),
        Tok::Open => {
            let n = parse_or(t, at, col);
            if t.get(*at) == Some(&Tok::Close) {
                *at += 1;
            }
            Some(n)
        }
        Tok::Term(s) => Some(Node::Term(match col {
            Some(c) => format!("{c} : {s}"),
            None => s,
        })),
        Tok::Close | Tok::And | Tok::Or => None,
    }
}

/// The node as FTS5: (text, whether it needs brackets inside another), None when it has nothing
/// to match (empty, or only NOTs).
fn emit(n: &Node) -> Option<(String, bool)> {
    let wrap = |(s, compound): (String, bool)| if compound { format!("({s})") } else { s };
    match n {
        Node::Term(s) => Some((s.clone(), false)),
        Node::Not(_) => None,
        Node::Or(parts) => {
            let v: Vec<String> = parts.iter().filter_map(emit).map(wrap).collect();
            match v.len() {
                0 => None,
                1 => Some((v[0].clone(), false)),
                _ => Some((v.join(" OR "), true)),
            }
        }
        Node::And(parts) => {
            let pos: Vec<(String, bool)> = parts.iter().filter(|p| !matches!(p, Node::Not(_))).filter_map(emit).collect();
            if pos.is_empty() {
                return None;
            }
            let neg: Vec<String> = parts
                .iter()
                .filter_map(|p| match p {
                    Node::Not(x) => emit(x).map(wrap),
                    _ => None,
                })
                .collect();
            let (mut s, mut compound) = if pos.len() == 1 { pos[0].clone() } else { (pos.into_iter().map(wrap).collect::<Vec<_>>().join(" AND "), true) };
            for x in neg {
                // FTS5's NOT is binary: everything the left matches, but not the right
                s = format!("{} NOT {x}", if compound { format!("({s})") } else { s });
                compound = true;
            }
            Some((s, compound))
        }
    }
}

/// For a search of only NOTs, what its results must not match (the NOTs joined by OR).
fn only_not(n: &Node) -> Option<String> {
    let Node::And(parts) = n else { return None };
    let mut negs = vec![];
    for p in parts {
        match p {
            Node::Not(x) => negs.push(emit(x).map(|(s, c)| if c { format!("({s})") } else { s })?),
            Node::And(inner) => negs.push(only_not(&Node::And(inner.clone()))?),
            _ => return None,
        }
    }
    (!negs.is_empty()).then(|| if negs.len() == 1 { negs.pop().unwrap() } else { negs.join(" OR ") })
}

/// Search filters that aren't words in the text: `year:2021`, `year:2018-2021`, `tag:atlas`, `tag:"cell types"`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryFilters {
    /// Inclusive range of publication years.
    pub years: Option<(i32, i32)>,
    /// Tags the paper must have (each), compared without case.
    pub tags: Vec<String>,
}

impl QueryFilters {
    pub fn is_empty(&self) -> bool {
        self.years.is_none() && self.tags.is_empty()
    }

    pub fn allows(&self, year: &str, tags: &std::collections::BTreeSet<String>) -> bool {
        if let Some((a, b)) = self.years {
            match year.trim().parse::<i32>() {
                Ok(y) if y >= a && y <= b => {}
                _ => return false,
            }
        }
        self.tags.iter().all(|t| tags.iter().any(|x| x.to_lowercase() == *t))
    }
}

/// Takes the filters out of a search: (filters, the rest of the query).
pub fn query_filters(input: &str) -> (QueryFilters, String) {
    use regex::Regex;
    use std::sync::OnceLock;
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:^|\s)(year|tag):\s*(?:"([^"]*)"?|(\S+))"#).unwrap()
    });
    let mut f = QueryFilters::default();
    let rest = re.replace_all(input, |c: &regex::Captures| {
        let value = c.get(2).or(c.get(3)).map_or("", |m| m.as_str()).trim();
        if c[1].eq_ignore_ascii_case("year") {
            let ys: Vec<i32> = value.split(['-', '–']).filter_map(|y| y.trim().parse().ok()).collect();
            match ys.as_slice() {
                [y] => f.years = Some((*y, *y)),
                [a, b] => f.years = Some(((*a).min(*b), (*a).max(*b))),
                _ => return c[0].to_string(),
            }
        } else if !value.is_empty() {
            f.tags.push(value.to_lowercase());
        }
        " ".to_string()
    });
    (f, rest.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// A paper's identifier typed into the search field: a DOI (lower case), PubMed ID, PMCID
/// ("PMC…") or arXiv ID (without its version).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryId {
    Doi(String),
    Pmid(String),
    Pmcid(String),
    Arxiv(String),
}

impl QueryId {
    /// The identifier as text, for searching full texts that mention it.
    pub fn text(&self) -> &str {
        match self {
            QueryId::Doi(s) | QueryId::Pmid(s) | QueryId::Pmcid(s) | QueryId::Arxiv(s) => s,
        }
    }

    /// Whether the paper has this identifier.
    pub fn matches(&self, m: &PaperMeta) -> bool {
        match self {
            QueryId::Doi(d) => !m.doi.is_empty() && crate::metadata::normalize_doi(&m.doi) == *d,
            QueryId::Pmid(n) => m.pmid.trim().trim_start_matches(|c: char| !c.is_ascii_digit()) == n,
            QueryId::Pmcid(p) => {
                let own = m.pmcid.trim().to_uppercase();
                !own.is_empty() && (own == *p || format!("PMC{own}") == *p)
            }
            QueryId::Arxiv(a) => {
                let own = |s: &str| crate::metadata::arxiv_in(&format!("arxiv:{}", s.trim()));
                (!m.arxiv.trim().is_empty() && own(&m.arxiv).as_deref() == Some(a.as_str()))
                    || crate::metadata::normalize_doi(&m.doi) == format!("10.48550/arxiv.{a}")
            }
        }
    }
}

/// The identifiers in a search query — DOIs (bare "10.…/…", "doi:10.…", "https://doi.org/10.…",
/// case ignored, trailing punctuation dropped), PubMed IDs ("12345678", "pmid:…", a PubMed link),
/// PMCIDs ("PMC…") and arXiv IDs ("2101.01234", "arXiv:…", an arXiv link) — each with the word it
/// was, and the query's other words (labels like "doi:" before an identifier left out).
pub fn query_ids(input: &str) -> (Vec<(QueryId, String)>, Vec<String>) {
    use regex::Regex;
    use std::sync::OnceLock;
    static PMC: OnceLock<Regex> = OnceLock::new();
    static PMID: OnceLock<Regex> = OnceLock::new();
    let pmc = PMC.get_or_init(|| Regex::new(r"(?i)^(?:pmcid:|pmc:|https?://\S*/)?(PMC\d{4,})/?$").unwrap());
    let pmid = PMID.get_or_init(|| Regex::new(r"(?i)^(?:pmid:|https?://pubmed\.ncbi\.nlm\.nih\.gov/)?(\d{5,9})/?$").unwrap());
    let mut ids = Vec::new();
    let mut rest = Vec::new();
    let mut labels = Vec::new();
    let mut quoted = false;
    for word in input.split_whitespace() {
        // words inside a "quoted phrase" stay in the phrase
        let in_quote = quoted || word.starts_with('"');
        quoted ^= word.matches('"').count() % 2 == 1;
        if in_quote {
            rest.push(word.to_string());
            continue;
        }
        let core = word.trim_matches(|c: char| "()[]{}<>,;'".contains(c)).trim_end_matches(['.', ':']);
        let lower = core.to_lowercase();
        if matches!(lower.as_str(), "doi" | "pmid" | "pmcid" | "arxiv") && word.ends_with(':') {
            labels.push(word.to_string());
            continue;
        }
        let before = ids.len();
        if lower.contains("10.") {
            if let Some(d) = crate::metadata::doi_in(core) {
                ids.push((QueryId::Doi(d.to_lowercase()), word.to_string()));
            }
        }
        if let Some(a) = crate::metadata::arxiv_in(core) {
            ids.push((QueryId::Arxiv(a), word.to_string()));
        } else if let Some(c) = pmc.captures(core) {
            ids.push((QueryId::Pmcid(c[1].to_uppercase()), word.to_string()));
        } else if let Some(c) = pmid.captures(core) {
            ids.push((QueryId::Pmid(c[1].to_string()), word.to_string()));
        }
        if ids.len() == before {
            rest.push(word.to_string());
        }
    }
    if ids.is_empty() {
        rest.extend(labels);
    }
    (ids, rest)
}
