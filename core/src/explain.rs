//! Explanations of passages a reader found unclear (`AnnotationKind::Explanation`): what to give
//! the model that writes one. The apps run it on their own model (Apple's on the Mac, iPhone and
//! iPad: AskEngine.plainAnswer) and save the answer as an explanation anchored to the passage,
//! shown in the reading view under the paragraph it explains (apple/Shared/Explain.swift).
//!
//! The model gets the paper's title and abstract, the text around the passage in the reading view
//! (so a symbol or abbreviation defined just before is there) and, when the reader has written one,
//! a note on who they are, so the explanation fits what they know.

use crate::model::*;
use crate::tidy::ModelPrompt;
use crate::Library;

/// Characters of the reading view's text given before and after the passage.
const BEFORE: usize = 1600;
const AFTER: usize = 700;
/// Characters of the abstract given.
const ABSTRACT: usize = 1400;
/// The longest passage explained (a longer selection is cut).
const PASSAGE: usize = 1500;

pub const EXPLAIN_INSTRUCTIONS: &str = "You explain a passage of a scientific paper to one reader who found it unclear. \
Say what the passage means in plain language: define its terms and abbreviations, and for an equation say what each \
symbol stands for and what the equation expresses, term by term. Use the paper's text given here and general knowledge \
of the field. If the text given doesn't define something, say that it isn't defined here rather than guessing what the \
authors meant. Keep every comparison, direction and number exactly as the paper states it. \
Write 2 to 4 short paragraphs of plain text: no headings, no lists, no preamble, and don't repeat the passage.";

/// What to give the model for an explanation of `quote`, which starts at `start` (a UTF-16 offset
/// into the reading view's text, as the reader's `luntaSelection()` gives it). `about_me`: the
/// reader's note on themselves ("neuroscientist, little statistics"), or "". `equation`: when the
/// passage is (or holds) an equation, its LaTeX (the page's MathML `alttext` or TeX annotation),
/// which reads far better than the MathML's text run together; or "".
pub fn explain_prompt(meta: &PaperMeta, text: &str, quote: &str, start: u64, about_me: &str, equation: &str) -> ModelPrompt {
    let quote = clip(quote.trim(), PASSAGE);
    let at = byte_at(text, start as usize)
        .filter(|&i| text[i..].starts_with(quote.split_whitespace().next().unwrap_or("")))
        .or_else(|| text.find(quote.as_str()));
    let (before, after) = match at {
        Some(i) => {
            let end = (i + quote.len()).min(text.len());
            let end = (end..=text.len()).find(|&j| text.is_char_boundary(j)).unwrap_or(text.len());
            (tail(&text[..i], BEFORE), head(&text[end..], AFTER))
        }
        None => (String::new(), String::new()),
    };
    let mut prompt = String::new();
    let title = meta.title.trim();
    if !title.is_empty() {
        prompt += &format!("Paper: {title}\n\n");
    }
    let abs = meta.abstract_text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !abs.is_empty() {
        prompt += &format!("Abstract: {}\n\n", clip(&abs, ABSTRACT));
    }
    if !before.is_empty() || !after.is_empty() {
        prompt += &format!("Text around the passage:\n…{before}[[{quote}]]{after}…\n\n");
    }
    let tex = equation.split_whitespace().collect::<Vec<_>>().join(" ");
    if tex.is_empty() {
        prompt += &format!("The passage the reader found unclear:\n“{quote}”\n\nExplain it.");
    } else {
        prompt += &format!(
            "The passage the reader found unclear:\n“{quote}”\n\nIt is an equation; in LaTeX:\n{}\n\nExplain it: what each symbol stands for, then what the equation says.",
            clip(&tex, PASSAGE)
        );
    }
    let mut instructions = EXPLAIN_INSTRUCTIONS.to_string();
    let me = about_me.split_whitespace().collect::<Vec<_>>().join(" ");
    if !me.is_empty() {
        instructions += &format!(" The reader describes themselves: “{}”. Pitch the explanation to what they likely know \
and don't: skip what they know, spell out what they don't.", clip(&me, 400));
    }
    ModelPrompt { instructions, prompt, max_tokens: 500, ids: vec![] }
}

#[uniffi::export]
impl Library {
    /// What to give a model to explain `quote` in the paper (see `explain_prompt`): from its
    /// reading view, which must be on this device. `start`: where the passage starts (UTF-16, as
    /// the reader's selection gives it).
    /// `equation`: the LaTeX of an equation in the passage, or "".
    pub fn explanation_prompt(&self, paper: String, quote: String, start: u64, about_me: String, equation: String) -> Result<ModelPrompt> {
        let p = self.paper(paper.clone()).ok_or(CoreError::NotFound(paper.clone()))?;
        if p.keep_from_ai {
            return Err(crate::kept_from_ai_error());
        }
        if quote.trim().is_empty() {
            return Err(CoreError::Invalid("select a passage to explain".into()));
        }
        if self.file_path(paper.clone(), FileKind::Epub).is_none() {
            return Err(CoreError::NotFound("the paper's reading view isn't on this device".into()));
        }
        let book = self.open_epub(paper)?;
        let text = crate::highlight::dom_text(&std::fs::read_to_string(&book.combined)?);
        Ok(explain_prompt(&p.meta, &text, &quote, start, &about_me, &equation))
    }
}

