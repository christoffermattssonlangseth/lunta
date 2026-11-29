#!/usr/bin/env python3
"""scripts/ui-check.sh's second half: the attachments `xcresulttool export attachments` wrote for
each configuration (<out>/<config>.attachments, with its manifest.json) become
<out>/<config>/<screen>.png and <screen>.findings.json, and <out>/report.md lists the layout
checks' failures and warnings (LayoutChecker.swift) by configuration and screen.

    python3 -I scripts/ui-check-report.py <out> <config>...
"""
import json
import re
import shutil
import sys
from collections import defaultdict
from pathlib import Path


def export(out: Path, config: str):
    src = out / f"{config}.attachments"
    manifest = src / "manifest.json"
    if not manifest.exists():
        return
    dest = out / config
    dest.mkdir(exist_ok=True)
    for test in json.loads(manifest.read_text()):
        for a in test.get("attachments", []):
            human = a.get("suggestedHumanReadableName", "")
            m = re.match(rf"{re.escape(config)}__(.+?)(?:_\d+_[0-9A-F-]{{36}})?\.(\w+)$", human)
            if not m:
                continue
            screen, ext = m.group(1), m.group(2)
            if ext == "findings" or screen.endswith(".findings"):   # (a JSON attachment's name may keep no extension)
                name = screen.removesuffix(".findings") + ".findings.json"
            else:
                name = screen + "." + ext
            shutil.copyfile(src / a["exportedFileName"], dest / name)
    shutil.rmtree(src)


def main():
    out = Path(sys.argv[1])
    configs = sys.argv[2:]
    lines = ["# UI check report", "",
             "Made by `scripts/ui-check.sh`: each screen of the iPhone/iPad app on the fixture library, with the layout checks "
             "of `apple/iOSUITests/LayoutChecker.swift`. **Failures**: on-screen elements cut off at the window's left or right edge. "
             "**Warnings**: overflow inside the reading view or horizontal scrollers, likely truncated text, overlapping tappable "
             "elements, iPhone targets under 44 × 44 pt.", ""]
    summary = []
    detail = []
    for c in configs:
        export(out, c)
        d = out / c
        if not d.is_dir():
            continue
        shots = sorted(p.stem for p in d.glob("*.png"))
        findings = []
        for f in sorted(d.glob("*.findings.json")):
            findings += json.loads(f.read_text())
        fails = [f for f in findings if f["severity"] == "failure"]
        warns = [f for f in findings if f["severity"] != "failure"]
        kinds = defaultdict(int)
        for w in warns:
            kinds[w["kind"]] += 1
        summary.append(f"| {c} | {len(shots)} | {len(fails)} | " + ", ".join(f"{k} {n}" for k, n in sorted(kinds.items())) + f" | [sheet](contact-{c}.png) |")
        detail.append(f"## {c}")
        detail.append("")
        if not findings:
            detail.append("No findings.")
        by_screen = defaultdict(list)
        for f in findings:
            by_screen[f["screen"]].append(f)
        for screen in sorted(by_screen):
            detail.append(f"### {screen} ([png]({c}/{screen}.png))")
            # the same warning on many elements: once, with a count
            seen = defaultdict(int)
            order = []
            for f in sorted(by_screen[screen], key=lambda f: (f["severity"] != "failure", f["kind"])):
                key = (f["severity"], f["kind"], f["element"], f["detail"])
                if key not in seen:
                    order.append(key)
                seen[key] += 1
            for sev, kind, element, det in order:
                mark = "**FAIL**" if sev == "failure" else "warn"
                n = f" (×{seen[(sev, kind, element, det)]})" if seen[(sev, kind, element, det)] > 1 else ""
                detail.append(f"- {mark} {kind}: {element}: {det}{n}")
            detail.append("")
        detail.append("")
    lines += ["| configuration | screens | failures | warnings | contact sheet |", "|---|---|---|---|---|"] + summary + [""] + detail
    (out / "report.md").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
