//! **Check Statistics**: the p-values a paper reports, recomputed from its test statistics, as
//! statcheck (Nuijten et al.) does for APA-style results.
//!
//! Found in the text: `t(df) = x`, `F(df1, df2) = x`, `χ2(df) = x` (also χ², X2, chi-square, with an
//! optional `, N = 120` in the brackets), `r(df) = x` and `z = x`, each followed by `p = / < / > / ≤ / ≥`
//! and a value (`p < .001`, `p = 0.03`). Results reported as "ns" or without a p are left out. Unicode
//! minus and dashes count as minus; degrees of freedom may have decimals (Welch's t).
//!
//! The p-value is computed two-tailed for t, r and z (F and χ² are one-sided by nature). The test
//! statistic is taken as rounded where it was reported: `t = 2.2` may be anything from 2.15 to 2.25, so
//! every p from that range counts, and a reported `p = .04` stands for .035 to .045. A result is
//! *consistent* when the two ranges meet (for `<` and `>`, when some p of the range is on the reported
//! side), else *inconsistent*; an inconsistent result whose significance at .05 flips (reported
//! significant, computed not, or the other way) is a *decision error*. `p = .05` counts as
//! significant, as statcheck's default has it. A result found inconsistent two-tailed but consistent
//! one-tailed, in a text that says "one-tailed" or "one-sided", is consistent (one-tailed).
//!
//! Distribution functions are written here: the regularized incomplete beta (continued fraction) and
//! gamma (series and continued fraction) functions, after Numerical Recipes.

use serde::Serialize;
use crate::Library;
use std::sync::OnceLock;

/// What kind of test a result reports.
#[derive(uniffi::Enum, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatTest {
    T,
    F,
    ChiSquare,
    R,
    Z,
}

/// How the reported p was given.
#[derive(uniffi::Enum, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PComparison {
    Equal,
    Less,
    Greater,
    LessOrEqual,
    GreaterOrEqual,
}

impl PComparison {
    pub fn symbol(self) -> &'static str {
        match self {
            PComparison::Equal => "=",
            PComparison::Less => "<",
            PComparison::Greater => ">",
            PComparison::LessOrEqual => "≤",
            PComparison::GreaterOrEqual => "≥",
        }
    }
}

/// What the recomputed p says about the reported one.
#[derive(uniffi::Enum, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatVerdict {
    Consistent,
    /// Consistent only as a one-tailed test, in a text that mentions one-tailed tests.
    ConsistentOneTailed,
    Inconsistent,
    /// Inconsistent, and significance at .05 flips.
    DecisionError,
}

/// One reported result and its check.
#[derive(uniffi::Record, Serialize, Clone, Debug, PartialEq)]
pub struct StatResult {
    /// The result as written ("t(28) = 2.20, p = .04").
    pub text: String,
    /// Where it starts in the text, in characters (Unicode scalar values).
    pub offset: u32,
    /// Its length in characters.
    pub length: u32,
    pub test: StatTest,
    /// Degrees of freedom: none for z, one for t, r and χ², two for F.
    pub df: Vec<f64>,
    /// The test statistic as reported (r for an r test).
    pub value: f64,
    pub comparison: PComparison,
    pub reported_p: f64,
    /// The p computed from the reported statistic (two-tailed for t, r and z).
    pub computed_p: f64,
    pub verdict: StatVerdict,
}

impl StatResult {
    /// "p = .036" style for the computed p: 3 decimals, "< .001" below that.
    pub fn computed_label(&self) -> String {
        format_p(self.computed_p)
    }
}

/// A p-value as APA writes it: ".036", "< .001".
pub fn format_p(p: f64) -> String {
    if p < 0.001 {
        "< .001".into()
    } else {
        let s = format!("{:.3}", p);
        format!("= {}", s.trim_start_matches('0'))
    }
}

// ---------------------------------------------------------------- distributions

