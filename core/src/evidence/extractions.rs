//! Two evidence tables of the same studies, compared value by value (lunta-mcp
//! `reconcile_extractions`): two students' extractions, or a student's and an agent's.
//!
//! Each row is one study (one arm, one time point, … when `keys` say so) with the values
//! extracted. Rows are matched by the study's identity, strongest first: the library paper it
//! resolves to (by id or DOI), its DOI, PubMed ID, the study's label ("Smith 2019"), its title;
//! with the `keys` fields' values ("arm", "time point") as part of it. A row whose identity fits
//! several rows on the other side is ambiguous and left for the researcher, not compared.
//!
//! Values are compared as written, both kept: the same text (case and spacing aside), the same
//! numbers in the same words ("12.3 (10.1–14.5)" and "12.30 (10.1-14.5)"; a field's tolerance
//! allows a difference), else a discrepancy, of value (the numbers differ), of unit or wording
//! (the same numbers, other words: "45 mg/kg" and "45 mg"), or of text. Nothing is adjudicated.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The fields that say which study a row is, not values to compare.
const IDENTITY: &[&str] = &["paper_id", "id", "doi", "pmid", "study", "label", "title"];

fn text_of(v: &Value) -> Option<String> {
    let s = match v {
        Value::Null => return None,
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    };
    // "NR", "n/a" are answers too: compared as written
    (!s.is_empty()).then_some(s)
}

/// Lower case, the minus sign and dashes as "-", no whitespace: how a value is written aside.
fn squash(s: &str) -> String {
    s.to_lowercase()
        .replace(['−', '–', '—', '‐', '‑'], "-")
        .replace('·', ".")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// The numbers in a squashed value (a "-" is a minus only where no number or letter is before
/// it: "10.1-14.5" is a range of two positive numbers) and the rest of it.
fn numbers(s: &str) -> (Vec<f64>, String) {
    let chars: Vec<char> = s.chars().collect();
    let mut nums = vec![];
    let mut rest = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() || (chars[i] == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || (chars[i] == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()))) {
                i += 1;
            }
            // a minus, not a hyphen ("IL-6"): nothing alphanumeric before it, or a range's "to" ("-3 to -1", "-3to-1")
            let after_to = start >= 3 && chars[start - 3].eq_ignore_ascii_case(&'t') && chars[start - 2].eq_ignore_ascii_case(&'o') && (start < 4 || !chars[start - 4].is_alphabetic());
            let neg = start > 0 && chars[start - 1] == '-' && (start < 2 || !chars[start - 2].is_alphanumeric() || after_to);
            if neg {
                rest.pop();
            }
            let t: String = chars[start..i].iter().collect();
            if let Ok(x) = t.parse::<f64>() {
                nums.push(if neg { -x } else { x });
            }
            rest.push('#');
            continue;
        }
        rest.push(chars[i]);
        i += 1;
    }
    (nums, rest)
}

/// How two values compare: None when they agree (Some(true) inside: written differently).
fn compare(a: &str, b: &str, tolerance: f64) -> Result<bool, &'static str> {
    let (x, y) = (squash(a), squash(b));
    if x == y {
        return Ok(a != b);
    }
    let (na, ra) = numbers(&x);
    let (nb, rb) = numbers(&y);
    if na.is_empty() && nb.is_empty() {
        return Err("text");
    }
    let same_numbers = na.len() == nb.len() && na.iter().zip(&nb).all(|(p, q)| (p - q).abs() <= tolerance.max(1e-12));
    match (same_numbers, ra == rb) {
        (true, true) => Ok(true),
        (true, false) => Err("unit_or_wording"),
        _ => Err("value"),
    }
}

/// A field to compare, with its numeric tolerance.
#[derive(Clone, Debug)]
struct Field {
    name: String,
    tolerance: f64,
}

struct Row<'a> {
    /// 1, 2, … in its list.
    n: usize,
    obj: &'a Map<String, Value>,
    /// Identity keys, strongest first, each with the keys' values.
    ids: Vec<String>,
    study: String,
    paper: Option<String>,
    keys: Vec<(String, String)>,
}

