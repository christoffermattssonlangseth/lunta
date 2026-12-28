#!/usr/bin/env python3
"""Writes the UI tests' reading view: Fixture/reading.epub (as the converters lay one out: title
page, chapters, numeric and author-year citations linked to the reference list, figures, a wide
table, a long URL and a long chemical name, an abbreviation defined in brackets, APA-style test statistics) and Fixture/reading.txt (its plain text, for search).

    python3 -I apple/iOSUITests/make-fixture-epub.py

Deterministic (fixed dates in the zip), so the committed files only change when this does.
"""
import re
import struct
import sys
import zipfile
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent / "Fixture"

TITLE = "Spatial transcriptomics maps of cell types in the developing mouse cortex reveal layer-specific programmes"
AUTHORS = ["Maja Lindqvist", "Jorge Ramírez Ortega", "Aiko Tanaka", "Oluwaseun Adeyemi", "Christine M. Hollander"]
JOURNAL = "bioRxiv"
DATE = "2026-03-14"
DOI = "10.1101/2026.03.14.123456"

LONG_URL = "https://example.org/datasets/spatial-transcriptomics/developing-mouse-cortex/E14.5-P56/merfish-xenium-visium-hd/cell-by-gene-matrices/v3/README.md"
CHEMICAL = "(2S,3R,4S,5S,6R)-2-[(2R,3S,4R,5R,6S)-4,5-dihydroxy-2-(hydroxymethyl)-6-[[(1R,5R,6R,7S,9S,11R,18S,19S)-5,7,9-trihydroxy-1,11-dimethyl-18-oxo-tetracyclooctadecanyl]oxy]oxan-3-yl]oxy-6-(hydroxymethyl)oxane-3,4,5-triol"

REFS = [
    ("CR1", "Moffitt JR, Bambah-Mukku D, Eichhorn SW, et al. (2018) Molecular, spatial, and functional single-cell profiling of the hypothalamic preoptic region. Science 362:eaau5324"),
    ("CR2", "Ståhl PL, Salmén F, Vickovic S, et al. (2016) Visualization and analysis of gene expression in tissue sections by spatial transcriptomics. Science 353:78–82"),
    ("CR3", "Rodriques SG, Stickels RR, Goeva A, et al. (2019) Slide-seq: A scalable technology for measuring genome-wide expression at high spatial resolution. Science 363:1463–1467"),
    ("CR4", "Janesick A, Shelansky R, Gottscho AD, et al. (2023) High resolution mapping of the tumor microenvironment using integrated single-cell, spatial and in situ analysis. Nat Commun 14:8353"),
    ("CR5", "Chen KH, Boettiger AN, Moffitt JR, Wang S, Zhuang X (2015) Spatially resolved, highly multiplexed RNA profiling in single cells. Science 348:aaa6090"),
    ("CR6", "Tasic B, Yao Z, Graybuck LT, et al. (2018) Shared and distinct transcriptomic cell types across neocortical areas. Nature 563:72–78"),
    ("CR7", "Abadi M, Agarwal A, Barham P, et al. (2015) TensorFlow: Large-scale machine learning on heterogeneous systems. " + LONG_URL),
    ("CR8", "Chen L, Li W (2019) A very long reference whose journal name goes on: Proceedings of the National Academy of Sciences of the United States of America 116:12345–12356"),
]


def cite(*ids):
    return "[" + ", ".join(f'<a href="ch06.xhtml#CR{i}">{i}</a>' for i in ids) + "]"


PARA = ("Cells in the developing cortex are born in the ventricular zone and migrate outward, so that each layer is "
        "built from the inside out over a few days. Where each cell type sits, and which genes it switches on once "
        "it arrives, has been hard to see in intact tissue.")

