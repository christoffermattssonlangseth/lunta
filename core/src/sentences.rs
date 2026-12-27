//! Sentences of a paragraph: for the voice (`tts::text::chunks`) and for Highlight Sentence while
//! listening (`Library::highlight_heard`), which finds the sentence being read.

/// Words a full stop doesn't end a sentence after (lower-cased, without the stop).
const ABBREVIATIONS: &[&str] = &[
    "al", "approx", "ca", "cf", "co", "corp", "dept", "dr", "e.g", "eq", "eqs", "est", "et", "etc", "fig", "figs",
    "i.e", "inc", "jr", "ltd", "mr", "mrs", "ms", "nos", "p", "pp", "prof", "ref", "refs", "resp", "sr", "st",
    "suppl", "tab", "u.k", "u.s", "viz", "vol", "vs",
    // Swedish, Danish and Norwegian ("t.ex.", "bl.a.", "s.k.", "dvs.", "f.eks.") and German ("z.B.", "bzw.")
    "bl.a", "bzw", "d.h", "d.v.s", "dvs", "f.eks", "fr.o.m", "inkl", "jfr", "kap", "m.fl", "m.m", "mv", "nr",
    "o.s.v", "osv", "s", "s.k", "t.ex", "t.o.m", "ung", "usw", "vgl", "z.b",
];

/// Cuts text into sentences. A full stop doesn't end one after an abbreviation, an initial
/// ("J. Smith"), inside a number ("3.5") or before a lower-case word.
pub fn sentences(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    spans(text).into_iter().map(|(s, e)| chars[s..e].iter().collect()).collect()
}

/// Where the sentences of `text` are: ranges of `chars` indices, spaces around each left out.
pub fn spans(text: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if matches!(c, '.' | '!' | '?' | '…') {
            // take closing quotes and brackets and repeated marks with the sentence
            let mut end = i + 1;
            while end < chars.len() && matches!(chars[end], '.' | '!' | '?' | '"' | '”' | '’' | '\'' | ')' | ']') {
                end += 1;
            }
            let at_space = end >= chars.len() || chars[end].is_whitespace();
            if at_space && (c != '.' || ends_sentence(&chars, start, i, end)) {
                push_trimmed(&mut out, &chars, start, end);
                start = end;
            }
            i = end;
            continue;
        }
        i += 1;
    }
    push_trimmed(&mut out, &chars, start, chars.len());
    out
}

fn push_trimmed(out: &mut Vec<(usize, usize)>, chars: &[char], mut s: usize, mut e: usize) {
    while s < e && chars[s].is_whitespace() {
        s += 1;
    }
    while e > s && chars[e - 1].is_whitespace() {
        e -= 1;
    }
    if s < e {
        out.push((s, e));
    }
}

/// Is the full stop at `dot` the end of a sentence? (`end`: just after the stop and anything closing it.)
fn ends_sentence(chars: &[char], start: usize, dot: usize, end: usize) -> bool {
    // the word before the stop
    let mut w = dot;
    while w > start && !chars[w - 1].is_whitespace() && chars[w - 1] != '(' {
        w -= 1;
    }
    let word: String = chars[w..dot].iter().collect::<String>().to_lowercase();
    let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    if ABBREVIATIONS.contains(&word) {
        return false;
    }
    // an initial: one capital letter ("J. Smith"), but not a sentence ending in "I." or a gene "A."
    let letters: Vec<char> = chars[w..dot].iter().filter(|c| c.is_alphabetic()).copied().collect();
    if letters.len() == 1 && letters[0].is_uppercase() && dot - w == 1 {
        return false;
    }
    // the next word starts with a lower-case letter: not a new sentence
    let mut n = end;
    while n < chars.len() && chars[n].is_whitespace() {
        n += 1;
    }
    if n < chars.len() && chars[n].is_lowercase() {
        return false;
    }
    true
}

/// Lower-cased words (letters and digits only) with the `chars` index where each ends.
fn words(chars: &[char]) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut w = String::new();
    for (i, c) in chars.iter().enumerate() {
        if c.is_alphanumeric() {
            w.extend(c.to_lowercase());
        } else if !w.is_empty() {
            out.push((std::mem::take(&mut w), i));
        }
    }
    if !w.is_empty() {
        out.push((w, chars.len()));
    }
    out
}

