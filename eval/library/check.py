#!/usr/bin/env python3
"""Library check: how messy are the reading views of the papers in a Lunta library?

Scores each reading view (book.epub) with simple detectors of conversion mistakes, and lists the
worst ones with the reasons, so they can be looked at (and fixed, with a test) before a reader runs
into them. Nothing leaves the computer; the results (titles of the library's papers) stay in
eval/library/out/, which git ignores.

  python3 eval/library/check.py                      # the stored reading views (what the reader sees)
  python3 eval/library/check.py convert --p2e PATH --label new    # convert every PDF again (offline)
  python3 eval/library/check.py score --epubs out/conv-new --label new
  python3 eval/library/check.py compare out/stored.csv out/new.csv  # what a converter change made worse

Detectors (each gives a count; the score weighs them):
  punct_only     paragraphs that are only punctuation (", " left where an icon or a superscript sat)
  author_repeat  front-matter lines that are only the paper's authors (the title page lists them)
  date_mixed     "Received/Accepted/Published" lines between two author lines (a side column read across)
  cut_sentence   a paragraph that stops mid-sentence and the next starts in lower case (a split paragraph)
  hyphen_break   "measur- ing": a word broken at the line's end and not joined
  repeated_line  the same short line three or more times (running heads, journal names, page furniture)
  short_paras    share of body paragraphs under 40 characters (text broken into fragments)
  coverage       words in the reading view / words in the PDF's text (pdftotext): low = text lost
  no_headings    no section headings in a reading view of more than 3,000 words
"""
from __future__ import annotations
import argparse
import csv
import html
import os
import re
import subprocess
import sys
import zipfile
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "out"
LIBRARY = Path.home() / "Library/Mobile Documents/iCloud~com~cmlangseth~margins/Documents/Library"

WEIGHTS = {
    "punct_only": 3, "author_repeat": 2, "date_mixed": 6, "cut_sentence": 1.5, "hyphen_break": 0.5,
    "repeated_line": 1, "short_paras": 20, "low_coverage": 25, "no_headings": 8,
}

BLOCK = re.compile(r"<(p|h[1-6]|li|figcaption|td)\b([^>]*)>(.*?)</\1>", re.S | re.I)
TAG = re.compile(r"<[^>]+>")
DATE = re.compile(r"^(received|accepted|revised|published( online)?|available online)\b", re.I)


def text_of(fragment: str) -> str:
    return re.sub(r"\s+", " ", html.unescape(TAG.sub("", fragment))).strip()


def read_epub(path: Path):
    """(title, authors, source, blocks): blocks are (kind, text, in_front) in reading order."""
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        opf = next((n for n in names if n.endswith(".opf")), None)
        opf_text = z.read(opf).decode("utf-8", "replace") if opf else ""
        title = text_of((re.search(r"<dc:title[^>]*>(.*?)</dc:title>", opf_text, re.S) or [None, ""])[1])
        authors = [text_of(a) for a in re.findall(r"<dc:creator[^>]*>(.*?)</dc:creator>", opf_text, re.S)]
        # the spine's order
        ids = dict(re.findall(r'<item id="([^"]+)" href="([^"]+)"', opf_text))
        order = [ids[i] for i in re.findall(r'<itemref idref="([^"]+)"', opf_text) if i in ids]
        base = str(Path(opf).parent) if opf else ""
        files = [f"{base}/{h}" if base and base != "." else h for h in order] or sorted(n for n in names if n.endswith(".xhtml"))
        blocks, all_text = [], []
        for f in files:
            if f not in names or not f.endswith((".xhtml", ".html")) or f.endswith("nav.xhtml"):
                continue
            x = z.read(f).decode("utf-8", "replace")
            all_text.append(x)
            # the front matter box (title page): its paragraphs
            front = ""
            m = re.search(r'<div class="frontmatter">(.*?)</div>', x, re.S)
            if m:
                front = m.group(1)
                for b in BLOCK.finditer(front):
                    t = text_of(b.group(3))
                    if t:
                        blocks.append(("front", t, True))
                x = x.replace(m.group(0), "")
            for b in BLOCK.finditer(x):
                kind = "h" if b.group(1).lower().startswith("h") else b.group(1).lower()
                cls = b.group(2)
                if 'class="authors"' in cls or 'class="journal"' in cls or 'class="doi"' in cls or 'class="license"' in cls:
                    continue
                t = text_of(b.group(3))
                if t:
                    blocks.append((kind, t, False))
        joined = "".join(all_text)
        pdf = "Converted from the PDF" in joined or any(re.search(r"/p\d+-(figure|table|eq|img)", n) for n in names)
        return title, authors, "pdf" if pdf else "xml/web", blocks


def fold(s: str) -> str:
    import unicodedata
    s = unicodedata.normalize("NFD", s)
    s = "".join(c for c in s if not unicodedata.combining(c)).lower()
    return " ".join(re.sub(r"[^\w ]|\d|_", " ", s).split())


