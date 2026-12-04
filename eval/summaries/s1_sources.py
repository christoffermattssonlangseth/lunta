"""The summary evaluation's inputs: for each paper of the corpus (eval/data/corpus, 230 open-access
PMC papers), what the apps give the model to summarize (scripts/summary-source.mjs on the reading
view a converter made of its PDF, eval/data/out/<system>/<PMCID>/book.epub) and its title (from
the JATS XML). Papers are split once, by a seeded hash of the PMCID, into "dev" (50, for trying
prompts) and "test" (the rest, held out: looked at only to compare finished candidates).

    python3 eval/summaries/s1_sources.py [--system rust] [--words 1900]
    → eval/data/summaries/sources.jsonl
"""
import argparse, hashlib, json, re, subprocess, sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CORPUS = ROOT / "eval/data/corpus"
OUT = ROOT / "eval/data/summaries"
SEED = "lunta-summaries-2026-12-04"
DEV = 50


def title_of(xml: Path) -> str:
    try:
        root = ET.parse(xml).getroot()
    except ET.ParseError:
        return ""
    t = root.find(".//article-meta/title-group/article-title")
    return re.sub(r"\s+", " ", "".join(t.itertext())).strip() if t is not None else ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--system", default="rust", help="the converter whose reading view is used (eval/data/out/<system>)")
    ap.add_argument("--words", default="1900")
    a = ap.parse_args()
    # the papers of the evaluation (results/corpus.csv), not every folder the sampling downloaded
    ids = sorted(l.split(",")[0] for l in (ROOT / "eval/results/corpus.csv").read_text().splitlines()[1:] if l)
    OUT.mkdir(parents=True, exist_ok=True)
    rows, missing = [], 0
    for i in ids:
            epub = ROOT / "eval/data/out" / a.system / i / "book.epub"
            if not epub.exists():
                print(f"{i}: no reading view from {a.system}", file=sys.stderr)
                missing += 1
                continue
            r = subprocess.run(["node", str(ROOT / "scripts/summary-source.mjs"), str(epub), a.words],
                               capture_output=True, text=True)
            source = r.stdout.strip()
            if r.returncode != 0 or not source:
                print(f"{i}: no source ({r.stderr.strip()[:200]})", file=sys.stderr)
                missing += 1
                continue
            rows.append({"id": i, "system": a.system, "title": title_of(CORPUS / i / "article.xml"), "source": source})
    # the split: a seeded hash of the PMCID orders the papers with a source; the first DEV are dev
    order = sorted((r["id"] for r in rows), key=lambda i: hashlib.sha256((SEED + i).encode()).hexdigest())
    split = {i: ("dev" if k < DEV else "test") for k, i in enumerate(order)}
    with open(OUT / "sources.jsonl", "w") as f:
        for r in rows:
            f.write(json.dumps({"id": r["id"], "split": split[r["id"]], **{k: v for k, v in r.items() if k != "id"}}) + "\n")
    print(f"{len(rows)} papers ({DEV} dev, {len(rows) - DEV} test), {missing} without a source → {OUT / 'sources.jsonl'}")


if __name__ == "__main__":
    main()
