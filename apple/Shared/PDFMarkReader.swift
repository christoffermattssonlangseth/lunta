import Foundation
import PDFKit
import CoreGraphics

/// Other apps' highlights and notes in a PDF (Preview, Acrobat, Mendeley, Zotero's export,
/// GoodNotes…), read with PDFKit for Import Highlights from PDF (PDFMarks.swift; the core's
/// `pdfmarks` makes them highlights). Each Highlight, Underline, StrikeOut and Squiggly comes with
/// the words under it: the page's characters whose centre is inside one of its quadrilaterals, so a
/// loose mark doesn't take in the line above or the column beside it. Sticky notes (Text) and text
/// boxes (FreeText) come with their text. Lunta's own drawn highlights ("lunta:" authors) and other
/// annotations (links, ink, shapes, form fields, pop-ups) are left out. No LuntaCore here, so the
/// pdf-tests driver can compile it alone.
enum PDFMarkReader {
    struct Mark: Equatable {
        /// The same as the core's `mark_key` makes on Windows, Linux and Android (see `key`).
        var key: String
        var page: Int
        /// "highlight", "underline", "strikeout", "squiggly", "note" (sticky) or "text" (a text box).
        var kind: String
        var quote = ""
        var prefix = ""
        var suffix = ""
        /// `[[page, start, length], …]` in the page's text, as a PDF highlight's spans ("" for a note).
        var spans = ""
        /// Roughly where it falls in the paper's text, as PDFHighlighter.selection() counts.
        var start = 0
        var note = ""
        /// "#rrggbb", or "" when it has no colour.
        var color = ""
        var author = ""
        /// As the PDF writes dates, in UTC ("D:20210305143000Z"), or "".
        var date = ""
        /// The key of the mark it replies to, or "".
        var replyTo = ""
    }

    static func kind(_ a: PDFAnnotation) -> String? { kind(type: a.type ?? "") }

    static func kind(type: String) -> String? {
        switch type.lowercased() {
        case "highlight": return "highlight"
        case "underline": return "underline"
        case "strikeout": return "strikeout"
        case "squiggly": return "squiggly"
        case "text": return "note"
        case "freetext": return "text"
        default: return nil
        }
    }