CHAPTERS = [
    ("Abstract", "abstract", [
        f"<p>{PARA} We profiled 1.2 million cells in 48 sections of mouse cortex from embryonic day 14.5 to postnatal "
        "day 56 with an imaging-based spatial transcriptomics method and mapped 132 cell types onto their layers. "
        "Excitatory neurons of the upper layers switch on layer-specific transcriptional programmes within a day of "
        "arriving, while interneurons keep the programme of their birthplace for a week. Astrocytes follow the "
        "neurons they sit beside. The maps, the code and a browser for the data are openly available.</p>",
    ]),
    ("Introduction", "Sec1", [
        f"<p>{PARA} Imaging-based methods such as multiplexed error-robust fluorescence in situ hybridization (MERFISH) now read hundreds of genes in single cells in place {cite(1)}, and "
        f"sequencing-based ones read the whole transcriptome on a grid {cite(2, 3)}. Commercial platforms bring "
        f"both to many laboratories {cite(4)}<sup><a href=\"ch06.xhtml#CR5\">5</a></sup>, and cell-type atlases from "
        f"single-cell sequencing give the types to look for {cite(6)}.</p>",
        f"<p>Here we ask when the layer-specific programmes start [<a href=\"ch06.xhtml#CR4\">4</a>–"
        f"<a href=\"ch06.xhtml#CR6\">6</a>], and whether they depend on where a cell is or where it was born. "
        "We answer with maps made every two days across the period in which the layers form.</p>",
    ]),
    ("Results", "Sec2", [
        "<h2 id=\"Sec3\">A spatial atlas of the developing cortex</h2>",
        f"<p>{PARA} We sectioned brains at twelve ages and profiled 500 genes in each section (<a href=\"#Fig1\">Figure 1</a>). "
        "Cells were segmented from nuclear and membrane stains and assigned to types by label transfer from a "
        "single-cell reference, which placed 94% of the cells with high confidence.</p>",
        "<figure id=\"Fig1\"><img src=\"../images/fig1.png\" alt=\"Figure 1\"/><figcaption><strong>Figure 1.</strong> "
        "Spatial atlas of the developing mouse cortex. (<strong>a</strong>) Sections at twelve ages, coloured by cell "
        "type. (<strong>b</strong>) The layers each type is found in, by age. (<strong>c</strong>) Agreement with "
        "the single-cell reference.</figcaption></figure>",
        "<h2 id=\"Sec4\">Layer programmes start within a day of arrival</h2>",
        f"<p>Upper-layer neurons switched on their layer's genes within 24 hours of arriving (<a href=\"#Fig2\">Figure 2</a>), "
        f"well before they formed synapses (t(28) = 2.20, p = .036; for deep-layer neurons t(28) = 2.20, p = .36). The compound {CHEMICAL} had no effect on the timing.</p>",
        "<figure id=\"Fig2\"><img src=\"../images/fig2.png\" alt=\"Figure 2\"/><figcaption><strong>Figure 2.</strong> "
        "Timing of the layer-specific programmes after arrival, for each excitatory type (a very wide panel).</figcaption></figure>",
        "<div class=\"table-wrap\" id=\"Tab1\"><p class=\"caption\"><strong>Table 1</strong> Sections profiled at each age.</p>"
        "<table><thead><tr>" + "".join(f"<th>{h}</th>" for h in ["Age", "Sections", "Cells", "Genes", "Types", "Layers", "Platform", "Median transcripts per cell"]) +
        "</tr></thead><tbody>" + "".join(
            "<tr>" + "".join(f"<td>{v}</td>" for v in row) + "</tr>"
            for row in [["E14.5", 4, "61,204", 500, 41, 3, "MERFISH", 212], ["E16.5", 4, "88,930", 500, 57, 4, "MERFISH", 238],
                        ["P0", 4, "102,118", 500, 88, 6, "Xenium", 301], ["P56", 4, "141,876", 500, 132, 6, "Xenium", 344]]) +
        "</tbody></table></div>",
        "<h2 id=\"Sec5\">Interneurons keep their birthplace's programme</h2>",
        f"<p>{PARA} Interneurons, which arrive from the ganglionic eminences, kept the genes of their birthplace for a "
        "week after reaching their layer. Astrocytes took on the programme of the neurons beside them.</p>",
    ]),
    ("Discussion", "Sec6", [
        "<p>Our maps show that layer identity is switched on by position, quickly, for the neurons born in the cortex "
        "and slowly for those that migrate in. Deep-learning tools (Abadi et al., 2015) made the segmentation possible "
        "at this scale, and the same approach has been used for other brain regions (<a href=\"ch06.xhtml#CR8\">Chen and Li, 2019</a>). "
        f"The data are at <a href=\"{LONG_URL}\">{LONG_URL}</a>.</p>",
        f"<p>{PARA} {PARA}</p>",
    ]),
    ("Methods", "Sec7", [
        f"<p>Tissue was fixed, sectioned at 10 µm and imaged with a 60× objective. {PARA} Code is at "
        "<a href=\"https://github.com/example/cortex-atlas\">https://github.com/example/cortex-atlas</a>.</p>",
        f"<p>{PARA}</p>",
    ]),
]


def xhtml(title, body, css="../css/style.css"):
    return ('<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE html>\n'
            '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en" lang="en">\n'
            f'<head><meta charset="UTF-8"/><title>{title}</title><link rel="stylesheet" type="text/css" href="{css}"/></head>\n'
            f'<body>{body}</body>\n</html>')


def png(w, h, seed):
    """A plain PNG: coloured bands, so a figure has something to show."""
    colours = [(0x1f, 0x7a, 0x7a), (0xc0, 0x6c, 0x3a), (0x6a, 0x5a, 0xcd), (0xe8, 0xc5, 0x47), (0x3a, 0x86, 0xc0)]
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            c = colours[((x * 5) // w + (y * 3) // h + seed) % len(colours)]
            rows.extend(c)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b""))


