#!/usr/bin/env python3
"""Points the website's download buttons at the latest release's files (run by .github/workflows/pages.yml).

    site-release-links.py <site dir> <release.json>

<release.json> is GitHub's latest release (`gh api repos/OWNER/REPO/releases/latest`). In the site's HTML, a
link with data-asset="Mac-AppleSilicon.zip" gets the address of the release's Lunta-<version>-Mac-AppleSilicon.zip;
a file the release doesn't have yet (the Mac app is attached after the rest) keeps the link it has (the release
page). <span data-lunta-version></span> gets the version, and an element marked data-lunta-version-note is shown.
So visitors' browsers ask nothing of GitHub's API: the links are written when the site is published."""
import json
import pathlib
import re
import sys

site, release = pathlib.Path(sys.argv[1]), json.loads(pathlib.Path(sys.argv[2]).read_text())
version = release["tag_name"].lstrip("v")
urls = {a["name"]: a["browser_download_url"] for a in release.get("assets", [])}

def link(m):
    tag = m.group(0)
    asset = re.search(r'\bdata-asset="([^"]+)"', tag).group(1)
    url = urls.get(f"Lunta-{version}-{asset}")
    if not url:
        print(f"  {asset}: not in {version} yet, left as it was")
        return tag
    return re.sub(r'\bhref="[^"]*"', f'href="{url}"', tag, count=1)

for page in sorted(site.glob("*.html")):
    s = page.read_text()
    t = re.sub(r'<a\b[^>]*\bdata-asset="[^"]+"[^>]*>', link, s)
    t = t.replace("<span data-lunta-version></span>", f"<span data-lunta-version>{version}</span>")
    t = re.sub(r'(data-lunta-version-note)\s+hidden', r"\1", t)
    if t != s:
        page.write_text(t)
        print(f"{page.name}: download links for {version}")
