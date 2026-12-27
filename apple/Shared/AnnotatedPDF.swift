import Foundation
import PDFKit
import PencilKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A copy of a paper's PDF with what the reader added to it written in as real PDF annotations,
/// for sending to someone or opening in another app: Lunta keeps highlights and Pencil drawings
/// beside the PDF (in the library and in ink-page-<n>.drawing files), never in it, so the PDF
/// alone has none of them.
///
/// - each highlight is a highlight annotation over its lines, page by page, with its note as the
///   annotation's text (shown by Preview, Acrobat and the like as the highlight's comment);
/// - a note on the whole paper is a note (sticky note) at the top of the first page;
/// - each Pencil stroke is an ink annotation, so the recipient's app can show, move or delete it.
///   An ink annotation has one line width: a stroke's varying width (pressure) becomes its
///   average, and the parts a pixel eraser took out are left out.
///
/// The PDF's own content and annotations are kept as they are. PDFKit only (no views), so it can
/// run off the main thread, and pdf-tests/ compiles it on its own with PDFPlacement.swift.
enum AnnotatedPDF {
    /// A highlight to write: its passage, colour and note.
    struct Mark {
        var passage: PDFTextPlacer.Passage
        /// The highlight's colour (opaque: PDF viewers blend highlights with the text themselves).
        var color: CGColor
        var note: String = ""
        var modified: Date?
    }

    /// What was written.
    struct Summary: Equatable {
        var highlights = 0
        /// Highlights whose passage isn't in this PDF's text (made in a reading view whose text the
        /// PDF doesn't have, say): left out.
        var notFound = 0
        /// Notes written: on highlights and on the paper.
        var notes = 0
        var strokes = 0
        /// Pages with Pencil ink.
        var inkPages = 0
        var isEmpty: Bool { highlights == 0 && notes == 0 && strokes == 0 }
    }

    enum Failure: Error, Equatable {
        /// Not a PDF PDFKit can open, or it is locked with a password.
        case unreadable
        case notWritten
    }

    /// The annotated copy of `pdf`. `ink`: page index (from 0) → that page's drawing, in the
    /// space Lunta keeps strokes in (the page as shown: crop box, rotation applied, origin at the
    /// top left; PencilInk.swift). `replacing`: the keys of other apps' marks in the PDF imported
    /// as Lunta highlights (PDFMarkReader): taken out, as `marks` has them now (or they were deleted).
    static func make(pdf: Data, marks: [Mark], paperNotes: [String], ink: [Int: PKDrawing],
                     replacing: Set<String> = []) -> Result<(Data, Summary), Failure> {
        guard let doc = PDFDocument(data: pdf), !doc.isLocked, doc.pageCount > 0 else { return .failure(.unreadable) }
        var summary = Summary()
        if !replacing.isEmpty {
            for i in 0..<doc.pageCount {
                guard let page = doc.page(at: i) else { continue }
                for m in PDFMarkReader.marks(on: page, index: i, of: doc) where replacing.contains(m.key) {
                    if let popup = m.annotation.popup { page.removeAnnotation(popup) }
                    page.removeAnnotation(m.annotation)
                }
            }
        }

        // highlights
        let placer = PDFTextPlacer(doc)
        for m in marks {
            let parts = placer.place(m.passage)
            var wrote = false
            for (page, range) in parts {
                guard let sel = page.selection(for: range) else { continue }
                let lines = sel.selectionsByLine().map { $0.bounds(for: page) }.filter { $0.width > 0.5 && $0.height > 0.5 }
                guard let h = highlight(lines, color: m.color) else { continue }
                // the note once, on the highlight's first part (a passage over a page break is two)
                let noted = !wrote && !m.note.isEmpty
                if noted { h.contents = m.note; summary.notes += 1 }
                if let d = m.modified { h.modificationDate = d }
                page.addAnnotation(authorless(h))
                wrote = true
            }
            if wrote { summary.highlights += 1 } else { summary.notFound += 1 }
        }

        // notes on the whole paper: at the top left of the first page, one under the other
        if let first = doc.page(at: 0) {
            let toPage = displayToPage(first)
            for (i, note) in paperNotes.enumerated() where !note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                let corner = CGPoint(x: 8, y: 8 + CGFloat(i) * 26).applying(toPage)
                let n = PDFAnnotation(bounds: CGRect(x: corner.x, y: corner.y - 20, width: 20, height: 20), forType: .text, withProperties: nil)
                n.contents = note
                n.iconType = .note
                n.color = annotationColor(CGColorCompat.rgb(0.98, 0.83, 0.30))
                first.addAnnotation(authorless(n))
                summary.notes += 1
            }
        }

