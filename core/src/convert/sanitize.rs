//! MathML and SVG copied from a source page or XML file into the EPUB, with only what draws the
//! formula or figure: presentation elements and their layout attributes. Anything else a page puts
//! there (scripts, event attributes, links, external images and fonts, HTML smuggled in through
//! `<mtext>` or `<foreignObject>`) is left out, so nothing in a reading view runs or loads
//! because a source page said so. The Swift converter (Paper2EpubKit, Sanitize.swift) keeps the
//! same lists.

use super::xml::{esc, Node};

pub(crate) const MATH_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// MathML presentation elements (MathML 3 and Core). `semantics` is kept for its first child;
/// annotations are dropped (they repeat the TeX source, and annotation-xml can carry HTML).
const MATH_ELEMENTS: &[&str] = &[
    "maction", "maligngroup", "malignmark", "menclose", "merror", "mfenced", "mfrac", "mi", "mlabeledtr", "mlongdiv",
    "mmultiscripts", "mn", "mo", "mover", "mpadded", "mphantom", "mprescripts", "mroot", "mrow", "ms", "mscarries",
    "mscarry", "msgroup", "msline", "mspace", "msqrt", "msrow", "mstack", "mstyle", "msub", "msubsup", "msup", "mtable",
    "mtd", "mtext", "mtr", "munder", "munderover", "none", "semantics",
];

/// Layout and style attributes of those elements. No href, src, style, class, id or event
/// attributes: what a formula looks like never needs them.
const MATH_ATTRS: &[&str] = &[
    "accent", "accentunder", "align", "bevelled", "charalign", "charspacing", "close", "columnalign", "columnlines",
    "columnspacing", "columnspan", "columnwidth", "crossout", "decimalpoint", "denomalign", "depth", "dir", "displaystyle",
    "edge", "equalcolumns", "equalrows", "fence", "form", "frame", "framespacing", "groupalign", "height", "indentalign",
    "indentalignfirst", "indentalignlast", "indentshift", "indentshiftfirst", "indentshiftlast", "indenttarget",
    "largeop", "leftoverhang", "length", "linebreak", "linebreakmultchar", "linebreakstyle", "lineleading",
    "linethickness", "location", "longdivstyle", "lquote", "lspace", "mathbackground", "mathcolor", "mathsize",
    "mathvariant", "maxsize", "minlabelspacing", "minsize", "movablelimits", "notation", "numalign", "open", "position",
    "rightoverhang", "rowalign", "rowlines", "rowspacing", "rowspan", "rquote", "rspace", "scriptlevel",
    "scriptminsize", "scriptsizemultiplier", "selection", "separator", "separators", "shift", "side", "stackalign",
    "stretchy", "subscriptshift", "superscriptshift", "symmetric", "voffset", "width",
];

/// Elements dropped with everything in them (not unwrapped to their text).
const DROP_WITH_CONTENT: &[&str] = &[
    "script", "style", "iframe", "frame", "frameset", "object", "embed", "applet", "noscript", "noembed", "template",
    "annotation", "annotation-xml", "textarea", "select", "option", "button", "input", "form", "audio", "video",
    "canvas", "image", "img", "picture", "source", "track", "link", "meta", "base", "mglyph", "set", "animate",
    "animatemotion", "animatetransform", "animatecolor", "handler", "listener", "discard", "head", "title", "svg", "math",
];

/// `<math …>` with its children: the namespace, `display="block"` when `display`, the alt text
/// when `alttext` (and the source has one), and the formula's layout attributes.
pub(crate) fn math(m: Node, display: bool, alttext: bool) -> String {
    write_math(m, display, alttext, false)
}

/// The same, keeping a TeX annotation's source as text (`<annotation encoding="application/x-tex">`:
/// the web-page reader keeps it, webarticle.rs).
pub(crate) fn math_with_tex(m: Node, display: bool) -> String {
    write_math(m, display, true, true)
}

fn write_math(m: Node, display: bool, alttext: bool, tex: bool) -> String {
    let mut s = format!("<math xmlns=\"{MATH_NS}\"");
    if display {
        s += " display=\"block\"";
    }
    if alttext {
        if let Some(a) = m.attr("alttext") {
            s += &format!(" alttext=\"{}\"", esc(a));
        }
    }
    math_attrs(m, &mut s);
    s += ">";
    for c in m.children() {
        math_node(c, &mut s, tex);
    }
    s + "</math>"
}

