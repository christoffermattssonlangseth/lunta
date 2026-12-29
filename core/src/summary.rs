//! A summary of a whole paper, written by a language model and kept in the paper (the reading
//! view's own; the apps show it folded at the top: apple/Shared/PaperSummary.swift). Like an
//! explanation (`explain.rs`) it is an `AnnotationKind::Explanation`, but it quotes no passage:
//! `location` "paper", the reader's focus in `prefix` ("I'm presenting Figure 7"), the model that
//! wrote it in `color`. It syncs like a highlight and is drawn into the reading view when it is
//! shown, never written into the EPUB, which is made anew whenever the paper is converted again.
//!
//! What the model gets: the paper's title and abstract, and its reading view's text. A paper is
//! usually longer than a model's context, so the text is cut to a budget: the start of the paper,
//! every figure's caption (a summary is often wanted for one figure), and, when the reader asks
//! for a focus, the paragraphs that match it.

use crate::model::*;
use crate::tidy::ModelPrompt;
use crate::Library;

/// Characters of the reading view's text given to the model: a cloud model's context is wide
/// enough for most papers whole.
const BUDGET: usize = 28_000;
/// … and what an on-device model gets: its context is about 4,000 tokens, which the instructions,
/// the abstract and the summary itself have to fit in too.
const ON_DEVICE_BUDGET: u32 = 5_000;

/// What to pass as `max_chars` when the model that writes the summary is the one on the device.
#[uniffi::export]
pub fn on_device_summary_budget() -> u32 {
    ON_DEVICE_BUDGET
}
/// Characters of the abstract given.
const ABSTRACT: usize = 2_000;
/// The longest focus taken from the reader.
const FOCUS: usize = 300;
/// Paragraphs shorter than this are page furniture, not prose.
const SHORT_PARA: usize = 40;

pub const SUMMARY_INSTRUCTIONS: &str = "You summarise one scientific paper for the reader who asked, \
from the paper's own text given here. Write what the paper asked, how it went about it, what it found, \
and what the findings do and don't support. Keep every comparison, direction and number exactly as the \
paper states it, and name the figure a result comes from where the text does. Where the text given is \
cut short, say what is missing rather than filling it in, and never invent a result, a number or a \
citation. Write plain prose in short paragraphs under a few headings written as \"## Heading\"; no lists \
of bullet points, no preamble, and don't open by repeating the title.";

/// The paragraphs of the reading view's text, as `dom_text` gives them (blank-line separated).
fn paragraphs(text: &str) -> Vec<&str> {
    text.split('\n').map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// A figure's or table's caption ("Figure 7: …", "Fig. 2 |", "Table 1.").
fn is_caption(p: &str) -> bool {
    let head: String = p.chars().take(24).collect::<String>().to_lowercase();
    (head.starts_with("figure") || head.starts_with("fig.") || head.starts_with("table")
        || head.starts_with("extended data") || head.starts_with("supplemental"))
        && p.len() > SHORT_PARA
}

/// How well a paragraph matches the reader's focus: the number of its words that appear in it.
/// "Figure 7" matches the caption of figure 7 and the sentences that mention it, not figure 1's.
fn focus_score(p: &str, words: &[String]) -> usize {
    if words.is_empty() {
        return 0;
    }
    let low = p.to_lowercase();
    words.iter().filter(|w| low.contains(w.as_str())).count()
}

/// The words of the focus worth matching on (the short, everyday ones left out).
fn focus_words(focus: &str) -> Vec<String> {
    const SKIP: [&str; 24] = [
        "the", "a", "an", "and", "or", "of", "in", "on", "for", "to", "is", "are", "i", "im", "i'm",
        "my", "me", "we", "this", "that", "it", "its", "am", "be",
    ];
    focus
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.trim().to_lowercase())
        .filter(|w| w.len() > 1 && !SKIP.contains(&w.as_str()))
        .collect()
}

