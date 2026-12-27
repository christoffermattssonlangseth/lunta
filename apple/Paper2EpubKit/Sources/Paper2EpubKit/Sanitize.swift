import Foundation

/// MathML and SVG copied from a source page or XML file into the EPUB, with only what draws the
/// formula or figure: presentation elements and their layout attributes. Anything else a page puts
/// there (scripts, event attributes, links, external images and fonts, HTML smuggled in through
/// `<mtext>` or `<foreignObject>`) is left out, so nothing in a reading view runs or loads because
/// a source page said so. The Rust converter (core/src/convert/sanitize.rs) keeps the same lists.
enum Sanitize {
    static let mathNS = "http://www.w3.org/1998/Math/MathML"

    /// MathML presentation elements (MathML 3 and Core). `semantics` is kept for its first child;
    /// annotations are dropped (they repeat the TeX source, and annotation-xml can carry HTML).
    static let mathElements: Set<String> = [
        "maction", "maligngroup", "malignmark", "menclose", "merror", "mfenced", "mfrac", "mi", "mlabeledtr", "mlongdiv",
        "mmultiscripts", "mn", "mo", "mover", "mpadded", "mphantom", "mprescripts", "mroot", "mrow", "ms", "mscarries",
        "mscarry", "msgroup", "msline", "mspace", "msqrt", "msrow", "mstack", "mstyle", "msub", "msubsup", "msup", "mtable",
        "mtd", "mtext", "mtr", "munder", "munderover", "none", "semantics",
    ]

    /// Layout and style attributes of those elements. No href, src, style, class, id or event
    /// attributes: what a formula looks like never needs them.
    static let mathAttrs: Set<String> = [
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
    ]

    /// Elements dropped with everything in them (not unwrapped to their text).
    static let dropWithContent: Set<String> = [
        "script", "style", "iframe", "frame", "frameset", "object", "embed", "applet", "noscript", "noembed", "template",
        "annotation", "annotation-xml", "textarea", "select", "option", "button", "input", "form", "audio", "video",
        "canvas", "image", "img", "picture", "source", "track", "link", "meta", "base", "mglyph", "set", "animate",
        "animatemotion", "animatetransform", "animatecolor", "handler", "listener", "discard", "head", "title", "svg", "math",
    ]

    /// `<math …>` with its children: the namespace, `display="block"` when `display`, the alt text
    /// when `alttext` (and the source has one), and the formula's layout attributes.
    static func math(_ m: XNode, display: Bool, alttext: Bool) -> String {
        var s = "<math xmlns=\"\(mathNS)\""
        if display { s += " display=\"block\"" }
        if alttext, let a = m.attr("alttext") { s += " alttext=\"\(esc(a))\"" }
        s += mathAttributes(m)
        s += ">"
        for c in m.children { s += mathNode(c) }
        return s + "</math>"
    }

    private static func mathAttributes(_ n: XNode) -> String {
        var s = ""
        for k in n.attrOrder.sorted() where mathAttrs.contains(k) {
            // EPUB's MathML schema rejects displaystyle on most elements other than these
            if k == "displaystyle", !["mstyle", "mtable", "math"].contains(n.name) { continue }
            s += " \(k)=\"\(esc(n.attrs[k] ?? ""))\""
        }
        return s
    }

    private static func mathNode(_ n: XNode) -> String {
        if n.isText { return esc(n.text) }
        guard mathElements.contains(n.name) else {
            // something else inside the formula: its text (an HTML <span> in <mtext>), never the element
            if dropWithContent.contains(n.name.lowercased()) { return "" }
            return n.children.map(mathNode).joined()
        }
        let s = "<\(n.name)" + mathAttributes(n)
        if n.children.isEmpty { return s + "/>" }
        return s + ">" + n.children.map(mathNode).joined() + "</\(n.name)>"
    }

    /// SVG drawing elements (LaTeXML's pictures and plots).
    static let svgElements: Set<String> = [
        "circle", "clipPath", "defs", "desc", "ellipse", "foreignObject", "g", "line", "linearGradient", "marker", "mask",
        "path", "pattern", "polygon", "polyline", "radialGradient", "rect", "stop", "symbol", "text", "textPath", "tspan",
        "use",
    ]

