#!/usr/bin/env python3
"""Fetch the open-access papers of claims.json for the Challenge benchmark, and check its quotes.

    python3 fetch.py            # download what is missing into data/, then check
    python3 fetch.py --check    # only check the quotes against data/

Each paper (by PMCID, from the claims' passages and the 'papers' list) is fetched once from
Europe PMC's open-access full text (JATS XML), about a second apart, and written to
data/<PMCID>.json as {key, title, authors, year, abstract_text, text, license}: the body as
Lunta's fulltext.txt has it, a heading or a paragraph per line, figure and table captions as
their own lines, no reference list. Papers whose licence is not CC BY or CC0 are not kept.
data/ is git-ignored: the papers' text is never committed.
"""

import json
import re
import sys
import time
import urllib.error
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

HERE = Path(__file__).resolve().parent
DATA = HERE / "data"
API = "https://www.ebi.ac.uk/europepmc/webservices/rest/{}/fullTextXML"
XLINK = "{http://www.w3.org/1999/xlink}href"


def words(el):
    return " ".join("".join(el.itertext()).split()) if el is not None else ""


def local(tag):
    return tag.rsplit("}", 1)[-1]


def licence(root):
    for lic in root.iter():
        if local(lic.tag) in ("license", "license_ref"):
            href = lic.get(XLINK) or (lic.text or "")
            if href.strip():
                return href.strip()
            text = words(lic)
            if text:
                return text
    return ""


def is_open(lic):
    l = lic.lower()
    return bool("creativecommons.org/licenses/by" in l or "publicdomain/zero" in l or re.search(r"\bcc[ -]?by\b", l) or re.search(r"\bcc0\b", l))


def body_lines(el, out):
    for child in el:
        tag = local(child.tag)
        if tag in ("ref-list", "table", "table-wrap-foot", "graphic", "media", "supplementary-material"):
            continue
        if tag == "title":
            t = words(child)
            if t:
                out.append(t)
        elif tag == "p":
            # a paragraph's own text, without the figures and tables inside it
            nested = [c for c in child if local(c.tag) in ("fig", "table-wrap", "disp-formula")]
            for c in nested:
                child.remove(c)
            t = words(child)
            if t:
                out.append(t)
            for c in nested:
                body_lines_one(c, out)
        elif tag in ("fig", "table-wrap"):
            body_lines_one(child, out)
        else:
            body_lines(child, out)


def body_lines_one(el, out):
    """A figure's or table's caption: its label and caption on one line."""
    if local(el.tag) not in ("fig", "table-wrap"):
        return
    label = words(el.find("./label"))
    if label and not label.endswith((".", ":")):
        label += "."  # "Figure 1." as fulltext.txt's captions start
    cap = el.find("./caption")
    text = " ".join(x for x in (label, words(cap)) if x)
    if text:
        out.append(text)


def convert(key, xml):
    root = ET.fromstring(xml)
    front = root.find(".//front")
    title = words(root.find(".//article-meta/title-group/article-title"))
    authors = []
    for c in root.findall(".//article-meta/contrib-group/contrib[@contrib-type='author']"):
        given, sur = words(c.find("./name/given-names")), words(c.find("./name/surname"))
        if sur:
            authors.append(f"{given} {sur}".strip())
    year = words(root.find(".//article-meta/pub-date/year"))
    abstract = "\n".join(words(p) for p in root.findall(".//article-meta/abstract//p") if words(p))
    lines = []
    body = root.find(".//body")
    if body is not None:
        body_lines(body, lines)
    return {"key": key, "title": title, "authors": authors, "year": year, "abstract_text": abstract,
            "text": "\n".join(lines) + "\n", "license": licence(front if front is not None else root)}


def keys(bench):
    out = [p["key"] for p in bench.get("papers", [])]
    for c in bench.get("claims", []):
        for kind in ("supporting", "contrary", "qualifying"):
            out += [g["paper"] for g in c.get(kind, [])]
        out += c.get("exclude", [])
    return sorted(set(k.strip() for k in out if k.strip()))


def norm(s):
    s = re.sub("[\u2010\u2011\u2212\u2013]", "-", s)
    return " ".join(s.lower().split())


def check(bench):
    bad = 0
    texts = {}
    for f in DATA.glob("PMC*.json"):
        d = json.loads(f.read_text())
        texts[d["key"]] = norm(d["abstract_text"] + "\n" + d["text"])
    for c in bench.get("claims", []):
        for kind in ("supporting", "contrary", "qualifying"):
            for g in c.get(kind, []):
                if norm(g["quote"]) not in texts.get(g["paper"], ""):
                    bad += 1
                    print(f"{c['id']} {kind}: not in {g['paper']}: {g['quote']}")
    n = len(bench.get("claims", []))
    print(f"{n} claims, {len(texts)} papers in data/, {bad} quotes not found")
    return bad == 0


def main():
    bench = json.loads((HERE / "claims.json").read_text())
    if "--check" not in sys.argv:
        DATA.mkdir(exist_ok=True)
        for key in keys(bench):
            out = DATA / f"{key}.json"
            if out.exists():
                continue
            req = urllib.request.Request(API.format(key), headers={"User-Agent": "lunta-eval (benchmark fixtures)"})
            try:
                xml = urllib.request.urlopen(req, timeout=60).read()
            except urllib.error.URLError as e:
                print(f"{key}: not fetched ({e})")
                continue
            d = convert(key, xml)
            if not is_open(d["license"]):
                print(f"{key}: licence is not CC BY or CC0 ({d['license'] or 'none given'}): left out")
                continue
            out.write_text(json.dumps(d, ensure_ascii=False, indent=1))
            print(f"{key}: {d['title'][:70]}")
            time.sleep(1)
    sys.exit(0 if check(bench) else 1)


if __name__ == "__main__":
    main()