/// The paper's text cut to `budget` characters: the paragraphs that match the focus first, then
/// the captions, then the paper from its start, each kept in the order it is written in. Whole
/// paragraphs, so nothing is given to the model half-said; `true` when anything was left out.
fn text_for_model(text: &str, focus: &str, budget: usize) -> (String, bool) {
    let paras = paragraphs(text);
    let words = focus_words(focus);
    let mut take: Vec<bool> = vec![false; paras.len()];
    let mut used = 0usize;
    // in turn: the focus's own paragraphs, every caption, then the paper from the top
    let mut order: Vec<usize> = (0..paras.len()).collect();
    if !words.is_empty() {
        let mut scored: Vec<(usize, usize)> =
            order.iter().map(|&i| (focus_score(paras[i], &words), i)).filter(|&(s, _)| s > 0).collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, i) in scored {
            if used + paras[i].len() > budget {
                continue;
            }
            take[i] = true;
            used += paras[i].len() + 2;
        }
    }
    order.retain(|&i| !take[i]);
    let (captions, rest): (Vec<usize>, Vec<usize>) = order.into_iter().partition(|&i| is_caption(paras[i]));
    for i in captions.into_iter().chain(rest) {
        if used + paras[i].len() > budget {
            continue;
        }
        take[i] = true;
        used += paras[i].len() + 2;
    }
    let mut out = String::new();
    let mut cut = false;
    for (i, p) in paras.iter().enumerate() {
        if take[i] {
            if !out.is_empty() {
                out += "\n\n";
            }
            out += p;
        } else if p.len() > SHORT_PARA {
            cut = true;
        }
    }
    (out, cut)
}

/// A summary of the whole paper, rather than an explanation of a passage: an explanation that
/// quotes nothing (`apple/Shared/PaperSummary.swift` asks the same of an annotation).
pub fn is_paper_summary(a: &Annotation) -> bool {
    a.kind == AnnotationKind::Explanation && a.quote.trim().is_empty()
}

/// What to give the model for a summary of the paper. `focus`: what the reader wants it for
/// ("I'm presenting Figure 7 at a journal club"), or "". `about_me`: the reader's note on
/// themselves (Settings), or "".
pub fn summary_prompt(meta: &PaperMeta, text: &str, focus: &str, about_me: &str, budget: usize) -> ModelPrompt {
    let focus = squeeze(focus, FOCUS);
    let (body, cut) = text_for_model(text, &focus, if budget == 0 { BUDGET } else { budget });
    let mut prompt = String::new();
    let title = meta.title.trim();
    if !title.is_empty() {
        prompt += &format!("Paper: {title}\n\n");
    }
    let authors = meta.authors.join(", ");
    if !authors.is_empty() {
        prompt += &format!("Authors: {}\n\n", squeeze(&authors, 300));
    }
    let abs = squeeze(&meta.abstract_text, ABSTRACT);
    if !abs.is_empty() {
        prompt += &format!("Abstract: {abs}\n\n");
    }
    prompt += &format!("The paper's text{}:\n{body}\n\n", if cut { ", in the parts that fit here" } else { "" });
    if focus.is_empty() {
        prompt += "Summarise this paper.";
    } else {
        prompt += &format!("Summarise this paper. The reader says what they want it for: “{focus}”. \
Cover the paper as a whole, and give what they asked about the most room.");
    }
    if cut {
        prompt += " Parts of the paper are not given above; say so where your summary would need them.";
    }
    let mut instructions = SUMMARY_INSTRUCTIONS.to_string();
    let me = squeeze(about_me, 400);
    if !me.is_empty() {
        instructions += &format!(" The reader describes themselves: “{me}”. Pitch the summary to what they \
likely know and don't: skip what they know, spell out what they don't.");
    }
    ModelPrompt { instructions, prompt, max_tokens: 1400, ids: vec![] }
}

/// `s` with its whitespace collapsed, at most `n` characters, cut at a word.
fn squeeze(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        return s;
    }
    let cut: String = s.chars().take(n).collect();
    let cut = cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut);
    format!("{cut}…")
}

