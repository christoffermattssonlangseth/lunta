# Summary evaluation

How good are the on-device model's paper summaries (the Summary card), and does a change (a
prompt, a retry, another base model, a fine-tuned model) make them better? A fixed set of papers,
the apps' own code for what the model reads and writes, and rule-based scores.

**Papers:** the 230 open-access PMC papers of the conversion evaluation (`eval/results/corpus.csv`,
CC BY / CC0), as the converters read their PDFs. Split once by a seeded hash of the PMCID into
**dev** (50 papers: try things here) and **test** (180: held out, only to compare finished
candidates, so improvements aren't tuned to the papers they're measured on).

**What the model reads:** `scripts/summary-source.mjs`, the reader's `luntaSummarySource` (the
abstract, the aims at the end of the introduction, the start of the discussion and conclusion,
1900 words at most), on the reading view in `eval/data/out/<system>/<PMCID>/book.epub`.

**What the model writes:** `core/examples/ai.rs summarize-batch`, the apps' `write_summary`
(core/src/llm: the same instructions, prompt, cleaning and acceptance as Windows, Linux and
Android; the Apple apps run the same prompt with MLX).

```sh
python3 eval/summaries/s1_sources.py                       # → eval/data/summaries/sources.jsonl
(cd core && cargo build --release --features llm --example ai)
core/target/release/examples/ai download desktop eval/data/models   # Qwen3 4B (pinned, SHA-256 checked)
core/target/release/examples/ai download phone eval/data/models     # Qwen3 1.7B
mkdir -p eval/data/summaries/runs
core/target/release/examples/ai summarize-batch eval/data/models/Qwen3-4B-Q4_K_M.gguf \
    eval/data/summaries/sources.jsonl eval/data/summaries/runs/qwen3-4b.jsonl
python3 eval/summaries/s3_score.py --split dev eval/data/summaries/runs/*.jsonl
```

**Scores** (`s3_score.py`; no model judges): shown by the apps, 60–110 words, 3–4 sentences, a
banned opener ("This paper…"), a list/heading/markdown left in, hype words, numbers not found in
the excerpt (invented or computed: listed in `report.md` to check by hand), and how much is copied
word for word from the excerpt. These measure the rules and catch invented numbers; they don't
measure whether a summary picks the right findings, which still needs a person reading a sample
side by side.

**Training data:** papers used to fine-tune a model must not come from this corpus (or must leave
the test split out), and target summaries must be ones we may train on (not another provider's
model output; see the fine-tuning notes).

## First results (dev split, 50 papers, 4 Dec 2026)

| run | 3–4 sentences | banned opener | with ungrounded numbers |
|---|---|---|---|
| Qwen3 4B, the apps' prompt (Mac, iPhone, iPad, Windows, Linux) | 100 % | 30 % | 8 % |
| Qwen3 1.7B, the apps' prompt (Android phones) | 84 % | 86 % | 4 % |
| 1.7B, opening asked for (`positive`) | 92 % | 78 % | 2 % |
| 1.7B, two worked examples (`examples`) | 80 % | 66 % | 2 % |
| 1.7B, retry when the opener is banned (`retry`) | 80 % | 82 % | 6 % |
| 1.7B, all three | 82 % | 60 % | 4 % |

All runs: 94–100 % at 60–110 words, no format left, nothing copied from the excerpt beyond a few
8-word runs. The banned openers are nearly all "The study investigated/evaluated/examined…" and
"The paper discusses…". Prompting moves the 1.7B model little; the worked examples aren't copied
(ungrounded numbers don't rise).

Variants: `LUNTA_SUMMARY_VARIANT=positive,examples,retry core/target/release/examples/ai summarize-batch …`
(the variants are in core/examples/ai.rs; the apps' prompt is unchanged).

## Facts checked against the excerpt (dev split, 4 Dec 2026)

`s4_blind.py` puts each paper's excerpt beside its two summaries (Qwen3 4B and 1.7B, the apps'
prompt) in a random order, unlabelled. Codex (OpenAI) checked every claim against the excerpt alone,
not knowing which model wrote which (verdicts in eval/data/summaries/blind/, key.json unblinds them).
A summary is faithful with nothing wrong and nothing unsupported; overstatements are counted apart.

| model | faithful | wrong | unsupported | overstated |
|---|---|---|---|---|
| Qwen3 4B | 26 of 50 | 19 | 8 | 15 |
| Qwen3 1.7B | 26 of 50 | 19 | 6 | 16 |

Both models were faithful on the same 15 papers and not on 13. The errors are mostly about
comparisons: which measure was more sensitive, which way a percentage runs ("43.8 % higher before"
read as "a 43.8 % increase"), which method did what. One reviewer, not yet checked by a person.

## Prompts for accuracy (Qwen3 4B, dev split, 4 Dec 2026)

Variants (core/examples/ai.rs): `careful` (comparisons, directions and numbers as the excerpts state
them), `greedy` (temperature 0), `abstract` (the abstract alone), and agy's `facts` (facts copied out
first, then the summary from them) and `check` (the model checks its draft and may revise it).
Codex checked all five runs blind (blind2/, five summaries per paper in a random order):