def author_piece(t: str, known: set) -> bool:
    cleaned = re.sub(r"[\d*∗†‡§¶#✉]+", " ", t)
    cleaned = re.sub(r"\s(&|and)\s", ",", cleaned)
    pieces = [p.strip(" \t.,;:") for p in cleaned.split(",")]
    pieces = [p for p in pieces if p]
    return bool(pieces) and bool(known) and all(fold(p) in known for p in pieces)


def pdf_words(paper_dir: Path) -> int | None:
    pdf = paper_dir / "paper.pdf"
    if not pdf.exists():
        return None
    cache = OUT / "pdftext" / f"{paper_dir.name}.words"
    if cache.exists():
        return int(cache.read_text() or 0)
    try:
        t = subprocess.run(["pdftotext", "-enc", "UTF-8", str(pdf), "-"], capture_output=True, timeout=60).stdout.decode("utf-8", "replace")
    except Exception:
        return None
    n = len(re.findall(r"[A-Za-z]{2,}", t))
    cache.parent.mkdir(parents=True, exist_ok=True)
    cache.write_text(str(n))
    return n


def score(epub: Path, paper_dir: Path | None):
    try:
        title, authors, source, blocks = read_epub(epub)
    except Exception as e:
        return {"id": epub.parent.name if epub.name == "book.epub" else epub.stem, "title": "", "source": "?", "score": 100, "reasons": f"unreadable: {e}"}
    known = {fold(a) for a in authors if fold(a)}
    c = dict.fromkeys(WEIGHTS, 0)
    texts = [t for _, t, _ in blocks]
    body = [(k, t) for k, t, f in blocks if not f]
    # punctuation-only paragraphs
    # (table cells are left out here and below: "." or "–" for no value, the same value down a column)
    c["punct_only"] = sum(1 for k, t, _ in blocks if k not in ("h", "td") and not re.search(r"\w", t))
    # front matter: author lines; a date line between author lines
    front = [t for _, t, f in blocks if f]
    flags = [author_piece(t, known) for t in front]
    c["author_repeat"] = sum(flags)
    c["date_mixed"] = sum(1 for i, t in enumerate(front) if DATE.match(t) and any(flags[:i]) and any(flags[i + 1:]))
    # split paragraphs: one stops mid-sentence and the next starts in lower case
    paras = [t for k, t in body if k == "p"]
    for a, b in zip(paras, paras[1:]):
        if len(a) > 40 and not re.search(r"[.!?:;)\]\"”’…]\s*(\[\d[^\]]*\])?$", a) and re.match(r"^[a-z]", b):
            c["cut_sentence"] += 1
    # (not "age- and sex-matched": a hyphen kept for a word after "and", "or", "to", "nor")
    c["hyphen_break"] = sum(len(re.findall(r"\b[a-z]{2,}- (?!(?:and|or|to|nor|as well as|versus|vs)\b)[a-z]{2,}\b", t)) for t in paras)
    # the same short line three or more times
    counts = {}
    for k, t, _ in blocks:
        if k != "td" and 3 <= len(t) <= 60:
            counts[t] = counts.get(t, 0) + 1
    c["repeated_line"] = sum(n for n in counts.values() if n >= 3)
    # fragments
    long_enough = [t for t in paras if not re.match(r"^(fig(ure)?|table|eq)\b", t, re.I)]
    c["short_paras"] = round(sum(1 for t in long_enough if len(t) < 40) / max(1, len(long_enough)), 3)
    words = sum(len(re.findall(r"[A-Za-z]{2,}", t)) for t in texts)
    c["no_headings"] = int(words > 3000 and not any(k == "h" for k, _ in body))
    pw = pdf_words(paper_dir) if paper_dir else None
    cov = round(words / pw, 3) if pw and pw > 500 else None
    # the PDF's text includes references, headers and figure text: below 0.55 something is lost
    c["low_coverage"] = round(max(0.0, 0.55 - cov), 3) if cov is not None and source == "pdf" else 0
    s = sum(WEIGHTS[k] * v for k, v in c.items())
    reasons = ", ".join(f"{k} {v}" for k, v in c.items() if v)
    return {"id": paper_dir.name if paper_dir else epub.stem, "title": title, "source": source, "words": words,
            "pdf_words": pw or "", "coverage": cov if cov is not None else "", "score": round(s, 2), "reasons": reasons, **c}


def _job(args):
    epub, paper_dir = args
    return score(Path(epub), Path(paper_dir) if paper_dir else None)