fn label_key(s: &str) -> String {
    let low = s.to_lowercase().replace("et al.", " ").replace("et al", " ");
    low.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn rows<'a>(list: &'a [Value], keys: &[String], paper_for: &dyn Fn(&Map<String, Value>) -> Option<String>) -> Result<Vec<Row<'a>>, String> {
    let mut out = vec![];
    for (i, v) in list.iter().enumerate() {
        let obj = v.as_object().ok_or_else(|| format!("row {} isn't an object of field: value", i + 1))?;
        let get = |k: &str| obj.get(k).and_then(text_of);
        let paper = paper_for(obj);
        let kv: Vec<(String, String)> = keys.iter().map(|k| (k.clone(), get(k).map(|s| squash(&s)).unwrap_or_default())).collect();
        let suffix: String = kv.iter().map(|(k, v)| format!("|{k}={v}")).collect();
        let mut ids = vec![];
        if let Some(p) = &paper {
            ids.push(format!("paper:{p}"));
        }
        if let Some(d) = get("doi") {
            let d = crate::metadata::normalize_doi(&d);
            if !d.is_empty() {
                ids.push(format!("doi:{d}"));
            }
        }
        if let Some(p) = get("pmid") {
            ids.push(format!("pmid:{}", p.trim_start_matches("PMID:").trim()));
        }
        for f in ["study", "label"] {
            if let Some(s) = get(f).map(|s| label_key(&s)).filter(|s| !s.is_empty()) {
                ids.push(format!("study:{s}"));
            }
        }
        if let Some(t) = get("title").map(|s| label_key(&s)).filter(|s| !s.is_empty()) {
            ids.push(format!("title:{t}"));
        }
        if ids.is_empty() {
            if let Some(id) = get("paper_id").or(get("id")) {
                ids.push(format!("paper:{id}"));
            }
        }
        if ids.is_empty() {
            return Err(format!("row {} doesn't say which study it is: give paper_id, doi, pmid, study or title", i + 1));
        }
        let study = ["study", "label", "title", "doi", "pmid", "paper_id", "id"].iter().find_map(|f| get(f)).unwrap_or_default();
        out.push(Row { n: i + 1, obj, ids: ids.into_iter().map(|k| k + &suffix).collect(), study, paper, keys: kv });
    }
    Ok(out)
}

fn fields_of(schema: &Value, left: &[Row], right: &[Row], keys: &[String]) -> Vec<Field> {
    let default_tol = schema.get("tolerance").and_then(|t| t.as_f64()).unwrap_or(0.0);
    if let Some(list) = schema.get("fields").and_then(|f| f.as_array()) {
        let fs: Vec<Field> = list
            .iter()
            .filter_map(|f| match f {
                Value::String(s) => Some(Field { name: s.clone(), tolerance: default_tol }),
                Value::Object(o) => Some(Field { name: o.get("name")?.as_str()?.to_string(), tolerance: o.get("tolerance").and_then(|t| t.as_f64()).unwrap_or(default_tol) }),
                _ => None,
            })
            .collect();
        if !fs.is_empty() {
            return fs;
        }
    }
    let mut names: Vec<String> = vec![];
    for r in left.iter().chain(right) {
        for k in r.obj.keys() {
            if !IDENTITY.contains(&k.as_str()) && !keys.contains(k) && !names.contains(k) {
                names.push(k.clone());
            }
        }
    }
    names.into_iter().map(|name| Field { name, tolerance: default_tol }).collect()
}