/// The attributes by name (the same order whichever parser read them, as in Sanitize.swift).
fn sorted<'a>(n: &Node<'a>) -> Vec<&'a (String, String)> {
    let mut a: Vec<_> = n.attrs().iter().collect();
    a.sort_by(|x, y| x.0.cmp(&y.0));
    a
}

fn math_attrs(n: Node, s: &mut String) {
    for (k, v) in sorted(&n) {
        if !MATH_ATTRS.contains(&k.as_str()) {
            continue;
        }
        // EPUB's MathML schema rejects displaystyle on most elements other than these
        if k == "displaystyle" && !["mstyle", "mtable", "math"].contains(&n.name()) {
            continue;
        }
        s.push_str(&format!(" {k}=\"{}\"", esc(v)));
    }
}

fn math_node(n: Node, s: &mut String, tex: bool) {
    if n.is_text() {
        s.push_str(&esc(n.text()));
        return;
    }
    let name = n.name();
    if tex && name == "annotation" && n.attr("encoding").is_some_and(|e| e.to_ascii_lowercase().contains("tex")) {
        s.push_str(&format!("<annotation encoding=\"{}\">{}</annotation>", esc(n.attr("encoding").unwrap_or("")), esc(&n.all_text())));
        return;
    }
    if !MATH_ELEMENTS.contains(&name) {
        // something else inside the formula: its text (an HTML <span> in <mtext>), never the element
        if !DROP_WITH_CONTENT.contains(&name.to_ascii_lowercase().as_str()) {
            for c in n.children() {
                math_node(c, s, tex);
            }
        }
        return;
    }
    s.push('<');
    s.push_str(name);
    math_attrs(n, s);
    if !n.has_children() {
        s.push_str("/>");
        return;
    }
    s.push('>');
    for c in n.children() {
        math_node(c, s, tex);
    }
    s.push_str(&format!("</{name}>"));
}

/// SVG drawing elements (LaTeXML's pictures and plots).
const SVG_ELEMENTS: &[&str] = &[
    "circle", "clipPath", "defs", "desc", "ellipse", "foreignObject", "g", "line", "linearGradient", "marker", "mask",
    "path", "pattern", "polygon", "polyline", "radialGradient", "rect", "stop", "symbol", "text", "textPath", "tspan",
    "use",
];

/// Presentation attributes of those elements. `href` only as a reference within the drawing
/// (`#id`), checked separately; `style` only without url(), imports or escapes.
const SVG_ATTRS: &[&str] = &[
    "class", "clip-path", "clip-rule", "clipPathUnits", "color", "cx", "cy", "d", "dominant-baseline", "dx", "dy",
    "fill", "fill-opacity", "fill-rule", "font-family", "font-size", "font-style", "font-weight", "fx", "fy",
    "gradientTransform", "gradientUnits", "height", "id", "marker-end", "marker-mid", "marker-start", "markerHeight",
    "markerUnits", "markerWidth", "mask", "maskContentUnits", "maskUnits", "offset", "opacity", "orient", "overflow",
    "pathLength", "patternContentUnits", "patternTransform", "patternUnits", "points", "preserveAspectRatio", "r",
    "refX", "refY", "rotate", "rx", "ry", "spreadMethod", "startOffset", "stop-color", "stop-opacity", "stroke",
    "stroke-dasharray", "stroke-dashoffset", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit",
    "stroke-opacity", "stroke-width", "text-anchor", "textLength", "transform", "version", "viewBox", "visibility",
    "width", "x", "x1", "x2", "y", "y1", "y2",
];

/// HTML inside `<foreignObject>` (LaTeXML puts a picture's labels there): text-level elements.
const FOREIGN_HTML: &[&str] = &["b", "br", "div", "em", "i", "p", "small", "span", "strong", "sub", "sup", "u"];

/// A style attribute that can't fetch or run anything.
fn safe_style(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    !["url(", "image(", "image-set(", "@import", "expression", "javascript:", "\\", "behavior", "-moz-binding"].iter().any(|b| l.contains(b))
}