| run | faithful | wrong | unsupported | overstated | better / worse than the apps' prompt (papers) |
|---|---|---|---|---|---|
| abstract + careful + greedy | 34 of 50 | 13 | 11 | 7 | 16 / 9 (p = 0.23) |
| facts + greedy | 31 | 13 | 12 | 11 | 11 / 7 |
| facts + greedy + check | 31 | 13 | 12 | 10 | 11 / 7 |
| careful + greedy | 28 | 16 | 10 | 12 | 7 / 6 |
| the apps' prompt | 27 | 17 | 9 | 15 | – |

(p: exact two-sided sign test on the papers where the two differ.) `facts` breaks the format more
(no SUMMARY: in 9 of 50, 3–4 sentences in 78 %); `check` revised 14 summaries without changing the
count. The first and second checks agree on the apps' prompt in 49 of 50 papers, but the same Codex
session made both, so that isn't an independent measure. The best, abstract + careful + greedy
(also the fastest), goes to the 180 test papers next.

## Test split (180 papers, Qwen3 4B, 4 Dec 2026)

Codex, blind (blind3/), the apps' prompt against abstract + careful + greedy:

| run | faithful | wrong | unsupported | overstated |
|---|---|---|---|---|
| the apps' prompt | 135 of 180 (75 %) | 36 | 11 | 44 |
| abstract + careful + greedy | 144 of 180 (80 %) | 39 | 6 | 27 |

Better on 27 papers, worse on 18 (p = 0.23); dev and test together 43 / 27 (p = 0.07). Fewer
overstatements (44 → 27) and fewer unsupported claims, as many wrong ones; about 6 s a summary
instead of 7 (a shorter prompt). Codex was more lenient on this larger set than on the dev split (75 %
faithful against 54 % for the same prompt), so the rates of the three checks don't compare; within a
check the two prompts were judged together, blind, and do.

## Adopted in the apps in 1.4.4

Every app's Summary card is now abstract + careful + greedy, word for word as measured here
(`LUNTA_SUMMARY_VARIANT=abstract,careful,greedy` in core/examples/ai.rs):

- **Source:** the abstract part of `luntaSummarySource`'s text alone (`prompt::summary_source`,
  `SummaryWriter.source`); a paper without an abstract still gets the whole source.
- **Instructions:** the 1.4.3 instructions with the careful wording after them
  (`SUMMARY_INSTRUCTIONS` in core/src/llm/prompt.rs, `SummaryWriter.instructions`; the old ones are
  `SUMMARY_INSTRUCTIONS_V1`). `apple/summary-tests/summary-prompt.test.js` checks the two are the same words.
- **Temperature 0:** greedy in llama.cpp (Windows, Linux, Android), `GenerationOptions(temperature: 0)`
  in the Apple apps (Apple's on-device model and the open model through MLX).
- **Key:** a saved summary is kept under the SHA-256 of `summary-v2` and the abstract part
  (`SUMMARY_VERSION`, `SummaryWriter.version`), so summaries made with the old prompt are made again
  when the paper is next opened. Summaries written by an AI agent into the paper (lunta-mcp
  `write_summary`, a "paper" explanation) are kept apart from summary.json and are never touched.
- **Note** under the card: "Made on device by … from the abstract. It can be wrong: check it against
  the paper." (without "from the abstract" when there was none).

With no `LUNTA_SUMMARY_VARIANT`, `summarize-batch` now runs the apps' new prompt; any variant list
starts from the 1.4.3 prompt as before (`v1` alone is that prompt), so the runs above can be repeated.
Apple's on-device model was not part of these runs: its summaries use the same prompt, untested here.
