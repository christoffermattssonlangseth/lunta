// Test driver for apple/Shared/AnnotatedPDF.swift and PDFPlacement.swift (run by annotated-pdf.test.js):
// the copy of a PDF with Lunta's highlights, notes and Pencil ink written in, opened again with
// PDFKit: the annotations are there, of the right kinds, with the notes, and drawn where they were
// on the page as shown (a rotated, cropped page too).
import Foundation
import AppKit
import PDFKit
import PencilKit
import CoreText

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(got), want \(want)"); failures += 1 }
}

let lines = [
    "Spatial transcriptomics maps gene expression in tissue sections.",
    "We measured expression across the whole section at high resolution.",
    "The second line of the passage ends here, after a few more words.",
    "A last line that nobody highlights.",
]
let page2Lines = ["The second page has a sentence of its own to highlight."]

/// A two-page PDF with real text (CoreText), so PDFKit can find passages in it.
func makePDF() -> Data {
    let data = NSMutableData()
    var box = CGRect(x: 0, y: 0, width: 612, height: 792)
    let ctx = CGContext(consumer: CGDataConsumer(data: data)!, mediaBox: &box, nil)!
    let font = CTFontCreateWithName("Helvetica" as CFString, 12, nil)
    for page in [lines, page2Lines] {
        ctx.beginPDFPage(nil)
        for (i, l) in page.enumerated() {
            let s = NSAttributedString(string: l, attributes: [.font: font])
            ctx.textPosition = CGPoint(x: 72, y: 700 - CGFloat(i) * 20)
            CTLineDraw(CTLineCreateWithAttributedString(s), ctx)
        }
        ctx.endPDFPage()
    }
    ctx.closePDF()
    // the second page cropped and turned a quarter (as scans and landscape tables are)
    let doc = PDFDocument(data: data as Data)!
    let p2 = doc.page(at: 1)!
    p2.setBounds(CGRect(x: 36, y: 100, width: 540, height: 680), for: .cropBox)
    p2.rotation = 90
    return doc.dataRepresentation()!
}

func stroke(_ from: CGPoint, _ to: CGPoint, color: NSColor = .red, ink: PKInk.InkType = .pen, width: CGFloat = 4) -> PKStroke {
    let n = 8
    let pts = (0...n).map { k -> PKStrokePoint in
        let t = CGFloat(k) / CGFloat(n)
        return PKStrokePoint(location: CGPoint(x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t), timeOffset: Double(k) * 0.02,
                             size: CGSize(width: width, height: width), opacity: 1, force: 1, azimuth: 0, altitude: .pi / 2)
    }
    return PKStroke(ink: PKInk(ink, color: color), path: PKStrokePath(controlPoints: pts, creationDate: Date()))
}

/// The page drawn as shown (crop box, rotation), 1 pixel a point: RGBA rows from the top.
func render(_ page: PDFPage) -> (w: Int, h: Int, px: [UInt8]) {
    let b = page.bounds(for: .cropBox).size
    let shown = page.rotation % 180 == 0 ? b : CGSize(width: b.height, height: b.width)
    let w = Int(shown.width), h = Int(shown.height)
    var px = [UInt8](repeating: 0, count: w * h * 4)
    px.withUnsafeMutableBytes { buf in
        let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.setFillColor(.white); ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        page.draw(with: .cropBox, to: ctx)
    }
    return (w, h, px)
}

func pixel(_ r: (w: Int, h: Int, px: [UInt8]), _ x: Int, _ y: Int) -> (Int, Int, Int) {
    let i = (y * r.w + x) * 4
    return (Int(r.px[i]), Int(r.px[i + 1]), Int(r.px[i + 2]))
}
func isRed(_ p: (Int, Int, Int)) -> Bool { p.0 > 180 && p.1 < 110 && p.2 < 110 }
func isWhite(_ p: (Int, Int, Int)) -> Bool { p.0 > 240 && p.1 > 240 && p.2 > 240 }
/// Somewhere in the rectangle (as shown, from the top left) the highlight's yellow shows.
func hasYellow(_ r: (w: Int, h: Int, px: [UInt8]), _ rect: CGRect) -> Bool {
    for y in Int(rect.minY)..<Int(rect.maxY) { for x in Int(rect.minX)..<Int(rect.maxX) {
        let p = pixel(r, x, y)
        if p.0 > 200 && p.1 > 160 && p.2 < 140 { return true }
    } }
    return false
}