    /// Presentation attributes of those elements. `href` only as a reference within the drawing
    /// (`#id`), checked separately; `style` only without url(), imports or escapes.
    static let svgAttrs: Set<String> = [
        "class", "clip-path", "clip-rule", "clipPathUnits", "color", "cx", "cy", "d", "dominant-baseline", "dx", "dy",
        "fill", "fill-opacity", "fill-rule", "font-family", "font-size", "font-style", "font-weight", "fx", "fy",
        "gradientTransform", "gradientUnits", "height", "id", "marker-end", "marker-mid", "marker-start", "markerHeight",
        "markerUnits", "markerWidth", "mask", "maskContentUnits", "maskUnits", "offset", "opacity", "orient", "overflow",
        "pathLength", "patternContentUnits", "patternTransform", "patternUnits", "points", "preserveAspectRatio", "r",
        "refX", "refY", "rotate", "rx", "ry", "spreadMethod", "startOffset", "stop-color", "stop-opacity", "stroke",
        "stroke-dasharray", "stroke-dashoffset", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit",
        "stroke-opacity", "stroke-width", "text-anchor", "textLength", "transform", "version", "viewBox", "visibility",
        "width", "x", "x1", "x2", "y", "y1", "y2",
    ]

    /// HTML inside `<foreignObject>` (LaTeXML puts a picture's labels there): text-level elements.
    static let foreignHTML: Set<String> = ["b", "br", "div", "em", "i", "p", "small", "span", "strong", "sub", "sup", "u"]

    /// A style attribute that can't fetch or run anything.
    static func safeStyle(_ v: String) -> Bool {
        let l = v.lowercased()
        return !["url(", "image(", "image-set(", "@import", "expression", "javascript:", "\\", "behavior", "-moz-binding"].contains { l.contains($0) }
    }

    /// A presentation attribute value that points nowhere (fill="url(https://…)" would load it).
    static func safeValue(_ k: String, _ v: String) -> Bool {
        if k == "style" { return safeStyle(v) }
        let l = v.trimmingCharacters(in: .whitespaces).lowercased()
        if l.hasPrefix("url(") {
            return l.dropFirst(4).drop { $0 == "'" || $0 == "\"" || $0 == " " }.hasPrefix("#")
        }
        return !l.contains("javascript:")
    }

    /// An inline `<svg>` (an arXiv figure drawn by LaTeXML), with only its drawing.
    static func svg(_ x: XNode) -> String {
        let s = "<svg xmlns=\"http://www.w3.org/2000/svg\"" + svgAttributes(x)
        if x.children.isEmpty { return s + "/>" }
        return s + ">" + x.children.map(svgNode).joined() + "</svg>"
    }

    private static func svgAttributes(_ x: XNode) -> String {
        var s = ""
        for k in x.attrOrder.sorted() {
            let v = x.attrs[k] ?? ""
            let ok: Bool
            switch k {
            // a reference within the drawing (a marker, a <use> of a symbol), never another file
            case "href": ok = x.name == "use" && v.hasPrefix("#") && !v.contains(where: { $0 == "(" || $0 == ":" || $0 == "/" })
            case "style": ok = safeStyle(v)
            default: ok = svgAttrs.contains(k) && safeValue(k, v)
            }
            if ok { s += " \(k)=\"\(esc(v))\"" }
        }
        return s
    }

    private static func svgNode(_ x: XNode) -> String {
        if x.isText { return esc(x.text) }
        guard svgElements.contains(x.name) else {
            // an <a> around a label, an unknown element: what it draws, never the element itself
            if dropWithContent.contains(x.name.lowercased()) { return "" }
            return x.children.map(svgNode).joined()
        }
        let s = "<\(x.name)" + svgAttributes(x)
        if x.children.isEmpty { return s + "/>" }
        let inner = x.name == "foreignObject" ? x.children.map(foreignNode).joined() : x.children.map(svgNode).joined()
        return s + ">" + inner + "</\(x.name)>"
    }

    /// HTML inside a `<foreignObject>`: text-level elements with their class, formulas as MathML.
    private static func foreignNode(_ x: XNode) -> String {
        if x.isText { return esc(x.text) }
        if x.name == "math" { return math(x, display: x.attr("display") == "block", alttext: true) }
        guard foreignHTML.contains(x.name) else {
            if dropWithContent.contains(x.name.lowercased()) { return "" }
            return x.children.map(foreignNode).joined()
        }
        if x.name == "br" { return "<br/>" }
        let cls = x.attr("class").map { " class=\"\(esc($0))\"" } ?? ""
        return "<\(x.name)\(cls)>" + x.children.map(foreignNode).joined() + "</\(x.name)>"
    }

    /// A link address a reading view may carry: http(s) and mailto (and ftp, for old supplementary
    /// files), never javascript:, data:, file: or an app's own scheme.
    static func safeLink(_ href: String) -> Bool {
        let l = href.drop { $0.isWhitespace }.lowercased()
        return ["http://", "https://", "mailto:", "ftp://"].contains { l.hasPrefix($0) }
    }
}