/// ln Γ(x) for x > 0 (Lanczos, g = 7, n = 9; about 15 digits).
pub fn ln_gamma(x: f64) -> f64 {
    const G: [f64; 9] = [
        0.999_999_999_999_809_93,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_13,
        -176.615_029_162_140_59,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_571_6e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        // reflection
        let pi = std::f64::consts::PI;
        return (pi / (pi * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = G[0];
    let t = x + 7.5;
    for (i, g) in G.iter().enumerate().skip(1) {
        a += g / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// The continued fraction of the incomplete beta function (modified Lentz).
fn beta_cf(a: f64, b: f64, x: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < TINY {
        d = TINY;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=10_000 {
        let m = m as f64;
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < TINY {
            d = TINY;
        }
        c = 1.0 + aa / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < TINY {
            d = TINY;
        }
        c = 1.0 + aa / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 1e-15 {
            break;
        }
    }
    h
}

/// The regularized incomplete beta function I_x(a, b).
pub fn inc_beta(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let ln_front = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln();
    if x < (a + 1.0) / (a + b + 2.0) {
        ln_front.exp() * beta_cf(a, b, x) / a
    } else {
        1.0 - ln_front.exp() * beta_cf(b, a, 1.0 - x) / b
    }
}

/// The regularized upper incomplete gamma function Q(a, x) = Γ(a, x) / Γ(a).
pub fn gamma_q(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 1.0;
    }
    let ln_front = -x + a * x.ln() - ln_gamma(a);
    if x < a + 1.0 {
        // series for P
        let (mut ap, mut sum) = (a, 1.0 / a);
        let mut del = sum;
        for _ in 0..10_000 {
            ap += 1.0;
            del *= x / ap;
            sum += del;
            if del.abs() < sum.abs() * 1e-16 {
                break;
            }
        }
        1.0 - sum * ln_front.exp()
    } else {
        // continued fraction for Q (modified Lentz)
        const TINY: f64 = 1e-300;
        let mut b = x + 1.0 - a;
        let mut c = 1.0 / TINY;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..=10_000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < TINY {
                d = TINY;
            }
            c = b + an / c;
            if c.abs() < TINY {
                c = TINY;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        ln_front.exp() * h
    }
}

/// Two-tailed p of Student's t with `df` degrees of freedom (R: 2 * pt(-|t|, df)).
pub fn t_two_tailed(t: f64, df: f64) -> f64 {
    inc_beta(df / 2.0, 0.5, df / (df + t * t))
}

/// Upper tail of F(d1, d2) (R: pf(f, d1, d2, lower.tail = FALSE)).
pub fn f_upper(f: f64, d1: f64, d2: f64) -> f64 {
    if f <= 0.0 {
        return 1.0;
    }
    inc_beta(d2 / 2.0, d1 / 2.0, d2 / (d2 + d1 * f))
}

/// Upper tail of χ² with `df` degrees of freedom (R: pchisq(x, df, lower.tail = FALSE)).
pub fn chi2_upper(x: f64, df: f64) -> f64 {
    gamma_q(df / 2.0, x / 2.0)
}

/// Two-tailed p of a standard normal z (R: 2 * pnorm(-|z|)) = erfc(|z| / √2) = Q(1/2, z² / 2).
pub fn z_two_tailed(z: f64) -> f64 {
    gamma_q(0.5, z * z / 2.0)
}

/// Two-tailed p of a correlation r with `df` (= n - 2) degrees of freedom, through t.
pub fn r_two_tailed(r: f64, df: f64) -> f64 {
    let r = r.abs();
    if r >= 1.0 {
        return 0.0;
    }
    t_two_tailed(r * (df / (1.0 - r * r)).sqrt(), df)
}

// ---------------------------------------------------------------- finding results

struct Pattern {
    test: StatTest,
    re: regex::Regex,
}

fn patterns() -> &'static [Pattern] {
    static P: OnceLock<Vec<Pattern>> = OnceLock::new();
    P.get_or_init(|| {
        // a number: digits with an optional decimal part, or a bare decimal (.45); minus signs
        // include the Unicode minus and dashes as PDFs turn them out
        let num = r"[-−–‒]?\s?(?:\d+(?:\.\d+)?|\.\d+)";
        let df = r"\d+(?:\.\d+)?";
        let p = r"\s*[,;]?\s*(?:\w+\s*=\s*[^,;]{1,20}[,;]\s*)?(?P<pl>[pP])\s*(?P<cmp><=|>=|=|<|>|≤|≥|＜|＞|⩽|⩾)\s*(?P<p>0?\.\d+|[01](?:\.\d+)?(?:[eE]-?\d+)?)";
        let make = |test, head: &str| Pattern { test, re: regex::Regex::new(&format!("{head}{p}")).unwrap() };
        vec![
            make(StatTest::T, &format!(r"\bt\s*\(\s*(?P<df1>{df})\s*\)\s*=\s*(?P<x>{num})")),
            make(StatTest::F, &format!(r"\bF\s*\(\s*(?P<df1>{df})\s*,\s*(?P<df2>{df})\s*\)\s*=\s*(?P<x>{num})")),
            make(
                StatTest::ChiSquare,
                &format!(r"(?i:(?:\bχ|\bchi|\bx)\s*-?\s*(?:2|²|\^2|-?squared?))\s*\(\s*(?P<df1>{df})\s*(?:,\s*[nN]\s*=\s*[\d,\s]+?)?\s*\)\s*=\s*(?P<x>{num})"),
            ),
            make(StatTest::R, &format!(r"\br\s*\(\s*(?P<df1>{df})\s*\)\s*=\s*(?P<x>{num})")),
            make(StatTest::Z, &format!(r"\b[zZ]\s*=\s*(?P<x>{num})")),
        ]
    })
}

/// A reported number and the half-width of its rounding (2.20 → 0.005).
fn parse_num(s: &str) -> Option<(f64, f64)> {
    let neg = s.starts_with(['-', '−', '–', '‒']);
    let digits: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    let v: f64 = digits.parse().ok()?;
    let decimals = digits.split('.').nth(1).map(|d| d.chars().take_while(|c| c.is_ascii_digit()).count()).unwrap_or(0);
    Some((if neg { -v } else { v }, 0.5 * 10f64.powi(-(decimals as i32))))
}

/// The reported p and half the step of its last decimal; scientific notation counts as exact.
fn parse_p(s: &str) -> Option<(f64, f64)> {
    if s.contains(['e', 'E']) {
        return s.parse().ok().map(|v| (v, 0.0));
    }
    parse_num(s)
}

fn p_of(test: StatTest, x: f64, df: &[f64]) -> f64 {
    match test {
        StatTest::T => t_two_tailed(x, df[0]),
        StatTest::F => f_upper(x, df[0], df[1]),
        StatTest::ChiSquare => chi2_upper(x, df[0]),
        StatTest::R => r_two_tailed(x, df[0]),
        StatTest::Z => z_two_tailed(x),
    }
}

/// Whether the reported p fits a computed range [lo, hi].
fn fits(cmp: PComparison, rep: f64, half: f64, lo: f64, hi: f64) -> bool {
    let eps = 1e-12;
    match cmp {
        PComparison::Equal => rep - half <= hi + eps && rep + half >= lo - eps,
        PComparison::Less => lo < rep,
        PComparison::LessOrEqual => lo <= rep + eps,
        PComparison::Greater => hi > rep,
        PComparison::GreaterOrEqual => hi >= rep - eps,
    }
}

/// The significance at .05 the report claims: Some(true) significant, Some(false) not, None when it
/// doesn't say (p < .10, p > .01).
fn reported_significant(cmp: PComparison, rep: f64) -> Option<bool> {
    match cmp {
        PComparison::Equal => Some(rep <= 0.05),
        PComparison::Less | PComparison::LessOrEqual => (rep <= 0.05).then_some(true),
        PComparison::Greater | PComparison::GreaterOrEqual => (rep >= 0.05).then_some(false),
    }
}

/// Every APA-style result in `text` with its check, in the order of the text.
pub fn check_text(text: &str) -> Vec<StatResult> {
    let one_tailed_text = {
        let l = text.to_lowercase();
        ["one-tailed", "one tailed", "one-sided", "one sided", "directional"].iter().any(|w| l.contains(w))
    };
    let mut found: Vec<(usize, usize, StatResult)> = vec![];
    for pat in patterns() {
        for c in pat.re.captures_iter(text) {
            let m = c.get(0).unwrap();
            if found.iter().any(|(s, e, _)| m.start() < *e && *s < m.end()) {
                continue;
            }
            let Some((x, xh)) = parse_num(&c["x"]) else { continue };
            let mut df = vec![];
            for k in ["df1", "df2"] {
                if let Some(d) = c.name(k) {
                    match d.as_str().parse::<f64>() {
                        Ok(v) if v > 0.0 => df.push(v),
                        _ => {}
                    }
                }
            }
            let need = match pat.test {
                StatTest::Z => 0,
                StatTest::F => 2,
                _ => 1,
            };
            if df.len() != need {
                continue;
            }
            let Some((rep, half)) = parse_p(&c["p"]) else { continue };
            if !(0.0..=1.0).contains(&rep) {
                continue;
            }
            if pat.test == StatTest::R && x.abs() > 1.0 {
                continue;
            }
            if matches!(pat.test, StatTest::F | StatTest::ChiSquare) && x < 0.0 {
                continue;
            }
            let cmp = match &c["cmp"] {
                "=" => PComparison::Equal,
                "<" | "＜" => PComparison::Less,
                ">" | "＞" => PComparison::Greater,
                "<=" | "≤" | "⩽" => PComparison::LessOrEqual,
                _ => PComparison::GreaterOrEqual,
            };
            let ax = x.abs();
            let computed = p_of(pat.test, ax, &df);
            // p falls as the statistic grows: the largest |x| of the rounding range gives the smallest p
            let upper_x = if pat.test == StatTest::R { (ax + xh).min(1.0) } else { ax + xh };
            let lo = p_of(pat.test, upper_x, &df);
            let hi = p_of(pat.test, (ax - xh).max(0.0), &df);
            let verdict = if fits(cmp, rep, half, lo, hi) {
                StatVerdict::Consistent
            } else if one_tailed_text && matches!(pat.test, StatTest::T | StatTest::R | StatTest::Z) && fits(cmp, rep, half, lo / 2.0, hi / 2.0) {
                StatVerdict::ConsistentOneTailed
            } else {
                let flips = match reported_significant(cmp, rep) {
                    Some(true) => lo > 0.05,
                    Some(false) => hi < 0.05,
                    None => false,
                };
                if flips {
                    StatVerdict::DecisionError
                } else {
                    StatVerdict::Inconsistent
                }
            };
            let offset = text[..m.start()].chars().count();
            let raw = m.as_str();
            found.push((
                m.start(),
                m.end(),
                StatResult {
                    text: raw.to_string(),
                    offset: offset as u32,
                    length: raw.chars().count() as u32,
                    test: pat.test,
                    df,
                    value: x,
                    comparison: cmp,
                    reported_p: rep,
                    computed_p: computed,
                    verdict,
                },
            ));
        }
    }
    found.sort_by_key(|f| f.0);
    found.into_iter().map(|f| f.2).collect()
}

/// A result's test as written in a report: "t(28)", "F(2, 30)", "χ²(1)", "r(48)", "z".
pub fn test_label(r: &StatResult) -> String {
    let df = |v: f64| if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") };
    match r.test {
        StatTest::T => format!("t({})", df(r.df[0])),
        StatTest::F => format!("F({}, {})", df(r.df[0]), df(r.df[1])),
        StatTest::ChiSquare => format!("χ²({})", df(r.df[0])),
        StatTest::R => format!("r({})", df(r.df[0])),
        StatTest::Z => "z".into(),
    }
}

/// Check Statistics on any text (pasted, a manuscript).
#[uniffi::export]
pub fn check_statistics_text(text: String) -> Vec<StatResult> {
    check_text(&text)
}

#[uniffi::export]
impl Library {
    /// Check Statistics on a paper's text (its reading view's text, fulltext.txt); empty when the
    /// paper has no full text on this device.
    pub fn check_statistics(&self, paper_id: String) -> Vec<StatResult> {
        self.file_path(paper_id, crate::model::FileKind::Fulltext)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| check_text(&t))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol * b.abs().max(1e-300)
    }

    // Reference values as R's pt, pf, pchisq and pnorm give them, computed independently with Python's
    // standard library: math.erfc for the normal and χ²(1), Simpson integration (2·10^5 steps) of the
    // t and F densities; and closed forms (t with 1 and 2 df, F(2, d2), χ²(2)).
    #[test]
    fn distributions_match_reference_values() {
        assert!(close(t_two_tailed(2.20, 28.0), 0.036225485, 1e-6), "{}", t_two_tailed(2.20, 28.0));
        assert!(close(t_two_tailed(1.0, 1.0), 0.5, 1e-12)); // Cauchy: 2 * (1/2 - atan(1)/π)
        assert!(close(t_two_tailed(2.0, 2.0), 1.0 - 2.0 / 6f64.sqrt(), 1e-12)); // closed form for df 2
        assert!(close(f_upper(4.5, 2.0, 30.0), 0.019536633, 1e-6), "{}", f_upper(4.5, 2.0, 30.0));
        assert!(close(f_upper(4.5, 2.0, 30.0), 1.3f64.powf(-15.0), 1e-12)); // F(2, d2): (1 + 2f/d2)^(-d2/2)
        assert!(close(f_upper(1.0, 2.0, 2.0), 0.5, 1e-12)); // F(2,2): 1/(1+f)
        assert!(close(chi2_upper(3.84, 1.0), 0.050043521, 1e-7), "{}", chi2_upper(3.84, 1.0));
        assert!(close(chi2_upper(5.991, 2.0), (-5.991f64 / 2.0).exp(), 1e-12)); // df 2: e^(-x/2)
        assert!(close(z_two_tailed(1.959964), 0.049999998, 1e-7));
        assert!(close(t_two_tailed(1.65, 28.0), 0.110118055, 1e-6));
        assert!(close(r_two_tailed(0.45, 28.0), 0.012591071, 1e-6));
        assert!(close(z_two_tailed(3.0), 0.0026997961, 1e-6));
        assert!(close(z_two_tailed(6.0), 1.973175e-9, 1e-5));
        // r(28) = .45: t = .45 * sqrt(28 / (1 - .2025)) = 2.6665...
        assert!(close(r_two_tailed(0.45, 28.0), t_two_tailed(0.45 * (28.0f64 / 0.7975).sqrt(), 28.0), 1e-12));
        assert!(close(ln_gamma(0.5), std::f64::consts::PI.sqrt().ln(), 1e-13));
        assert!(close(ln_gamma(10.0), 362_880f64.ln(), 1e-13));
    }

    fn one(text: &str) -> StatResult {
        let r = check_text(text);
        assert_eq!(r.len(), 1, "{text}: {r:?}");
        r.into_iter().next().unwrap()
    }

    #[test]
    fn finds_and_checks_each_kind() {
        let r = one("The groups differed, t(28) = 2.20, p = .036.");
        assert_eq!((r.test, r.df.clone(), r.value, r.comparison), (StatTest::T, vec![28.0], 2.20, PComparison::Equal));
        assert_eq!(r.verdict, StatVerdict::Consistent);
        assert_eq!(r.text, "t(28) = 2.20, p = .036");
        assert_eq!(r.offset, 21);
        assert_eq!(one("F(2, 30) = 4.50, p = .02").verdict, StatVerdict::Consistent);
        assert_eq!(one("χ2(1) = 3.84, p = .05").verdict, StatVerdict::Consistent);
        assert_eq!(one("χ²(1, N = 120) = 3.84, p = .05").verdict, StatVerdict::Consistent);
        assert_eq!(one("r(28) = .45, p = .013").verdict, StatVerdict::Consistent);
        assert_eq!(one("z = 3.00, p = .003").verdict, StatVerdict::Consistent);
        assert_eq!(one("z = 3.00, p < .01").verdict, StatVerdict::Consistent);
    }

    #[test]
    fn inconsistent_and_decision_errors() {
        // computed .036: .045 is off but still significant
        assert_eq!(one("t(28) = 2.20, p = .045").verdict, StatVerdict::Inconsistent);
        // computed .036 reported as not significant
        assert_eq!(one("t(28) = 2.20, p = .36").verdict, StatVerdict::DecisionError);
        // computed .11 (t(28) = 1.65) reported significant
        assert_eq!(one("t(28) = 1.65, p < .05").verdict, StatVerdict::DecisionError);
        // p < .001 but computed .0026
        assert_eq!(one("z = 3.00, p < .001").verdict, StatVerdict::Inconsistent);
        // p > .05 but computed .036
        assert_eq!(one("t(28) = 2.20, p > .05").verdict, StatVerdict::DecisionError);
    }

    #[test]
    fn rounding_of_the_statistic_is_allowed() {
        // t = 2.0 stands for 1.95..2.05: p from .0497 to .061 (df 28); .05 fits
        assert_eq!(one("t(28) = 2.0, p = .05").verdict, StatVerdict::Consistent);
        // t = 2.00 is 1.995..2.005: p .0547 to .0559; .05 (.045 to .055) still meets it, .07 doesn't,
        // and .04 makes it significant
        assert_eq!(one("t(28) = 2.00, p = .05").verdict, StatVerdict::Consistent);
        assert_eq!(one("t(28) = 2.00, p = .07").verdict, StatVerdict::Inconsistent);
        assert_eq!(one("t(28) = 2.00, p = .04").verdict, StatVerdict::DecisionError);
        // p = .000 means < .0005
        assert_eq!(one("t(100) = 8.1, p = .000").verdict, StatVerdict::Consistent);
    }

    #[test]
    fn writing_variants() {
        // Unicode minus, Welch's df, ≤, no spaces, effect size between
        let r = one("t(27.4) = −2.20, p ≤ .04");
        assert_eq!((r.value, r.df.clone(), r.comparison), (-2.2, vec![27.4], PComparison::LessOrEqual));
        assert_eq!(r.verdict, StatVerdict::Consistent);
        assert_eq!(one("t(28)=2.20,p=.036").verdict, StatVerdict::Consistent);
        assert_eq!(one("t(28) = 2.20, d = 0.81, p = .036").verdict, StatVerdict::Consistent);
        assert_eq!(one("chi-square(1) = 3.84, p = .050").verdict, StatVerdict::Consistent);
        // χ²(2) = 6.10: e^(-3.05) = .0474
        assert_eq!(one("Chi-Square(2, N = 1,050) = 6.10, p = .047").verdict, StatVerdict::Consistent);
        assert_eq!(one("t(28) = 2.20 p = .036").verdict, StatVerdict::Consistent);
        assert_eq!(one("t(28) = 2.20, p = 0.036").verdict, StatVerdict::Consistent);
        // not reported with a p, or "ns": nothing
        assert!(check_text("t(28) = 2.20, ns. F(1, 20) = 0.3.").is_empty());
        // offsets are in characters, after non-ASCII text
        let r = check_text("Größe: χ²(2) = 5.99, p = .05; then z = 1.96, p = .05.");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].offset, 7);
        assert_eq!(r[1].test, StatTest::Z);
        assert_eq!(r[1].offset as usize, "Größe: χ²(2) = 5.99, p = .05; then ".chars().count());
    }

    #[test]
    fn one_tailed_when_the_text_says_so() {
        // two-tailed .036, one-tailed .018
        assert_eq!(one("t(28) = 2.20, p = .018").verdict, StatVerdict::Inconsistent);
        let r = check_text("We used one-tailed tests. t(28) = 2.20, p = .018.");
        assert_eq!(r[0].verdict, StatVerdict::ConsistentOneTailed);
    }

    #[test]
    fn labels() {
        let r = one("F(2, 30) = 4.50, p = .02");
        assert_eq!(test_label(&r), "F(2, 30)");
        assert_eq!(r.computed_label(), "= .020");
        assert_eq!(format_p(0.0004), "< .001");
    }
}
