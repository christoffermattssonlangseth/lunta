//! Trying the on-device AI (core/src/llm) by hand:
//!
//!   cargo run --release --features llm --example ai -- download desktop|phone <dir>
//!   cargo run --release --features llm --example ai -- summarize <model.gguf> <source.txt> [title]
//!   cargo run --release --features llm --example ai -- ask <model.gguf> <fulltext.txt> <question>
//!   cargo run --release --features llm --example ai -- summarize-batch <model.gguf> <sources.jsonl> <out.jsonl>
//!
//! <source.txt> is what the reader's luntaSummarySource gives for a paper
//! (scripts/summary-source.mjs <all.xhtml> prints it).
//!
//! summarize-batch (the summary evaluation, eval/summaries): the model is loaded once; each line of
//! <sources.jsonl> is {"id", "title", "source"}, each line written to <out.jsonl> is {"id", "model",
//! "text" (the cleaned answer, also when the apps would refuse it), "acceptable" (what the apps
//! would show), "seconds", "first_seconds"}. Ids already in <out.jsonl> are skipped, so a run that
//! was stopped goes on where it was.
//!
//! LUNTA_SUMMARY_VARIANT tries other prompts than the apps' (the default, since 1.4.4 the
//! evaluation's "abstract,careful,greedy"). A variant is 1.4.3's prompt (all the excerpts,
//! temperature 0.2; "v1" alone) with a comma-separated list of
//! "positive" (the opening asked for, with examples of one, not only the openings ruled out),
//! "examples" (two worked examples before the paper: Lunta's own UI-test fixture paper and a
//! made-up trial, each summary written for it) and "retry" (once more, warmer, when the summary
//! begins with "This study", "The authors" …), "careful" (comparisons, directions and numbers kept as
//! the excerpts state them), "greedy" (temperature 0), "abstract" (only the abstract given),
//! "facts" (facts copied out first, then the summary from them) and "check" (a second pass: the
//! model checks its summary against the excerpts and may give a revised one); the last two are agy's.