/// Compares two extractions. `schema`: {"fields": [name | {name, tolerance}], "keys": [names of
/// fields that tell a study's rows apart: arm, time point], "tolerance": n}; without fields, every
/// field either side has. `paper_for` resolves a row to a library paper (its paper_id, its DOI).
pub fn reconcile(left: &[Value], right: &[Value], schema: &Value, paper_for: &dyn Fn(&Map<String, Value>) -> Option<String>) -> Result<Value, String> {
    let keys: Vec<String> = schema.get("keys").and_then(|k| k.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let l = rows(left, &keys, paper_for).map_err(|e| format!("left: {e}"))?;
    let r = rows(right, &keys, paper_for).map_err(|e| format!("right: {e}"))?;
    let fields = fields_of(schema, &l, &r, &keys);
    let index = |rs: &[Row]| {
        let mut m: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, row) in rs.iter().enumerate() {
            for k in &row.ids {
                m.entry(k.clone()).or_default().push(i);
            }
        }
        m
    };
    let (li, ri) = (index(&l), index(&r));
    let describe = |row: &Row, side: &str| {
        let mut v = json!({"side": side, "row": row.n, "study": row.study});
        if !row.keys.is_empty() {
            v["keys"] = json!(row.keys.iter().map(|(k, _)| (k.clone(), row.obj.get(k).cloned().unwrap_or(Value::Null))).collect::<Map<_, _>>());
        }
        if let Some(p) = &row.paper {
            v["paper_id"] = json!(p);
        }
        v
    };
    let mut pairs: Vec<(usize, usize)> = vec![];
    let mut ambiguous = vec![];
    let (mut used_l, mut used_r) = (BTreeSet::new(), BTreeSet::new());
    for (i, row) in l.iter().enumerate() {
        // the strongest identity both sides have
        let Some(k) = row.ids.iter().find(|k| ri.contains_key(*k)) else { continue };
        let theirs = &ri[k];
        let ours = &li[k];
        if theirs.len() > 1 || ours.len() > 1 {
            ambiguous.push(json!({
                "study": row.study, "matched_by": k.split(':').next(),
                "left_rows": ours.iter().map(|x| l[*x].n).collect::<Vec<_>>(),
                "right_rows": theirs.iter().map(|x| r[*x].n).collect::<Vec<_>>(),
                "note": "Several rows fit: tell them apart with keys (arm, time point) or a paper_id, or compare them by hand.",
            }));
            used_l.extend(ours.iter().copied());
            used_r.extend(theirs.iter().copied());
            continue;
        }
        if used_r.contains(&theirs[0]) || used_l.contains(&i) {
            continue;
        }
        used_l.insert(i);
        used_r.insert(theirs[0]);
        pairs.push((i, theirs[0]));
    }
    ambiguous.dedup();
    let (mut agreements, mut discrepancies, mut missing) = (vec![], vec![], vec![]);
    let mut per_field: BTreeMap<String, [usize; 4]> = BTreeMap::new();
    let mut papers: BTreeSet<String> = BTreeSet::new();
    for (i, j) in &pairs {
        let (a, b) = (&l[*i], &r[*j]);
        if let Some(p) = a.paper.as_ref().or(b.paper.as_ref()) {
            papers.insert(p.clone());
        }
        let head = |v: &mut Value| {
            v["study"] = json!(a.study);
            v["left_row"] = json!(a.n);
            v["right_row"] = json!(b.n);
            if !a.keys.is_empty() {
                v["keys"] = json!(a.keys.iter().map(|(k, _)| (k.clone(), a.obj.get(k).cloned().unwrap_or(Value::Null))).collect::<Map<_, _>>());
            }
            if let Some(p) = a.paper.as_ref().or(b.paper.as_ref()) {
                v["paper_id"] = json!(p);
            }
        };
        for f in &fields {
            let stat = per_field.entry(f.name.clone()).or_default();
            let (x, y) = (a.obj.get(&f.name).and_then(text_of), b.obj.get(&f.name).and_then(text_of));
            let mut v = json!({"field": f.name});
            head(&mut v);
            match (x, y) {
                (None, None) => continue,
                (Some(x), None) | (None, Some(x)) => {
                    stat[2] += 1;
                    let side = if a.obj.get(&f.name).and_then(text_of).is_some() { "right" } else { "left" };
                    v["missing_in"] = json!(side);
                    v["value"] = json!(x);
                    missing.push(v);
                }
                (Some(x), Some(y)) => {
                    stat[0] += 1;
                    v["left"] = a.obj.get(&f.name).cloned().unwrap_or(Value::Null);
                    v["right"] = b.obj.get(&f.name).cloned().unwrap_or(Value::Null);
                    match compare(&x, &y, f.tolerance) {
                        Ok(differently) => {
                            stat[1] += 1;
                            if differently {
                                v["written_differently"] = json!(true);
                            }
                            agreements.push(v);
                        }
                        Err(kind) => {
                            stat[3] += 1;
                            v["kind"] = json!(kind);
                            discrepancies.push(v);
                        }
                    }
                }
            }
        }
    }
    let only = |rs: &[Row], used: &BTreeSet<usize>, side: &str| -> Vec<Value> { rs.iter().enumerate().filter(|(i, _)| !used.contains(i)).map(|(_, row)| describe(row, side)).collect() };
    Ok(json!({
        "matched_rows": pairs.len(),
        "fields": per_field.iter().map(|(f, s)| json!({"field": f, "compared": s[0], "agree": s[1], "disagree": s[3], "missing_one_side": s[2]})).collect::<Vec<_>>(),
        "discrepancies": discrepancies,
        "missing": missing,
        "agreements": agreements,
        "only_left": only(&l, &used_l, "left"),
        "only_right": only(&r, &used_r, "right"),
        "ambiguous": ambiguous,
        "papers": papers.into_iter().collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_compared_as_written() {
        assert_eq!(compare("12.3 (10.1–14.5)", "12.3 (10.1-14.5)", 0.0), Ok(true));
        assert_eq!(compare("12.30", "12.3", 0.0), Ok(true));
        assert_eq!(compare("Yes", "yes", 0.0), Ok(true));
        assert_eq!(compare("45", "45", 0.0), Ok(false));
        assert_eq!(compare("45 mg/kg", "45 mg", 0.0), Err("unit_or_wording"));
        assert_eq!(compare("−0.4", "0.4", 0.0), Err("value"));
        assert_eq!(compare("0.41", "0.4", 0.05), Ok(true));
        assert_eq!(compare("double blind", "single blind", 0.0), Err("text"));
        assert_eq!(numbers("10.1-14.5").0, vec![10.1, 14.5]);
        assert_eq!(numbers("-3to-1").0, vec![-3.0, -1.0]);
    }

    #[test]
    fn studies_matched_by_identity_and_arm() {
        let left = vec![
            json!({"paper_id": "p1", "arm": "Drug", "n": 40, "mean_age": "61.2 (8.1)", "blinding": "double"}),
            json!({"paper_id": "p1", "arm": "Placebo", "n": 38, "mean_age": "60.9 (7.7)", "blinding": "double"}),
            json!({"study": "Lee 2020", "arm": "Drug", "n": 12}),
            json!({"study": "Only Left 2018", "arm": "Drug", "n": 5}),
            json!({"study": "Twice 2021", "arm": "Drug", "n": 1}),
        ];
        let right = vec![
            json!({"doi": "https://doi.org/10.1000/ABC", "arm": "placebo", "n": "38", "mean_age": "60.9 (7.7)", "blinding": "Double"}),
            json!({"doi": "10.1000/abc", "arm": "Drug", "n": 41, "mean_age": "61.2 (8.1)"}),
            json!({"study": "Lee et al. 2020", "arm": "drug", "n": "12 patients"}),
            json!({"study": "Twice 2021", "arm": "Drug", "n": 1}),
            json!({"study": "Twice 2021", "arm": "Drug", "n": 2}),
        ];
        // the library knows p1 by its DOI
        let paper_for = |o: &Map<String, Value>| -> Option<String> {
            if o.get("paper_id").and_then(|v| v.as_str()) == Some("p1") || o.get("doi").and_then(|v| v.as_str()).map(crate::metadata::normalize_doi).as_deref() == Some("10.1000/abc") {
                Some("p1".into())
            } else {
                None
            }
        };
        let r = reconcile(&left, &right, &json!({"keys": ["arm"]}), &paper_for).unwrap();
        assert_eq!(r["matched_rows"], json!(3), "{r}");
        let d: Vec<(String, String, String)> = r["discrepancies"].as_array().unwrap().iter().map(|d| (d["study"].as_str().unwrap().to_string(), d["field"].as_str().unwrap().to_string(), d["kind"].as_str().unwrap().to_string())).collect();
        assert!(d.iter().any(|(_, f, k)| f == "n" && k == "value"), "{d:?}");
        assert!(d.iter().any(|(s, f, k)| s == "Lee 2020" && f == "n" && k == "unit_or_wording"), "{d:?}");
        let m = &r["missing"][0];
        assert_eq!((m["field"].as_str(), m["missing_in"].as_str()), (Some("blinding"), Some("right")), "{r}");
        assert_eq!(r["only_left"][0]["study"], json!("Only Left 2018"));
        assert_eq!(r["ambiguous"][0]["right_rows"], json!([4, 5]), "{r}");
        // both original answers are kept
        let n = r["discrepancies"].as_array().unwrap().iter().find(|d| d["field"] == "n" && d["paper_id"] == "p1").unwrap();
        assert_eq!((n["left"].clone(), n["right"].clone()), (json!(40), json!(41)));
        assert!(r["agreements"].as_array().unwrap().iter().any(|a| a["field"] == "blinding" && a["written_differently"] == json!(true)));
        assert!(reconcile(&[json!({"n": 1})], &[], &json!({}), &paper_for).unwrap_err().contains("doesn't say which study"));
    }
}