/// The sentence of `paragraph` being read aloud, as a range of `chars` indices.
///
/// `heard`: what the voice has said of the paragraph so far, up to the word it is saying (the
/// system voice knows; it may be the spoken form, "Figure" for "Fig."), or "" when only the
/// share of the paragraph is known: `fraction`, 0 to 1, how far the voice is through it (the
/// natural voice's time). The last words heard are looked for in the paragraph; found once, they
/// say where the voice is, otherwise `fraction` does.
///
/// Asked for during the first two words of a sentence (or within a sixth of the way into a short
/// one), the sentence just finished is meant, not the one just begun: it is the one that was
/// heard when the button was pressed. A sentence heard to its end is itself.
pub fn heard_sentence(paragraph: &str, heard: &str, fraction: f64) -> Option<(usize, usize)> {
    let chars: Vec<char> = paragraph.chars().collect();
    let spans = spans(paragraph);
    if spans.is_empty() {
        return None;
    }
    let fraction = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    let mut at = ((chars.len() as f64) * fraction).round() as usize;
    let page = words(&chars);
    let said: Vec<String> = words(&heard.chars().collect::<Vec<_>>()).into_iter().map(|(w, _)| w).collect();
    for n in [4usize, 3, 2] {
        if said.len() < n {
            continue;
        }
        let tail = &said[said.len() - n..];
        let hits: Vec<usize> = (0..page.len().saturating_sub(n - 1))
            .filter(|&i| page[i..i + n].iter().map(|(w, _)| w).eq(tail.iter()))
            .map(|i| page[i + n - 1].1)
            .collect();
        if hits.len() == 1 {
            at = hits[0];
            break;
        }
    }
    let k = spans.iter().position(|&(_, e)| at <= e).unwrap_or(spans.len() - 1);
    let (s, e) = spans[k];
    if k > 0 && at >= s {
        // (a word begun counts as one)
        let begun = words(&chars[s..at.min(e)]).len();
        // (a short sentence heard to its end is that sentence)
        let whole = words(&chars[s..e]).len();
        if begun < whole && (begun <= 2 || (at - s) * 6 < (e - s)) {
            return Some(spans[k - 1]);
        }
    }
    Some((s, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(p: &str, h: &str, f: f64) -> String {
        let (s, e) = heard_sentence(p, h, f).unwrap();
        p.chars().skip(s).take(e - s).collect()
    }

    const P: &str = "Microglia were counted in each lesion. The rim had more iron (see Fig. 2) than the core. Cells were washed twice and imaged again later that day.";

    #[test]
    fn spans_match_sentences() {
        let s = spans("  One. Two two.  ");
        assert_eq!(s, vec![(2, 6), (7, 15)]);
        assert_eq!(sentences(P).len(), 3);
    }

    #[test]
    fn heard_words_place_the_voice() {
        assert_eq!(heard(P, "Microglia were counted in each", 0.0), "Microglia were counted in each lesion.");
        // spoken "Figure" for "Fig.": the last words still match ("2 than the")
        assert_eq!(heard(P, "Microglia were counted in each lesion. The rim had more iron see Figure 2 than the", 0.9), "The rim had more iron (see Fig. 2) than the core.");
        assert_eq!(heard(P, "Cells were washed twice and imaged", 0.0), "Cells were washed twice and imaged again later that day.");
    }

    #[test]
    fn the_sentence_just_finished_is_meant_at_the_start_of_the_next() {
        assert_eq!(heard(P, "lesion. The", 0.0), "Microglia were counted in each lesion.");
        assert_eq!(heard(P, "each lesion. The rim", 0.0), "Microglia were counted in each lesion.");
        assert_eq!(heard(P, "lesion. The rim had more", 0.0), "The rim had more iron (see Fig. 2) than the core.");
        // the first sentence is always itself
        assert_eq!(heard(P, "Microglia", 0.0), "Microglia were counted in each lesion.");
    }

    #[test]
    fn without_words_the_share_of_the_paragraph_places_it() {
        assert_eq!(heard(P, "", 0.1), "Microglia were counted in each lesion.");
        assert_eq!(heard(P, "", 0.45), "The rim had more iron (see Fig. 2) than the core.");
        assert_eq!(heard(P, "", 1.0), "Cells were washed twice and imaged again later that day.");
        assert_eq!(heard(P, "", f64::NAN), "Microglia were counted in each lesion.");
        // words that occur twice don't decide: the share does
        assert_eq!(heard("A cat sat. A cat ran away from here.", "a cat", 0.8), "A cat ran away from here.");
        assert!(heard_sentence("   ", "", 0.5).is_none());
    }
}
