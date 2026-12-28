"""Papers for measuring cited_references (core/src/evidence/trace_eval.rs), from PubMed Central's
open-access subset on AWS (public, no account), into eval/data/corpus/<PMCID>/ — the layout of the
conversion evaluation, whose corpus (scripts/s01_sample.py) can be used as it is.

    python3 eval/trace/fetch.py                 # the papers of eval/trace/cases.json
    python3 eval/trace/fetch.py PMC123 PMC456   # these papers
    python3 eval/trace/fetch.py --text          # only article.txt (pdftotext) for the corpus's PDFs

Each folder gets article.xml (JATS), article.pdf and, when poppler's pdftotext is installed,
article.txt (the PDF's text: the PDF-derived stratum). Then:

    cd core && cargo test --lib trace_eval -- --ignored --nocapture
"""
import json
import re
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
CORPUS = HERE.parent / "data" / "corpus"
BUCKET = "https://pmc-oa-opendata.s3.amazonaws.com"
UA = "lunta-trace-eval/0.1 (reproducible research evaluation; +https://registry.opendata.aws/ncbi-pmc)"


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read()


def latest_key(pmcid):
    """The newest version's folder in the bucket ("PMC123.2")."""
    listing = get(f"{BUCKET}/?list-type=2&prefix={pmcid}.").decode()
    keys = sorted(set(re.findall(rf"<Key>({pmcid}\.\d+)/", listing)), key=lambda k: int(k.split(".")[1]))
    return keys[-1] if keys else None


def pdftotext(d):
    pdf, txt = d / "article.pdf", d / "article.txt"
    if pdf.exists() and not txt.exists() and shutil.which("pdftotext"):
        subprocess.run(["pdftotext", "-enc", "UTF-8", str(pdf), str(txt)], check=False)


def fetch(pmcid):
    d = CORPUS / pmcid
    d.mkdir(parents=True, exist_ok=True)
    if not (d / "article.xml").exists() or not (d / "article.pdf").exists():
        key = latest_key(pmcid)
        if not key:
            print(f"{pmcid}: not in the open-access subset", file=sys.stderr)
            return
        for ext in ("xml", "pdf"):
            out = d / f"article.{ext}"
            if out.exists():
                continue
            try:
                out.write_bytes(get(f"{BUCKET}/{key}/{key}.{ext}"))
            except Exception as e:  # no PDF for some articles
                print(f"{pmcid}: no {ext} ({e})", file=sys.stderr)
    pdftotext(d)
    print(pmcid)


def main():
    args = sys.argv[1:]
    if args == ["--text"]:
        for d in sorted(CORPUS.iterdir()):
            pdftotext(d)
        return
    ids = args
    if not ids:
        cases = json.loads((HERE / "cases.json").read_text())
        ids = sorted({c["paper"] for c in cases} | {h["paper"] for c in cases for h in c.get("hops", [])})
    for i in ids:
        fetch(i)


if __name__ == "__main__":
    main()