#[uniffi::export]
impl Library {
    /// What to give a model to summarise the paper (see `summary_prompt`): from its reading view,
    /// which must be on this device. `focus`: what the reader wants the summary for, or "".
    /// `max_chars`: how much of the paper's text to give (0: as much as a cloud model takes;
    /// `ON_DEVICE_BUDGET` for the model on this device).
    pub fn summary_prompt(&self, paper: String, focus: String, about_me: String, max_chars: u32) -> Result<ModelPrompt> {
        let p = self.paper(paper.clone()).ok_or(CoreError::NotFound(paper.clone()))?;
        if p.keep_from_ai {
            return Err(crate::kept_from_ai_error());
        }
        if self.file_path(paper.clone(), FileKind::Epub).is_none() {
            return Err(CoreError::NotFound("the paper's reading view isn't on this device".into()));
        }
        let book = self.open_epub(paper)?;
        let text = crate::highlight::dom_text(&std::fs::read_to_string(&book.combined)?);
        Ok(summary_prompt(&p.meta, &text, &focus, &about_me, max_chars as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> PaperMeta {
        PaperMeta { title: "A paper".into(), abstract_text: "An abstract.".into(), ..PaperMeta::default() }
    }

    #[test]
    fn the_whole_paper_goes_when_it_fits() {
        let text = "Introduction text that is long enough to count as prose here.\n\nFigure 1: a caption that is long enough to count.";
        let (body, cut) = text_for_model(text, "", BUDGET);
        assert!(body.contains("Introduction text"));
        assert!(body.contains("Figure 1"));
        assert!(!cut);
    }

    #[test]
    fn the_focus_and_the_captions_are_kept_when_the_paper_is_cut() {
        let filler = "Filler prose about something else entirely, repeated to take up room in the budget.";
        let mut text = String::new();
        for _ in 0..40 {
            text += filler;
            text += "\n\n";
        }
        text += "Figure 7: the graphical summary of the whole study, drawn as three panels.\n\n";
        text += "We show in Figure 7 that the treated animals recover.";
        let budget = 600;
        let (body, cut) = text_for_model(&text, "I'm presenting Figure 7", budget);
        assert!(cut, "the filler should not all fit");
        assert!(body.contains("Figure 7: the graphical summary"), "the focus's caption is kept: {body}");
        assert!(body.contains("treated animals recover"), "the paragraph naming it is kept: {body}");
        assert!(body.len() <= budget + 200);
    }

    #[test]
    fn the_paragraphs_keep_the_order_they_are_written_in() {
        let text = "First paragraph of the paper, long enough to be prose.\n\nFigure 1: a caption long enough to count as one.\n\nLast paragraph of the paper, long enough to be prose.";
        let (body, _) = text_for_model(text, "Figure 1", BUDGET);
        let first = body.find("First paragraph").unwrap();
        let fig = body.find("Figure 1").unwrap();
        let last = body.find("Last paragraph").unwrap();
        assert!(first < fig && fig < last, "out of order: {body}");
    }

    #[test]
    fn the_focus_is_in_the_prompt_and_the_instructions_say_how_to_write() {
        let p = summary_prompt(&meta(), "Some prose that is long enough to be kept in the text.", "I'm presenting Figure 7", "", 0);
        assert!(p.prompt.contains("I'm presenting Figure 7"));
        assert!(p.prompt.contains("Paper: A paper"));
        assert!(p.instructions.contains("never invent"));
    }

    #[test]
    fn the_readers_note_on_themselves_reaches_the_model() {
        let p = summary_prompt(&meta(), "Some prose that is long enough to be kept in the text.", "", "a neuroscientist, little statistics", 0);
        assert!(p.instructions.contains("neuroscientist"));
    }

    #[test]
    fn a_cut_paper_says_so_to_the_model() {
        let filler = "Filler prose about something else entirely, repeated to take up room in the budget.";
        let text = filler.repeat(40).replace("budget.", "budget.\n\n");
        let (_, cut) = text_for_model(&text, "", 300);
        assert!(cut);
        let p = summary_prompt(&meta(), &text, "", "", 0);
        assert!(p.prompt.contains("Summarise this paper."));
    }
}