        // Pencil ink
        for (index, drawing) in ink.sorted(by: { $0.key < $1.key }) {
            guard index >= 0, index < doc.pageCount, let page = doc.page(at: index), !drawing.strokes.isEmpty else { continue }
            let toPage = displayToPage(page)
            var n = 0
            for stroke in drawing.strokes {
                for a in inkAnnotations(stroke, toPage: toPage) { page.addAnnotation(authorless(a)); n += 1 }
            }
            if n > 0 { summary.strokes += drawing.strokes.count; summary.inkPages += 1 }
        }

        guard let data = doc.dataRepresentation() else { return .failure(.notWritten) }
        return .success((data, summary))
    }

    /// An annotation of Lunta's own, without an author: PDFKit gives a new annotation the
    /// account's full name as its author, and the PDF is shared, so the name would go with it.
    private static func authorless(_ a: PDFAnnotation) -> PDFAnnotation {
        a.userName = nil
        return a
    }

    /// From the page as shown (crop box, rotation applied, origin top left: where Lunta keeps
    /// strokes) to the page's own PDF space (origin bottom left of the media box, unrotated).
    static func displayToPage(_ page: PDFPage) -> CGAffineTransform {
        let b = page.bounds(for: .cropBox).size
        let shown = page.rotation % 180 == 0 ? b : CGSize(width: b.height, height: b.width)
        // PDFKit's transform for the box takes page space to the page as shown, origin bottom left
        let flip = CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: shown.height)
        return flip.concatenating(page.transform(for: .cropBox).inverted())
    }

    // MARK: - Highlights

    /// One highlight annotation over a passage's lines on a page: its bounds the lines' union,
    /// each line a quadrilateral (as Preview and Acrobat write a highlight over several lines).
    private static func highlight(_ lines: [CGRect], color: CGColor) -> PDFAnnotation? {
        guard var bounds = lines.first else { return nil }
        for r in lines.dropFirst() { bounds = bounds.union(r) }
        let h = PDFAnnotation(bounds: bounds, forType: .highlight, withProperties: nil)
        // PDFKit takes the quadrilaterals' points relative to the annotation's origin; each is
        // top left, top right, bottom left, bottom right (the order viewers expect)
        var quads: [NSValue] = []
        for r in lines {
            let o = CGRect(x: r.minX - bounds.minX, y: r.minY - bounds.minY, width: r.width, height: r.height)
            for p in [CGPoint(x: o.minX, y: o.maxY), CGPoint(x: o.maxX, y: o.maxY), CGPoint(x: o.minX, y: o.minY), CGPoint(x: o.maxX, y: o.minY)] {
                quads.append(value(p))
            }
        }
        h.quadrilateralPoints = quads
        h.color = annotationColor(color)
        return h
    }

    // MARK: - Ink

    /// A stroke as ink annotations: one, or one for each part a pixel eraser left of it.
    static func inkAnnotations(_ stroke: PKStroke, toPage: CGAffineTransform) -> [PDFAnnotation] {
        let pts = Array(stroke.path.interpolatedPoints(by: .distance(1.5)))
        guard !pts.isEmpty else { return [] }
        let toShown = stroke.transform
        let all = toShown.concatenating(toPage)
        // the width and opacity of the line: the stroke's average (an ink annotation has one width)
        let scale = sqrt(abs(all.a * all.d - all.b * all.c))
        let width = max(0.3, pts.map { max($0.size.width, $0.size.height) }.reduce(0, +) / CGFloat(pts.count) * scale)
        let opacity = pts.map(\.opacity).reduce(0, +) / CGFloat(pts.count)
        let marker = stroke.ink.inkType == .marker
        let color = inkColor(stroke.ink.color, alpha: min(1, opacity) * (marker ? 0.4 : 1))

        // the runs of points the mask (what a pixel eraser left, in the stroke's own space) keeps
        var runs: [[CGPoint]] = [[]]
        for p in pts {
            if let mask = stroke.mask, !maskContains(mask, p.location) {
                if !runs[runs.count - 1].isEmpty { runs.append([]) }
                continue
            }
            runs[runs.count - 1].append(p.location.applying(all))
        }
        var out: [PDFAnnotation] = []
        for run in runs where !run.isEmpty {
            var r = CGRect(origin: run[0], size: .zero)
            for p in run.dropFirst() { r = r.union(CGRect(origin: p, size: .zero)) }
            let bounds = r.insetBy(dx: -width, dy: -width)
            let a = PDFAnnotation(bounds: bounds, forType: .ink, withProperties: nil)
            // the path relative to the annotation's origin, as PDFKit keeps ink paths
            let path = BezierPathCompat()
            path.move(to: CGPoint(x: run[0].x - bounds.minX, y: run[0].y - bounds.minY))
            if run.count == 1 {
                // a dot: a line too short to see would be lost
                path.addLineCompat(to: CGPoint(x: run[0].x - bounds.minX + 0.01, y: run[0].y - bounds.minY))
            }
            for p in run.dropFirst() { path.addLineCompat(to: CGPoint(x: p.x - bounds.minX, y: p.y - bounds.minY)) }
            a.add(path)
            let border = PDFBorder()
            border.lineWidth = width
            a.border = border
            a.color = annotationColor(color)
            out.append(a)
        }
        return out
    }

    /// The ink's colour as on the iPad's white page (PencilKit's colours can change with dark mode).
    private static func inkColor(_ c: PlatformInkColor, alpha: CGFloat) -> CGColor {
        #if os(macOS)
        var cg = c.cgColor
        (NSAppearance(named: .aqua) ?? NSAppearance.currentDrawing()).performAsCurrentDrawingAppearance { cg = c.cgColor }
        let rgb = NSColor(cgColor: cg)?.usingColorSpace(.sRGB)
        #else
        let rgb: UIColor? = c.resolvedColor(with: UITraitCollection(userInterfaceStyle: .light))
        #endif
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 1
        rgb?.getRed(&r, green: &g, blue: &b, alpha: &a)
        return CGColorCompat.rgb(r, g, b, a * alpha)
    }

    private static func annotationColor(_ c: CGColor) -> PlatformInkColor {
        #if os(macOS)
        NSColor(cgColor: c) ?? .yellow
        #else
        UIColor(cgColor: c)
        #endif
    }

    private static func maskContains(_ mask: BezierPathCompat, _ p: CGPoint) -> Bool { mask.contains(p) }

    private static func value(_ p: CGPoint) -> NSValue {
        #if os(macOS)
        NSValue(point: p)
        #else
        NSValue(cgPoint: p)
        #endif
    }
}

#if os(macOS)
typealias PlatformInkColor = NSColor
typealias BezierPathCompat = NSBezierPath
private extension NSBezierPath {
    func addLineCompat(to p: CGPoint) { line(to: p) }
}
#else
typealias PlatformInkColor = UIColor
typealias BezierPathCompat = UIBezierPath
private extension UIBezierPath {
    func addLineCompat(to p: CGPoint) { addLine(to: p) }
}
#endif

enum CGColorCompat {
    static func rgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor {
        CGColor(colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!, components: [r, g, b, a]) ?? CGColor(gray: 0, alpha: a)
    }
}