use lunta_core::llm::prompt::{self, ChatTurn};
use lunta_core::llm::{ask, download, models, AiEngine};
use lunta_core::model::{Paper, PaperMeta};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).cloned().unwrap_or_else(|| usage());
    match args.first().map(String::as_str) {
        Some("download") => {
            let m = if arg(1) == "phone" { models::phone_model() } else { models::desktop_model() };
            let started = Instant::now();
            let mut last = 0;
            let r = download::download(&m, Path::new(&arg(2)), &download::HttpFetch, &mut |d, t| {
                if d - last > 50_000_000 || d == t {
                    last = d;
                    eprint!("\r{} of {}", models::size_label(d), models::size_label(t));
                }
                true
            });
            eprintln!();
            match r {
                Ok(p) => println!("{} in {:.0} s (SHA-256 checked)", p.display(), started.elapsed().as_secs_f64()),
                Err(e) => {
                    eprintln!("failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("summarize") => {
            let source = std::fs::read_to_string(arg(2)).expect("source text");
            let title = args.get(3).cloned().unwrap_or_default();
            let t0 = Instant::now();
            let e = AiEngine::load_model(Path::new(&arg(1)), "test", 4096, None).expect("model");
            eprintln!("loaded in {:.1} s; {} words of source", t0.elapsed().as_secs_f64(), source.split_whitespace().count());
            let t1 = Instant::now();
            let mut first: Option<f64> = None;
            let mut shown = 0;
            let s = e
                .write_summary(&title, &source, &mut |t| {
                    first.get_or_insert(t1.elapsed().as_secs_f64());
                    eprint!("{}", &t[shown.min(t.len())..]);
                    let _ = std::io::stderr().flush();
                    shown = t.len();
                    true
                })
                .expect("summary");
            eprintln!();
            println!(
                "first words after {:.1} s, done in {:.1} s\n{}",
                first.unwrap_or(0.0),
                t1.elapsed().as_secs_f64(),
                s.unwrap_or_else(|| "(not a summary)".into())
            );
        }
        Some("summarize-batch") => {
            let (model_arg, out_arg) = (arg(1), arg(3));
            let model = Path::new(&model_arg);
            let label = model.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let out = Path::new(&out_arg);
            let done: std::collections::HashSet<String> = std::fs::read_to_string(out)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .filter_map(|v| v["id"].as_str().map(String::from))
                .collect();
            let todo: Vec<serde_json::Value> = std::fs::read_to_string(arg(2))
                .expect("sources.jsonl")
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| serde_json::from_str(l).expect("a JSON line"))
                .filter(|v: &serde_json::Value| !done.contains(v["id"].as_str().unwrap_or("")))
                .collect();
            eprintln!("{} to do, {} done before", todo.len(), done.len());
            let variant = Variant::from_env();
            eprintln!("variant: {}", variant.name);
            let e = AiEngine::load_model(model, "test", 4096, None).expect("model");
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(out).expect("out.jsonl");
            for (k, v) in todo.iter().enumerate() {
                let id = v["id"].as_str().unwrap_or_default();
                let t = Instant::now();
                let mut first: Option<f64> = None;
                let mut last = String::new();
                let title = v["title"].as_str().unwrap_or_default();
                let source_owned = variant.source(v["source"].as_str().unwrap_or_default());
                let source = source_owned.as_str();
                let mut write = |temperature: f32| {
                    e.write_summary_with(&variant.instructions, &variant.examples, title, source, temperature, variant.max_tokens, &mut |s| {
                        first.get_or_insert(t.elapsed().as_secs_f64());
                        last = s.to_string();
                        true
                    })
                };
                let mut r = write(variant.temperature);
                let mut retried = false;
                // retry: once more, warmer, when the answer begins as the instructions rule out
                if variant.retry && matches!(&r, Ok(Some(s)) if prompt::summary_opener_banned(s)) {
                    retried = true;
                    let again = write(0.7);
                    if matches!(&again, Ok(Some(s)) if !prompt::summary_opener_banned(s)) {
                        r = again;
                    }
                }
                let (mut text, mut acceptable) = match r {
                    Ok(Some(s)) => (s, true),
                    Ok(None) => (last, false),
                    Err(err) => (format!("(error: {err})"), false),
                };
                // facts: the summary is what follows "SUMMARY:"
                let mut facts = String::new();
                if variant.facts {
                    if let Some(i) = text.find("SUMMARY:") {
                        facts = text[..i].trim().to_string();
                        text = text[i + "SUMMARY:".len()..].trim().to_string();
                    }
                    acceptable = prompt::summary_acceptable(&text);
                }
                // check: the model checks its summary against the excerpts and may revise it
                let mut revised = false;
                if variant.check && acceptable {
                    let user = format!("Paper excerpt:\n\n{source}\n\nDraft summary:\n{text}\n\n{CHECK}");
                    if let Ok(answer) = e.plain_answer(&variant.instructions, &user, 400) {
                        let answer = prompt::clean_summary(&answer);
                        if let Some(i) = answer.find("REVISED:") {
                            let new = answer[i + "REVISED:".len()..].trim().to_string();
                            if prompt::summary_acceptable(&new) {
                                text = new;
                                revised = true;
                            }
                        }
                    }
                }
                let line = serde_json::json!({
                    "id": id, "model": label, "variant": variant.name, "retried": retried, "revised": revised, "facts": facts, "text": text, "acceptable": acceptable,
                    "seconds": (t.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                    "first_seconds": first.map(|f| (f * 10.0).round() / 10.0),
                });
                writeln!(file, "{line}").expect("write");
                eprintln!("{}/{} {id} {:.1} s{}", k + 1, todo.len(), t.elapsed().as_secs_f64(), if acceptable { "" } else { " (not acceptable)" });
            }
        }
        Some("ask") => {
            let text = std::fs::read_to_string(arg(2)).expect("full text");
            let e = AiEngine::load_model(Path::new(&arg(1)), "test", 4096, None).expect("model");
            let paper = Paper {
                id: "p".into(),
                meta: PaperMeta { title: "The paper".into(), ..Default::default() },
                added: 0, modified: 0, has_pdf: false, has_epub: true, has_audio: false, read: true, starred: false,
                must_read: false, collections: vec![], tags: vec![], annotation_count: 0, cite_key: String::new(),
            };
            let p = ask::paper_prompt(&paper, &text, &[], &arg(3), &[]);
            for s in &p.sources {
                eprintln!("[{}] {}", s.n, ask::clip_for_display(&s.text));
            }
            let t = Instant::now();
            let a = e.write_answer(&p, &mut |_| true).expect("answer");
            println!("{a}\n({:.1} s)", t.elapsed().as_secs_f64());
        }
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!("usage: ai download desktop|phone <dir> | summarize <model.gguf> <source.txt> [title] | summarize-batch <model.gguf> <sources.jsonl> <out.jsonl> | ask <model.gguf> <fulltext.txt> <question>");
    std::process::exit(2)
}

/// A summary prompt to try (LUNTA_SUMMARY_VARIANT).
struct Variant {
    name: String,
    instructions: String,
    examples: Vec<ChatTurn>,
    retry: bool,
    temperature: f32,
    abstract_only: bool,
    max_tokens: u32,
    facts: bool,
    check: bool,
}

/// "facts" (agy's proposal): the facts copied first, as a scratchpad, then the summary from them.
const FACTS: &str = "First write FACTS: followed by 3 or 4 short points copied verbatim or nearly so from the excerpts, \
each keeping the exact subject, group or method, direction of any comparison, number, and any qualifier or exception. \
Then write SUMMARY: followed by 3 or 4 plain sentences (60 to 110 words) using only those facts. \
Keep the exact direction of every comparison or percentage (never rewrite \"A was 43.8% higher than B\" as an increase or decrease). \
Keep qualifiers and exceptions; if a nuance won't fit, leave the claim out rather than overgeneralize. \
Give a number only with the group, method or measure it belongs to.";

/// "check" (agy's proposal): the model checks its draft for the errors found most often.
const CHECK: &str = "Check the draft summary strictly against the paper excerpt above for only these errors: \
1. a reversed comparison or an altered percentage or direction; \
2. a number, finding or mechanism attached to the wrong group, drug, method or measure; \
3. a dropped exception, subgroup limit or hedge (\"trended toward\" or \"possible\" stated as certain). \
If there are no such errors, reply with exactly: OK \
Otherwise reply with REVISED: followed by the corrected summary in 3 or 4 plain sentences (60 to 110 words).";

/// "careful": now at the end of the apps' instructions (prompt::SUMMARY_CAREFUL).
const CAREFUL: &str = prompt::SUMMARY_CAREFUL;

const POSITIVE_OPENING: &str = "Begin with the main finding or with what was studied, in the paper's own terms \
(for example \"Upper-layer neurons switch on…\" or \"Daily text-message reminders raised…\"), \
never with \"This paper\", \"This study\", \"The study\", \"The authors\" or \"In this\".";

const EXAMPLE_1_TITLE: &str = "Spatial transcriptomics maps of cell types in the developing mouse cortex reveal layer-specific programmes";
const EXAMPLE_1_SOURCE: &str = "Abstract\n\nCells in the developing cortex are born in the ventricular zone and migrate outward, so that each layer is built from the inside out over a few days. Where each cell type sits, and which genes it switches on once it arrives, has been hard to see in intact tissue. We profiled 1.2 million cells in 48 sections of mouse cortex from embryonic day 14.5 to postnatal day 56 with an imaging-based spatial transcriptomics method and mapped 132 cell types onto their layers. Excitatory neurons of the upper layers switch on layer-specific transcriptional programmes within a day of arriving, while interneurons keep the programme of their birthplace for a week. Astrocytes follow the neurons they sit beside. The maps, the code and a browser for the data are openly available.\n\nHere we ask when the layer-specific programmes start, and whether they depend on where a cell is or where it was born. We answer with maps made every two days across the period in which the layers form.";
const EXAMPLE_1_SUMMARY: &str = "Upper-layer excitatory neurons of the developing mouse cortex switch on layer-specific transcriptional programmes within a day of arriving, whereas interneurons keep the programme of their birthplace for a week. Imaging-based spatial transcriptomics of 1.2 million cells in 48 sections, from embryonic day 14.5 to postnatal day 56, placed 132 cell types in their layers. Astrocytes took on the programme of the neurons beside them. The maps, code and a data browser are openly available.";
const EXAMPLE_2_TITLE: &str = "Daily text-message reminders and adherence to inhaled corticosteroids in adults with persistent asthma: a randomised trial";
const EXAMPLE_2_SOURCE: &str = "Abstract\n\nAdherence to inhaled corticosteroids is often below half of prescribed doses. We randomly assigned 412 adults with persistent asthma to daily text-message reminders or usual care for 12 months. Adherence, measured by electronic inhaler monitors, was 68% with reminders and 49% with usual care. Severe exacerbations occurred in 11% and 17% of participants, respectively (hazard ratio 0.62, 95% CI 0.38–1.01). The effect on adherence waned after the sixth month.\n\nDiscussion\n\nReminders raised adherence for as long as they were new; after six months participants increasingly ignored them. The trial was not powered for exacerbations.";
const EXAMPLE_2_SUMMARY: &str = "Daily text-message reminders raised adherence to inhaled corticosteroids in adults with persistent asthma from 49% to 68% of prescribed doses over 12 months, measured by electronic inhaler monitors. The trial randomly assigned 412 adults to reminders or usual care. Severe exacerbations were less frequent with reminders (11% vs 17%; hazard ratio 0.62, 95% CI 0.38–1.01), but the trial was not powered for them. The effect on adherence waned after the sixth month, as participants began to ignore the messages.";

impl Variant {
    fn from_env() -> Variant {
        let spec = std::env::var("LUNTA_SUMMARY_VARIANT").unwrap_or_default();
        if spec.trim().is_empty() {
            // the apps' (AiEngine::write_summary): abstract + careful + greedy
            return Variant { name: "default".into(), instructions: prompt::SUMMARY_INSTRUCTIONS.into(), examples: vec![], retry: false,
                temperature: prompt::SUMMARY_TEMPERATURE, abstract_only: true, max_tokens: prompt::SUMMARY_TOKENS, facts: false, check: false };
        }
        let has = |w: &str| spec.split(',').any(|x| x.trim() == w);
        let mut instructions = prompt::SUMMARY_INSTRUCTIONS_V1.to_string();
        if has("positive") {
            let banned = "Start with the substance: never begin with \"This paper\", \"This study\", \"The study\", \"The authors\" or \"In this\".";
            assert!(instructions.contains(banned), "SUMMARY_INSTRUCTIONS_V1 changed: update the positive variant");
            instructions = instructions.replace(banned, POSITIVE_OPENING);
        }
        let mut examples = vec![];
        if has("examples") {
            for (t, src, sum) in [(EXAMPLE_1_TITLE, EXAMPLE_1_SOURCE, EXAMPLE_1_SUMMARY), (EXAMPLE_2_TITLE, EXAMPLE_2_SOURCE, EXAMPLE_2_SUMMARY)] {
                examples.push(ChatTurn { role: "user".into(), text: prompt::summary_prompt(t, src) });
                examples.push(ChatTurn { role: "assistant".into(), text: sum.into() });
            }
        }
        if has("facts") {
            instructions = instructions.replace("No title, no list, no headings, no preamble.", "No title, no headings, no preamble.");
            instructions = format!("{instructions} {FACTS}");
        }
        if has("careful") {
            instructions = format!("{instructions} {CAREFUL}");
        }
        let name = spec.replace(',', "+");
        let temperature = if has("greedy") { 0.0 } else { 0.2 };
        Variant { name, instructions, examples, retry: has("retry"), temperature, abstract_only: has("abstract"),
            max_tokens: if has("facts") { prompt::SUMMARY_TOKENS + 250 } else { prompt::SUMMARY_TOKENS }, facts: has("facts"), check: has("check") }
    }

    /// The excerpts given: all of them, or only the abstract when there is one ("abstract").
    fn source(&self, source: &str) -> String {
        if !self.abstract_only {
            return source.to_string();
        }
        prompt::summary_source(source)
    }
}