func annotations(_ page: PDFPage, _ type: String) -> [PDFAnnotation] { page.annotations.filter { $0.type == type } }

@main
struct Main {
    static func main() {
        let pdf = makePDF()
        let yellow = CGColor(srgbRed: 0.98, green: 0.83, blue: 0.30, alpha: 1)

        // highlights: over two lines with a note, on the rotated page, one by its spans, one not in the PDF
        let twoLines = AnnotatedPDF.Mark(passage: .init(quote: "at high resolution. The second line of the passage",
                                                         prefix: "expression across the whole section ", suffix: " ends here"),
                                          color: yellow, note: "Check the resolution claim")
        let onPage2 = AnnotatedPDF.Mark(passage: .init(quote: "a sentence of its own"), color: yellow)
        let doc0 = PDFDocument(data: pdf)!
        let start = ((doc0.page(at: 0)!.string ?? "") as NSString).range(of: "Spatial transcriptomics").location
        let bySpans = AnnotatedPDF.Mark(passage: .init(quote: "Spatial transcriptomics", spans: "[[0,\(start),23]]"), color: yellow)
        let missing = AnnotatedPDF.Mark(passage: .init(quote: "a sentence that is in no page of this PDF"), color: yellow, note: "lost")

        // ink: a line across page 1, one on the rotated page 2, and a stroke a pixel eraser cut in two
        var cut = stroke(CGPoint(x: 100, y: 300), CGPoint(x: 300, y: 300))
        let mask = NSBezierPath(rect: CGRect(x: 90, y: 280, width: 60, height: 40))   // keeps 100…150
        mask.append(NSBezierPath(rect: CGRect(x: 250, y: 280, width: 60, height: 40)))   // and 250…300
        cut.mask = mask
        let ink: [Int: PKDrawing] = [
            0: PKDrawing(strokes: [stroke(CGPoint(x: 100, y: 500), CGPoint(x: 300, y: 500)), cut,
                                   stroke(CGPoint(x: 100, y: 560), CGPoint(x: 300, y: 560), color: .yellow, ink: .marker, width: 14)]),
            1: PKDrawing(strokes: [stroke(CGPoint(x: 60, y: 80), CGPoint(x: 260, y: 80))]),
            7: PKDrawing(strokes: [stroke(CGPoint(x: 1, y: 1), CGPoint(x: 9, y: 9))]),   // no such page: left out
        ]

        guard case .success(let (data, summary)) = AnnotatedPDF.make(pdf: pdf, marks: [twoLines, onPage2, bySpans, missing],
                                                                     paperNotes: ["A note on the whole paper", "  "], ink: ink) else {
            print("FAIL the annotated PDF wasn't made"); exit(1)
        }
        check(summary.highlights, 3, "highlights written")
        check(summary.notFound, 1, "a highlight not in the PDF is counted, not written")
        check(summary.notes, 2, "the highlight's note and the paper's note (a blank one left out)")
        check(summary.strokes, 4, "strokes written")
        check(summary.inkPages, 2, "pages with ink")

        guard let out = PDFDocument(data: data), out.pageCount == 2 else { print("FAIL the written PDF doesn't open"); exit(1) }
        let p1 = out.page(at: 0)!, p2 = out.page(at: 1)!
        // the account's name isn't written into the shared PDF as the annotations' author
        check((p1.annotations + p2.annotations).compactMap(\.userName).filter { !$0.isEmpty }, [], "annotations without an author")
        check(data.range(of: Data(NSFullUserName().utf8)) == nil, true, "the account's full name isn't in the PDF")
        // the text is still the PDF's own
        check(p1.string?.contains("Spatial transcriptomics maps gene expression") ?? false, true, "the page's text is kept")
        check(p2.rotation, 90, "the page's rotation is kept")

        let h1 = annotations(p1, "Highlight")
        check(h1.count, 2, "page 1: the two-line highlight and the one placed by its spans, each one annotation")
        let noted = h1.first { $0.contents == "Check the resolution claim" }
        check(noted != nil, true, "the note is the highlight's text")
        check((noted?.quadrilateralPoints?.count ?? 0), 8, "the two-line highlight has a quadrilateral for each line")
        check(annotations(p1, "Text").first?.contents, "A note on the whole paper", "the paper's note is a note on page 1")
        check(annotations(p2, "Highlight").count, 1, "page 2's highlight")
        check(annotations(p1, "Ink").count, 4, "page 1: a line, the cut stroke's two parts, the marker")
        check(annotations(p2, "Ink").count, 1, "page 2: its line")
        check(p1.annotations.contains { $0.contents == "lost" }, false, "the highlight not found isn't written")

        // where things are drawn, on the page as shown
        let r1 = render(p1)
        check(isRed(pixel(r1, 200, 500)), true, "page 1's line is where it was drawn")
        check(isWhite(pixel(r1, 200, 520)), true, "and not below it")
        check(isRed(pixel(r1, 125, 300)), true, "the cut stroke's first part is drawn")
        check(isWhite(pixel(r1, 200, 300)), true, "the erased middle isn't")
        check(isRed(pixel(r1, 275, 300)), true, "the cut stroke's second part is drawn")
        let m = pixel(r1, 200, 560)
        check(m.2 < 200 && m.0 > 200 && !isWhite(m), true, "the marker is drawn, see-through yellow")
        // the highlight over the lines of the passage (y of the lines from the top: 792 - 700 + 20·i)
        let sel = p1.selection(for: ((p1.string ?? "") as NSString).range(of: "The second line"))!
        let lb = sel.bounds(for: p1)
        check(hasYellow(r1, CGRect(x: lb.minX, y: 792 - lb.maxY, width: lb.width, height: lb.height)), true, "the highlight covers its second line")
        check(hasYellow(r1, CGRect(x: 72, y: 792 - 640 - 10, width: 300, height: 8)), false, "the line after it isn't highlighted")
        let we = p1.selection(for: ((p1.string ?? "") as NSString).range(of: "We measured"))!.bounds(for: p1)
        check(hasYellow(r1, CGRect(x: we.minX, y: 792 - we.maxY, width: we.width, height: we.height)), false,
              "the start of the passage's first line, before the passage, isn't highlighted (each line drawn, not the bounds)")

        let r2 = render(p2)
        check((r2.w, r2.h) == (680, 540), true, "page 2 as shown is turned (\(r2.w)×\(r2.h))")
        check(isRed(pixel(r2, 160, 80)), true, "page 2's line is where it was drawn on the turned page")
        check(isWhite(pixel(r2, 160, 110)), true, "and not elsewhere")

        // the original PDF untouched, and a PDF that can't be read
        check(PDFDocument(data: pdf)!.page(at: 0)!.annotations.count, 0, "the library's PDF isn't changed")
        if case .failure(let f) = AnnotatedPDF.make(pdf: Data("not a pdf".utf8), marks: [], paperNotes: [], ink: [:]) {
            check(f, .unreadable, "not a PDF: unreadable")
        } else { check(false, true, "not a PDF: unreadable") }

        // the PDF is written for other apps: the annotations have their appearance in the file
        let text = String(decoding: data, as: UTF8.self)
        check(text.contains("/Ink"), true, "ink annotations in the file")
        check(text.contains("/Highlight"), true, "highlight annotations in the file")

        if let path = CommandLine.arguments.dropFirst().first { try? data.write(to: URL(fileURLWithPath: path)) }
        print(failures == 0 ? "all passed" : "\(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