    /// The core's `mark_key` of an annotation PDFKit gives: the page and its /NM, or without one
    /// its kind and its rectangle rounded to whole points. PDFKit's bounds aren't always the file's
    /// /Rect (it gives a note's icon a size of its own): `marks(on:)` uses the file's.
    static func key(_ a: PDFAnnotation, page: Int) -> String? {
        guard let kind = kind(a) else { return nil }
        let name = ((a.value(forAnnotationKey: .name) as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return key(page: page, kind: kind, name: name, rect: a.bounds)
    }

    static func key(page: Int, kind: String, name: String, rect: CGRect) -> String {
        if !name.isEmpty { return "p\(page)/nm:\(name)" }
        let r = { (v: CGFloat) -> Int in v.isFinite ? Int(v.rounded()) : 0 }
        return "p\(page)/\(kind)/\(r(rect.minX)),\(r(rect.minY)),\(r(rect.maxX)),\(r(rect.maxY))"
    }

    /// Whether an annotation is one of Lunta's own, drawn by the PDF view (never in the file).
    static func isLunta(_ a: PDFAnnotation) -> Bool { (a.userName ?? "").hasPrefix("lunta:") }

    /// A mark of a page: the annotation, its key and the key of the mark it replies to ("").
    struct Keyed {
        let annotation: PDFAnnotation
        let key: String
        let replyTo: String
    }

    /// The marks of a page (Lunta's own drawn highlights left out), with their keys made from the
    /// file's own dictionaries (CGPDF: the /Rect as written, as PDFium reads it on other platforms,
    /// and the /IRT of replies, which PDFKit doesn't give), matched to PDFKit's annotations by
    /// their order in /Annots; from PDFKit's annotations alone when the two don't line up.
    static func marks(on page: PDFPage, index i: Int, of doc: PDFDocument) -> [Keyed] {
        let anns = page.annotations.filter { !isLunta($0) }
        let file = fileAnnotations(doc, page: i)
        let aligned = file.count == anns.count && zip(file, anns).allSatisfy { $0.type.lowercased() == ($1.type ?? "").lowercased() }
        return anns.enumerated().compactMap { j, a in
            guard kind(a) != nil, let own = key(a, page: i) else { return nil }
            return aligned ? Keyed(annotation: a, key: file[j].key ?? own, replyTo: file[j].replyTo)
                           : Keyed(annotation: a, key: own, replyTo: "")
        }
    }

    /// The page's /Annots as written: each one's subtype, its key (nil: not a mark) and, for a
    /// reply, its mark's key.
    static func fileAnnotations(_ doc: PDFDocument, page i: Int) -> [(type: String, key: String?, replyTo: String)] {
        guard let ref = doc.documentRef, i < ref.numberOfPages, let pd = ref.page(at: i + 1)?.dictionary else { return [] }
        var annots: CGPDFArrayRef?
        guard CGPDFDictionaryGetArray(pd, "Annots", &annots), let annots else { return [] }
        func type(_ d: CGPDFDictionaryRef) -> String {
            var sub: UnsafePointer<CChar>?
            return CGPDFDictionaryGetName(d, "Subtype", &sub) ? sub.map { String(cString: $0) } ?? "" : ""
        }
        func key(_ d: CGPDFDictionaryRef) -> String? {
            guard let kind = kind(type: type(d)) else { return nil }
            var nm: CGPDFStringRef?
            let name = CGPDFDictionaryGetString(d, "NM", &nm) ? (nm.flatMap { CGPDFStringCopyTextString($0) as String? } ?? "") : ""
            var arr: CGPDFArrayRef?
            var v = [CGFloat](repeating: 0, count: 4)
            if CGPDFDictionaryGetArray(d, "Rect", &arr), let arr, CGPDFArrayGetCount(arr) == 4 {
                for k in 0..<4 { var x: CGPDFReal = 0; if CGPDFArrayGetNumber(arr, k, &x) { v[k] = x } }
            }
            let rect = CGRect(x: min(v[0], v[2]), y: min(v[1], v[3]), width: abs(v[2] - v[0]), height: abs(v[3] - v[1]))
            return Self.key(page: i, kind: kind, name: name.trimmingCharacters(in: .whitespacesAndNewlines), rect: rect)
        }
        var out: [(type: String, key: String?, replyTo: String)] = []
        for k in 0..<CGPDFArrayGetCount(annots) {
            var d: CGPDFDictionaryRef?
            guard CGPDFArrayGetDictionary(annots, k, &d), let d else { out.append(("", nil, "")); continue }
            var parent: CGPDFDictionaryRef?
            let reply = CGPDFDictionaryGetDictionary(d, "IRT", &parent) ? parent.flatMap(key) ?? "" : ""
            out.append((type(d), key(d), reply))
        }
        return out
    }

    /// The marks in the document, page by page.
    static func read(_ doc: PDFDocument) -> [Mark] {
        var out: [Mark] = []
        var before = 0
        for i in 0..<doc.pageCount {
            guard let page = doc.page(at: i) else { continue }
            let text = (page.string ?? "") as NSString
            for k in marks(on: page, index: i, of: doc) {
                let a = k.annotation
                guard let kind = kind(a) else { continue }
                var m = Mark(key: k.key, page: i, kind: kind)
                m.note = (a.contents ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                m.author = (a.userName ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                m.color = hex(a.color)
                if let d = a.modificationDate { m.date = pdfDate(d) }
                m.replyTo = k.replyTo
                m.start = before
                if kind != "note" && kind != "text", let w = words(of: a, on: page, text: text) {
                    m.quote = w.quote
                    m.spans = "[" + w.runs.map { "[\(i),\($0.location),\($0.length)]" }.joined(separator: ",") + "]"
                    let first = w.runs.first!.location, end = w.runs.last!.location + w.runs.last!.length
                    let p0 = max(0, first - 60)
                    m.prefix = squash(text.substring(with: NSRange(location: p0, length: first - p0)))
                    m.suffix = squash(text.substring(with: NSRange(location: end, length: min(60, text.length - end))))
                    m.start = before + first
                }
                out.append(m)
            }
            before += text.length
        }
        return out
    }

    /// The mark's quadrilaterals in the page's space (PDFKit gives their points from the
    /// annotation's origin, four to a quadrilateral); its bounds when it has none.
    static func quads(_ a: PDFAnnotation) -> [CGRect] {
        let pts = (a.quadrilateralPoints ?? []).map { v -> CGPoint in
            #if os(macOS)
            return v.pointValue
            #else
            return v.cgPointValue
            #endif
        }
        var out: [CGRect] = []
        var k = 0
        while k + 3 < pts.count {
            let q = pts[k..<k + 4]
            let xs = q.map(\.x), ys = q.map(\.y)
            out.append(CGRect(x: xs.min()! + a.bounds.minX, y: ys.min()! + a.bounds.minY,
                              width: xs.max()! - xs.min()!, height: ys.max()! - ys.min()!))
            k += 4
        }
        return out.isEmpty ? [a.bounds] : out
    }

    /// The words a text mark covers (see the type's comment), and where they are in the page's
    /// text: runs of characters, spaces between words of a run kept.
    static func words(of a: PDFAnnotation, on page: PDFPage, text: NSString) -> (quote: String, runs: [NSRange])? {
        let quads = quads(a)
        var candidates = IndexSet()
        for q in quads {
            guard let sel = page.selection(for: q) else { continue }
            for k in 0..<sel.numberOfTextRanges(on: page) {
                let r = sel.range(at: k, on: page)
                guard r.location != NSNotFound, r.length > 0, r.location < text.length else { continue }
                candidates.insert(integersIn: r.location..<min(r.location + r.length, text.length))
            }
        }
        let space = CharacterSet.whitespacesAndNewlines
        func isSpace(_ i: Int) -> Bool { Unicode.Scalar(text.character(at: i)).map(space.contains) ?? false }
        var hit = IndexSet()
        for i in candidates where !isSpace(i) {
            // (a selection of the one character, not characterBounds(at:): that counts the page's
            // characters without the line breaks PDFKit adds to its text, so after a break it is
            // the next character's)
            guard let b = page.selection(for: NSRange(location: i, length: 1))?.bounds(for: page) else { continue }
            guard b.width > 0, b.height > 0 else { continue }
            let c = CGPoint(x: b.midX, y: b.midY)
            if quads.contains(where: { c.x >= $0.minX - 0.5 && c.x <= $0.maxX + 0.5 && c.y >= $0.minY && c.y <= $0.maxY }) { hit.insert(i) }
        }
        guard let first = hit.first, let last = hit.last else { return nil }
        var quote = "", gap = false
        var runs: [NSRange] = []
        var runStart: Int? = nil, runEnd = 0
        for i in first...last {
            if hit.contains(i) {
                if gap && !quote.isEmpty { quote += " " }
                quote += text.substring(with: NSRange(location: i, length: 1))
                gap = false
                if runStart == nil { runStart = i }
                runEnd = i + 1
            } else {
                gap = true
                // a character not marked (another line's, another column's) ends the run; spaces don't
                if !isSpace(i), let s = runStart { runs.append(NSRange(location: s, length: runEnd - s)); runStart = nil }
            }
        }
        if let s = runStart { runs.append(NSRange(location: s, length: runEnd - s)) }
        return (joinBrokenWords(quote), runs)
    }

    /// "obser- vers" → "observers" (a word broken over two lines); "A - b" stays.
    static func joinBrokenWords(_ s: String) -> String {
        let c = Array(s)
        var out = ""
        var i = 0
        while i < c.count {
            if c[i] == "-", i > 0, c[i - 1].isLetter, i + 2 < c.count, c[i + 1] == " ", c[i + 2].isLowercase {
                i += 2
                continue
            }
            out.append(c[i])
            i += 1
        }
        return out
    }

    static func squash(_ s: String) -> String {
        s.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
    }

    #if os(macOS)
    static func hex(_ c: NSColor?) -> String { hex(c?.cgColor) }
    #else
    static func hex(_ c: UIColor?) -> String { hex(c?.cgColor) }
    #endif

    static func hex(_ c: CGColor?) -> String {
        guard let c, c.alpha > 0 else { return "" }
        // a PDF's /C is RGB as written: taken as it is (converting it would shift it a little)
        let rgb = c.colorSpace?.model == .rgb ? c
            : CGColorSpace(name: CGColorSpace.sRGB).flatMap { c.converted(to: $0, intent: .defaultIntent, options: nil) }
        guard let comps = rgb?.components, comps.count >= 3 else { return "" }
        let b = comps.prefix(3).map { Int(($0.clamped01 * 255).rounded()) }
        return String(format: "#%02x%02x%02x", b[0], b[1], b[2])
    }

    static func pdfDate(_ d: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "yyyyMMddHHmmss"
        return "D:" + f.string(from: d) + "Z"
    }
}

private extension CGFloat {
    var clamped01: CGFloat { Swift.min(1, Swift.max(0, self)) }
}