/// A presentation attribute value that points nowhere (fill="url(https://…)" would load it).
fn safe_value(k: &str, v: &str) -> bool {
    if k == "style" {
        return safe_style(v);
    }
    let l = v.trim().to_ascii_lowercase();
    match l.strip_prefix("url(") {
        Some(rest) => rest.trim_start_matches(['\'', '"', ' ']).starts_with('#'),
        None => !l.contains("javascript:"),
    }
}

/// An inline `<svg>` (an arXiv figure drawn by LaTeXML), with only its drawing.
pub(crate) fn svg(x: Node, s: &mut String) {
    s.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\"");
    svg_attrs(x, s);
    if !x.has_children() {
        s.push_str("/>");
        return;
    }
    s.push('>');
    for c in x.children() {
        svg_node(c, s);
    }
    s.push_str("</svg>");
}

fn svg_attrs(x: Node, s: &mut String) {
    for (k, v) in sorted(&x) {
        let ok = match k.as_str() {
            // a reference within the drawing (a marker, a <use> of a symbol), never another file
            "href" => x.name() == "use" && v.starts_with('#') && !v.contains(['(', ':', '/']),
            "style" => safe_style(v),
            k => SVG_ATTRS.contains(&k) && safe_value(k, v),
        };
        if ok {
            s.push_str(&format!(" {k}=\"{}\"", esc(v)));
        }
    }
}

fn svg_node(x: Node, s: &mut String) {
    if x.is_text() {
        s.push_str(&esc(x.text()));
        return;
    }
    let name = x.name();
    if !SVG_ELEMENTS.contains(&name) {
        // an <a> around a label, an unknown element: what it draws, never the element itself
        if !DROP_WITH_CONTENT.contains(&name.to_ascii_lowercase().as_str()) {
            for c in x.children() {
                svg_node(c, s);
            }
        }
        return;
    }
    s.push('<');
    s.push_str(name);
    svg_attrs(x, s);
    if !x.has_children() {
        s.push_str("/>");
        return;
    }
    s.push('>');
    for c in x.children() {
        if name == "foreignObject" {
            foreign_node(c, s);
        } else {
            svg_node(c, s);
        }
    }
    s.push_str(&format!("</{name}>"));
}

/// HTML inside a `<foreignObject>`: text-level elements with their class, formulas as MathML.
fn foreign_node(x: Node, s: &mut String) {
    if x.is_text() {
        s.push_str(&esc(x.text()));
        return;
    }
    let name = x.name();
    if name == "math" {
        s.push_str(&math(x, x.attr("display") == Some("block"), true));
        return;
    }
    if !FOREIGN_HTML.contains(&name) {
        if !DROP_WITH_CONTENT.contains(&name.to_ascii_lowercase().as_str()) {
            for c in x.children() {
                foreign_node(c, s);
            }
        }
        return;
    }
    if name == "br" {
        s.push_str("<br/>");
        return;
    }
    s.push('<');
    s.push_str(name);
    if let Some(c) = x.attr("class") {
        s.push_str(&format!(" class=\"{}\"", esc(c)));
    }
    s.push('>');
    for c in x.children() {
        foreign_node(c, s);
    }
    s.push_str(&format!("</{name}>"));
}

/// A link address a reading view may carry: http(s) and mailto (and ftp, for old supplementary
/// files), never javascript:, data:, file: or an app's own scheme.
pub(crate) fn safe_link(href: &str) -> bool {
    let l = href.trim_start().to_ascii_lowercase();
    ["http://", "https://", "mailto:", "ftp://"].iter().any(|p| l.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        for ok in ["https://doi.org/10.1/x", "http://a.b", "mailto:a@b.c", "ftp://x/y"] {
            assert!(safe_link(ok), "{ok}");
        }
        for bad in ["javascript:alert(1)", "httpx:alert(1)", "data:text/html,x", "file:///etc/passwd", "lunta://cite?doi=x", " JavaScript:x", "http:alert(1)"] {
            assert!(!safe_link(bad), "{bad}");
        }
    }

    #[test]
    fn style_values() {
        assert!(safe_style("fill:#000;stroke-width:0.4"));
        assert!(!safe_style("fill:url(https://t.example/x)"));
        assert!(!safe_style("background:u\\72l(x)"));
        assert!(safe_value("fill", "url(#grad1)"));
        assert!(!safe_value("fill", "url(https://t.example/x#g)"));
    }
}