def run_score(pairs, label):
    OUT.mkdir(exist_ok=True)
    with ProcessPoolExecutor(max_workers=os.cpu_count() or 4) as ex:
        rows = list(ex.map(_job, [(str(e), str(d) if d else "") for e, d in pairs], chunksize=8))
    rows.sort(key=lambda r: -r["score"])
    fields = ["id", "title", "source", "score", "reasons", "words", "pdf_words", "coverage", *WEIGHTS]
    with open(OUT / f"{label}.csv", "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=fields, extrasaction="ignore")
        w.writeheader()
        w.writerows(rows)
    report(rows, label)
    return rows


def report(rows, label, top=20):
    n = len(rows)
    flagged = [r for r in rows if r["score"] >= 10]
    by = lambda k: sum(1 for r in rows if r.get(k))
    lines = [f"# Library check: {label}", "",
             f"{n} reading views; {len(flagged)} with a score of 10 or more "
             f"({sum(1 for r in flagged if r['source'] == 'pdf')} converted from the PDF).", "",
             "Papers with each problem: " + ", ".join(f"{k} {by(k)}" for k in WEIGHTS), "",
             f"## The {top} worst", "", "| score | source | paper | why |", "|---:|---|---|---|"]
    for r in rows[:top]:
        t = (r["title"] or r["id"])[:90].replace("|", "/")
        lines.append(f"| {r['score']} | {r['source']} | [{t}](lunta://open?id={r['id']}) | {r['reasons']} |")
    (OUT / f"{label}.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines[:5]))
    print(f"report: {OUT / (label + '.md')}")


def stored_pairs(library: Path):
    for d in sorted((library / "papers").iterdir()):
        e = d / "book.epub"
        # (a file iCloud hasn't downloaded to this computer has no blocks: skipped, counted)
        if e.exists() and e.stat().st_blocks > 0:
            yield e, d


def convert(p2e: str, label: str, library: Path, jobs: int):
    dest = OUT / f"conv-{label}"
    dest.mkdir(parents=True, exist_ok=True)
    todo = [d for d in sorted((library / "papers").iterdir()) if (d / "paper.pdf").exists() and not (dest / f"{d.name}.epub").exists()]
    print(f"converting {len(todo)} PDFs with {p2e} ({jobs} at a time)…", flush=True)

    def one(d):
        tmp = dest / f".{d.name}"
        tmp.mkdir(exist_ok=True)
        try:
            subprocess.run([p2e, "--offline", str(d / "paper.pdf"), str(tmp)], capture_output=True, timeout=600)
            made = next(tmp.glob("*.epub"), None)
            if made:
                made.rename(dest / f"{d.name}.epub")
            return made is not None
        except subprocess.TimeoutExpired:
            return False
        finally:
            for f in tmp.glob("*"):
                f.unlink()
            tmp.rmdir()

    from concurrent.futures import ThreadPoolExecutor
    ok = 0
    with ThreadPoolExecutor(max_workers=jobs) as ex:
        for i, r in enumerate(ex.map(one, todo), 1):
            ok += r
            if i % 50 == 0:
                print(f"  {i}/{len(todo)}", flush=True)
    print(f"converted {ok} of {len(todo)}")


def compare(a_csv: str, b_csv: str):
    a = {r["id"]: r for r in csv.DictReader(open(a_csv))}
    b = {r["id"]: r for r in csv.DictReader(open(b_csv))}
    both = [i for i in a if i in b]
    worse = sorted(((float(b[i]["score"]) - float(a[i]["score"]), i) for i in both), reverse=True)
    print(f"{len(both)} papers in both; worse in {sum(1 for d, _ in worse if d > 2)}, better in {sum(1 for d, _ in worse if d < -2)}")
    print("\nMost worse:")
    for d, i in worse[:15]:
        if d <= 2:
            break
        print(f"  +{d:.1f}  {b[i]['title'][:70]}  [{a[i]['reasons']}] → [{b[i]['reasons']}]")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--library", type=Path, default=LIBRARY)
    sub = ap.add_subparsers(dest="cmd")
    c = sub.add_parser("convert")
    c.add_argument("--p2e", required=True)
    c.add_argument("--label", required=True)
    c.add_argument("--jobs", type=int, default=max(2, (os.cpu_count() or 4) - 2))
    s = sub.add_parser("score")
    s.add_argument("--epubs", type=Path, required=True)
    s.add_argument("--label", required=True)
    m = sub.add_parser("compare")
    m.add_argument("a")
    m.add_argument("b")
    a = ap.parse_args()
    if a.cmd == "convert":
        convert(a.p2e, a.label, a.library, a.jobs)
    elif a.cmd == "score":
        pairs = [(e, a.library / "papers" / e.stem) for e in sorted(a.epubs.glob("*.epub"))]
        run_score(pairs, a.label)
    elif a.cmd == "compare":
        compare(a.a, a.b)
    else:
        pairs = list(stored_pairs(a.library))
        missing = sum(1 for d in (a.library / "papers").iterdir() if (d / "book.epub").exists()) - len(pairs)
        if missing:
            print(f"({missing} reading views are not downloaded from iCloud to this computer: left out)")
        run_score(pairs, "stored")


if __name__ == "__main__":
    sys.exit(main())
