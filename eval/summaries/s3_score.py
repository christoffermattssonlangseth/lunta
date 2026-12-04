"""Scores the summaries of one or more runs against the rules the apps give the model
(core/src/llm/prompt.rs, SUMMARY_INSTRUCTIONS) and against the excerpt it was given. No model
judges anything here: every check is a rule a person can read and recheck.

    python3 eval/summaries/s3_score.py [--split dev|test|all] runs/qwen3-4b.jsonl [runs/other.jsonl …]
    → eval/data/summaries/scores.csv (one row per paper and run) and report.md (per run)

Per summary:
- shown: the apps would show it (prompt::summary_acceptable: not a refusal or a fragment)
- words, sentences: 60–110 words, 3–4 sentences
- opener: begins with "This paper", "This study", "The study", "The authors" or "In this"
- format: a title, list, heading, label or markdown left in the text
- hype: words the prompt rules out (praise, hype) or that small models lean on
- numbers: every number in the summary should be in the excerpt; "ungrounded" lists those that
  aren't (invented, or computed). Numbers written as words aren't checked.
- copied: the share of the summary's 8-word runs found word for word in the excerpt (high: the
  model copies the abstract rather than summarizing)
"""
import argparse, csv, json, re, statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "eval/data/summaries"

OPENERS = ("this paper", "this study", "the study", "the authors", "in this")
HYPE = ["groundbreaking", "ground-breaking", "revolutionary", "unprecedented", "remarkable", "remarkably",
        "paves the way", "paving the way", "sheds light", "shed light", "delve", "delves", "pivotal",
        "cutting-edge", "game-changing", "novel insights", "valuable insights", "crucial insights",
        "innovative", "comprehensive", "highlighting the importance", "underscores", "underscoring"]
# abbreviations that end with a full stop inside a sentence
ABBREV = re.compile(r"\b(e\.g|i\.e|et al|vs|cf|approx|Fig|Figs|Eq|Ref|No|ca|resp|incl|Dr|St|Inc|Ltd|U\.S|U\.K)\.", re.I)
NUM = re.compile(r"(?<![\w.])[-−–]?\d[\d,]*(?:\.\d+)?")


def sentences(text):
    t = ABBREV.sub(lambda m: m.group(0).replace(".", "§"), text)
    t = re.sub(r"(\d)\.(\d)", r"\1§\2", t)
    parts = [p for p in re.split(r"(?<=[.!?])\s+(?=[A-Z0-9(\"“])", t.strip()) if p.strip()]
    return len(parts)


def norm_num(s):
    s = s.replace("−", "-").replace("–", "-").lstrip("-").replace(",", "")
    if "." in s:
        s = s.rstrip("0").rstrip(".")
    return s


# a number naming a figure, table, section or equation isn't a result
REF = re.compile(r"\b(fig|figs|figure|figures|table|tables|section|sections|eq|eqs|equation|supplementary|appendix|chapter)\.?\s*$", re.I)


def numbers(text):
    return [norm_num(m.group(0)) for m in NUM.finditer(text) if not REF.search(text[max(0, m.start() - 16):m.start()])]


def words(text):
    return re.findall(r"[a-z0-9]+", text.lower())


def copied(summary, source, n=8):
    sw, src = words(summary), words(source)
    grams = {tuple(src[i:i + n]) for i in range(len(src) - n + 1)}
    runs = [tuple(sw[i:i + n]) for i in range(len(sw) - n + 1)]
    return sum(g in grams for g in runs) / len(runs) if runs else 0.0


def score(text, source, shown):
    low = text.lower()
    w = len(text.split())
    s = sentences(text) if text else 0
    src_nums = set(numbers(source))
    # numbers in the source text also count when written with a thin space or a comma ("10 000")
    src_flat = re.sub(r"(?<=\d)[\s ,](?=\d{3}\b)", "", source)
    src_nums |= set(numbers(src_flat))
    nums = numbers(text)
    ungrounded = sorted({x for x in nums if x not in src_nums})
    return {
        "shown": int(bool(shown)),
        "words": w,
        "sentences": s,
        "length_ok": int(60 <= w <= 110),
        "sentences_ok": int(3 <= s <= 4),
        "opener": int(low.lstrip("\"“ ").startswith(OPENERS)),
        "format": int(bool(re.search(r"(^|\n)\s*(#|[-*•]\s|\d+[.)]\s)|\*\*|^title:|\n", text, re.I))),
        "hype": ";".join(h for h in HYPE if re.search(r"\b" + re.escape(h) + r"\b", low)),
        "numbers": len(nums),
        "ungrounded": ";".join(ungrounded),
        "copied": round(copied(text, source), 3),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("runs", nargs="+", help="JSON Lines files from summarize-batch (or s2_generate.py)")
    ap.add_argument("--split", default="dev", choices=["dev", "test", "all"])
    a = ap.parse_args()
    sources = {}
    for l in open(DATA / "sources.jsonl"):
        r = json.loads(l)
        sources[r["id"]] = r
    rows = []
    for run in a.runs:
        name = Path(run).stem
        for l in open(run):
            r = json.loads(l)
            src = sources.get(r["id"])
            if not src or (a.split != "all" and src["split"] != a.split):
                continue
            rows.append({"run": name, "id": r["id"], "split": src["split"], "seconds": r.get("seconds"),
                         **score(r.get("text", ""), src["source"], r.get("acceptable")), "text": r.get("text", "")})
    if not rows:
        raise SystemExit("no summaries for that split")
    with open(DATA / "scores.csv", "w", newline="") as f:
        wr = csv.DictWriter(f, fieldnames=list(rows[0].keys()))
        wr.writeheader()
        wr.writerows(rows)

    def pct(xs):
        return f"{100 * sum(xs) / len(xs):.0f} %" if xs else "–"

    out = [f"# Summary scores ({a.split} split)", "",
           "| run | papers | shown | 60–110 words | 3–4 sentences | banned opener | format left | hype | with ungrounded numbers | copied (median) | words (median) | seconds (median) |",
           "|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for name in dict.fromkeys(r["run"] for r in rows):
        rs = [r for r in rows if r["run"] == name]
        secs = [r["seconds"] for r in rs if r["seconds"] is not None]
        out.append("| " + " | ".join([
            name, str(len(rs)), pct([r["shown"] for r in rs]), pct([r["length_ok"] for r in rs]),
            pct([r["sentences_ok"] for r in rs]), pct([r["opener"] for r in rs]), pct([r["format"] for r in rs]),
            pct([bool(r["hype"]) for r in rs]), pct([bool(r["ungrounded"]) for r in rs]),
            f"{statistics.median(r['copied'] for r in rs):.2f}", f"{statistics.median(r['words'] for r in rs):.0f}",
            f"{statistics.median(secs):.1f}" if secs else "–"]) + " |")
    out += ["", "## Summaries with numbers not in the excerpt (check these by hand)", ""]
    for r in rows:
        if r["ungrounded"]:
            out.append(f"- **{r['run']} · {r['id']}** (not in the excerpt: {r['ungrounded'].replace(';', ', ')}): {r['text']}")
    (DATA / "report.md").write_text("\n".join(out) + "\n")
    print("\n".join(out[:4 + len(dict.fromkeys(r['run'] for r in rows))]))
    print(f"→ {DATA / 'scores.csv'}, {DATA / 'report.md'}")


if __name__ == "__main__":
    main()