def main():
    files = {}
    title_page = (f'<section class="titlepage" epub:type="titlepage"><h1 class="title">{TITLE}</h1>'
                  f'<p class="authors">{", ".join(AUTHORS)}</p><p class="journal"><em>{JOURNAL}</em> · {DATE}</p>'
                  f'<p class="doi"><a href="https://doi.org/{DOI}">doi:{DOI}</a></p>'
                  '<p class="license">License: <a href="https://creativecommons.org/licenses/by/4.0/">https://creativecommons.org/licenses/by/4.0/</a></p></section>')
    files["EPUB/text/title.xhtml"] = xhtml("Title page", title_page)
    names = []
    for n, (title, hid, parts) in enumerate(CHAPTERS, 1):
        name = f"ch{n:02d}.xhtml"
        names.append((name, title, hid))
        files[f"EPUB/text/{name}"] = xhtml(title, f'<section><h1 id="{hid}">{title}</h1>{"".join(parts)}</section>')
    refs = '<ol class="refs">' + "".join(f'<li id="{i}">{t}</li>' for i, t in REFS) + "</ol>"
    names.append(("ch06.xhtml", "References", "Bib1"))
    files["EPUB/text/ch06.xhtml"] = xhtml("References", f'<section><h1 id="Bib1">References</h1>{refs}</section>')
    files["EPUB/css/style.css"] = "body { font-family: serif; } figure img { max-width: 100%; }\n"
    nav = ('<nav epub:type="toc" id="toc"><h1>Contents</h1><ol>' + "".join(
        f'<li><a href="text/{name}#{hid}">{title}</a></li>' for name, title, hid in names) + "</ol></nav>")
    files["EPUB/nav.xhtml"] = xhtml("Contents", nav, css="css/style.css")
    manifest = ['<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>',
                '<item id="css" href="css/style.css" media-type="text/css"/>',
                '<item id="fig1" href="images/fig1.png" media-type="image/png"/>',
                '<item id="fig2" href="images/fig2.png" media-type="image/png"/>',
                '<item id="x0" href="text/title.xhtml" media-type="application/xhtml+xml"/>']
    spine = ['<itemref idref="x0"/>']
    for n, (name, _, _) in enumerate(names, 1):
        manifest.append(f'<item id="x{n}" href="text/{name}" media-type="application/xhtml+xml"/>')
        spine.append(f'<itemref idref="x{n}"/>')
    creators = "".join(f'<dc:creator id="creator{i}">{a}</dc:creator>' for i, a in enumerate(AUTHORS, 1))
    files["EPUB/content.opf"] = (
        '<?xml version="1.0" encoding="UTF-8"?>\n<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id" xml:lang="en">\n'
        f'<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="pub-id">doi:{DOI}</dc:identifier><dc:title>{TITLE}</dc:title>'
        f'{creators}<dc:language>en</dc:language><dc:date>{DATE}</dc:date><dc:publisher>{JOURNAL}</dc:publisher>'
        '<meta property="dcterms:modified">2026-11-28T00:00:00Z</meta></metadata>\n'
        f'<manifest>{"".join(manifest)}</manifest>\n<spine>{"".join(spine)}</spine>\n</package>')
    files["META-INF/container.xml"] = (
        '<?xml version="1.0" encoding="UTF-8"?>\n<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">\n'
        '  <rootfiles><rootfile full-path="EPUB/content.opf" media-type="application/oebps-package+xml"/></rootfiles>\n</container>')
    images = {"EPUB/images/fig1.png": png(600, 400, 0), "EPUB/images/fig2.png": png(1200, 300, 2)}

    OUT.mkdir(exist_ok=True)
    stamp = (2026, 11, 28, 0, 0, 0)
    with zipfile.ZipFile(OUT / "reading.epub", "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype", stamp), "application/epub+zip", compress_type=zipfile.ZIP_STORED)
        for name in sorted(files):
            z.writestr(zipfile.ZipInfo(name, stamp), files[name], compress_type=zipfile.ZIP_DEFLATED)
        for name in sorted(images):
            z.writestr(zipfile.ZipInfo(name, stamp), images[name], compress_type=zipfile.ZIP_DEFLATED)

    text = []
    for title, _, parts in CHAPTERS:
        text.append(title)
        text.extend(re.sub(r"<[^>]+>", "", p) for p in parts)
    text.append("References")
    text.extend(t for _, t in REFS)
    (OUT / "reading.txt").write_text("\n\n".join(text) + "\n", encoding="utf-8")
    print(f"wrote {OUT / 'reading.epub'} and reading.txt", file=sys.stderr)


if __name__ == "__main__":
    main()
