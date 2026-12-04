"""Blind files for checking the summaries' facts against their excerpts by hand or with a
reviewing model: each paper's excerpt and its summaries from the given runs, in a seeded random
order and labelled A, B, … (the key in eval/data/summaries/blind/key.json), split in parts.

    python3 eval/summaries/s4_blind.py --parts 2 runs/qwen3-4b.jsonl runs/qwen3-1.7b.jsonl
    → eval/data/summaries/blind/part-1.md …, key.json
"""
import argparse, json, random
from pathlib import Path

DATA = Path(__file__).resolve().parents[2] / "eval/data/summaries"

ap = argparse.ArgumentParser()
ap.add_argument("runs", nargs="+")
ap.add_argument("--parts", type=int, default=2)
ap.add_argument("--split", default="dev")
ap.add_argument("--name", default="blind", help="folder under eval/data/summaries")
a = ap.parse_args()
src = {json.loads(l)["id"]: json.loads(l) for l in open(DATA / "sources.jsonl")}
runs = {Path(r).stem: {json.loads(l)["id"]: json.loads(l)["text"] for l in open(r)} for r in a.runs}
ids = [i for i in src if src[i]["split"] == a.split and all(i in r for r in runs.values())]
rng = random.Random(f"lunta-{a.name}-2026-12-04")
out = DATA / a.name
out.mkdir(exist_ok=True)
key, parts = {}, [[] for _ in range(a.parts)]
for n, i in enumerate(ids):
    names = list(runs)
    rng.shuffle(names)
    key[i] = {chr(65 + k): name for k, name in enumerate(names)}
    block = [f"## Paper {i}", "", f"Title: {src[i]['title']}", "", "### Excerpt", "", src[i]["source"], ""]
    for k, name in enumerate(names):
        block += [f"### Summary {chr(65 + k)}", "", runs[name][i], ""]
    parts[n % a.parts].append("\n".join(block))
for k, p in enumerate(parts, 1):
    (out / f"part-{k}.md").write_text("\n\n".join(p))
(out / "key.json").write_text(json.dumps(key, indent=1))
print(f"{len(ids)} papers in {a.parts} parts → {out}")