/// The byte index of UTF-16 offset `u16` in `s` (None past its end).
fn byte_at(s: &str, u16: usize) -> Option<usize> {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= u16 {
            return Some(i);
        }
        n += c.len_utf16();
    }
    (n == u16).then_some(s.len())
}

/// At most `n` characters, cut at a word.
fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let cut: String = s.chars().take(n).collect();
    let cut = cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut);
    format!("{cut}…")
}

/// The last `n` characters of `s`, from a word's start, whitespace collapsed.
fn tail(s: &str, n: usize) -> String {
    let skip = s.chars().count().saturating_sub(n);
    let t: String = s.chars().skip(skip).collect();
    let t = if skip > 0 { t.split_once(char::is_whitespace).map(|(_, b)| b.to_string()).unwrap_or(t) } else { t };
    squash(&t)
}

/// The first `n` characters of `s`, to a word's end, whitespace collapsed.
fn head(s: &str, n: usize) -> String {
    let long = s.chars().count() > n;
    let t: String = s.chars().take(n).collect();
    let t = if long { t.rsplit_once(char::is_whitespace).map(|(a, _)| a.to_string()).unwrap_or(t) } else { t };
    squash(&t)
}

/// Whitespace runs as one space, keeping a leading or trailing space (the passage's neighbours).
fn squash(s: &str) -> String {
    let lead = s.starts_with(char::is_whitespace);
    let trail = s.ends_with(char::is_whitespace);
    let mid = s.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}{mid}{}", if lead && !mid.is_empty() { " " } else { "" }, if trail && !mid.is_empty() { " " } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> PaperMeta {
        PaperMeta { title: "Cortex maps".into(), abstract_text: "We   mapped cells.".into(), ..Default::default() }
    }

    #[test]
    fn the_passage_with_its_surroundings_title_and_abstract() {
        let text = "Intro. Here α denotes the decay rate.\n  Then N(t) = N0 e^{-αt} holds for all cells. Later text.";
        let quote = "N(t) = N0 e^{-αt}";
        let start = text[..text.find(quote).unwrap()].encode_utf16().count() as u64;
        let p = explain_prompt(&meta(), text, quote, start, "", "");
        assert!(p.prompt.starts_with("Paper: Cortex maps\n\nAbstract: We mapped cells.\n\n"));
        assert!(p.prompt.contains("…Intro. Here α denotes the decay rate. Then [[N(t) = N0 e^{-αt}]] holds for all cells. Later text.…"), "{}", p.prompt);
        assert!(p.prompt.ends_with("“N(t) = N0 e^{-αt}”\n\nExplain it."));
        assert!(!p.instructions.contains("describes themselves"));
        assert_eq!(p.max_tokens, 500);
    }

    #[test]
    fn a_wrong_offset_finds_the_passage_by_its_text_and_the_reader_note_goes_in() {
        let text = "Before. The Hill coefficient was 2.4 in mutants. After.";
        let p = explain_prompt(&meta(), text, "Hill coefficient", 9999, "  clinician,\n no maths ", "");
        assert!(p.prompt.contains("…Before. The [[Hill coefficient]] was 2.4 in mutants. After.…"), "{}", p.prompt);
        assert!(p.instructions.contains("“clinician, no maths”"));
    }

    #[test]
    fn a_passage_not_in_the_text_still_gets_a_prompt() {
        let p = explain_prompt(&PaperMeta::default(), "other text", "missing words", 0, "", "");
        assert_eq!(p.prompt, "The passage the reader found unclear:\n“missing words”\n\nExplain it.");
    }

    #[test]
    fn long_surroundings_are_cut_at_words() {
        let text = format!("{} PASSAGE {}", "word ".repeat(1000), "next ".repeat(1000));
        let start = text[..text.find("PASSAGE").unwrap()].encode_utf16().count() as u64;
        let p = explain_prompt(&meta(), &text, "PASSAGE", start, "", "");
        let around = p.prompt.split("Text around the passage:\n").nth(1).unwrap();
        assert!(around.starts_with("…word word"));
        assert!(around.contains("word [[PASSAGE]] next"));
        assert!(around.len() < BEFORE + AFTER + 200);
    }

    #[test]
    fn an_equation_comes_with_its_latex() {
        let text = "The decay follows N(t)=N0e−αt where α is the rate.";
        let quote = "N(t)=N0e−αt";
        let start = text[..text.find(quote).unwrap()].encode_utf16().count() as u64;
        let p = explain_prompt(&meta(), text, quote, start, "", " N(t) = N_0\n e^{-\\alpha t} ");
        assert!(p.prompt.ends_with("It is an equation; in LaTeX:\nN(t) = N_0 e^{-\\alpha t}\n\nExplain it: what each symbol stands for, then what the equation says."), "{}", p.prompt);
    }
}
