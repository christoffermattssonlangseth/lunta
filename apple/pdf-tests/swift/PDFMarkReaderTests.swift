// Test driver for apple/Shared/PDFMarkReader.swift (run by pdf-marks.test.js): a PDF with text in
// two columns and other apps' annotations (a highlight with a comment and a reply, a loose
// underline, a sticky note, a link, Lunta's own drawn highlight), written and opened again with
// PDFKit as a PDF from another app would be, then read for Import Highlights from PDF.
import Foundation
import AppKit
import PDFKit
import CoreText

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(got), want \(want)"); failures += 1 }
}

let left = ["The cells were counted by two blinded observers.", "Sections were cut at forty microns."]
let right = ["A column beside it, never marked."]

func makePDF() -> Data {
    let data = NSMutableData()
    var box = CGRect(x: 0, y: 0, width: 612, height: 792)
    let ctx = CGContext(consumer: CGDataConsumer(data: data)!, mediaBox: &box, nil)!
    let font = CTFontCreateWithName("Helvetica" as CFString, 11, nil)
    ctx.beginPDFPage(nil)
    for (col, x) in [(left, 72.0), (right, 340.0)] {
        for (i, l) in col.enumerated() {
            ctx.textPosition = CGPoint(x: x, y: 700 - Double(i) * 14)
            CTLineDraw(CTLineCreateWithAttributedString(NSAttributedString(string: l, attributes: [.font: font])), ctx)
        }
    }
    ctx.endPDFPage()
    ctx.closePDF()
    return data as Data
}

/// A one-page PDF as another app writes it: a line of Helvetica and these annotation dictionaries
/// (objects 6, 7, …).
func rawPDF(_ annots: [String]) -> Data {
    let content = "BT /F1 11 Tf 72 700 Td (The cells were counted by two blinded observers.) Tj ET"
    var objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [4 0 R] /Count 1 >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R /Annots [" +
            annots.indices.map { "\($0 + 6) 0 R" }.joined(separator: " ") + "] >>",
        "<< /Length \(content.utf8.count) >>\nstream\n\(content)\nendstream",
    ]
    objs += annots
    var out = "%PDF-1.7\n"
    var offsets: [Int] = []
    for (i, o) in objs.enumerated() {
        offsets.append(out.utf8.count)
        out += "\(i + 1) 0 obj\n\(o)\nendobj\n"
    }
    let x = out.utf8.count
    out += "xref\n0 \(objs.count + 1)\n0000000000 65535 f \n"
    for o in offsets { out += String(format: "%010d 00000 n \n", o) }
    out += "trailer\n<< /Size \(objs.count + 1) /Root 1 0 R >>\nstartxref\n\(x)\n%%EOF\n"
    return Data(out.utf8)
}

/// A text mark over these words of the page, its quadrilaterals made larger by `loose` points
/// (as some apps write them, over the lines' gaps) and reaching `toX` when given.
func mark(_ type: PDFAnnotationSubtype, _ words: String, on page: PDFPage, loose: CGFloat = 0, toX: CGFloat? = nil) -> PDFAnnotation {
    let r = ((page.string ?? "") as NSString).range(of: words)
    var lines = page.selection(for: r)!.selectionsByLine().map { $0.bounds(for: page).insetBy(dx: 0, dy: -loose) }
    if let toX { lines = lines.map { CGRect(x: $0.minX, y: $0.minY, width: toX - $0.minX, height: $0.height) } }
    var bounds = lines[0]
    for l in lines.dropFirst() { bounds = bounds.union(l) }
    let a = PDFAnnotation(bounds: bounds, forType: type, withProperties: nil)
    var quads: [NSValue] = []
    for l in lines {
        let o = l.offsetBy(dx: -bounds.minX, dy: -bounds.minY)
        quads += [CGPoint(x: o.minX, y: o.maxY), CGPoint(x: o.maxX, y: o.maxY), CGPoint(x: o.minX, y: o.minY), CGPoint(x: o.maxX, y: o.minY)].map { NSValue(point: $0) }
    }
    a.quadrilateralPoints = quads
    return a
}

@main
struct Driver {
    static func main() {
        check(PDFMarkReader.key(page: 3, kind: "highlight", name: "", rect: CGRect(x: 72, y: 699.6, width: 229.4, height: 13.6)),
              "p3/highlight/72,700,301,713", "key from the rectangle, as the core's mark_key makes it")
        check(PDFMarkReader.joinBrokenWords("obser- vers and A - b"), "observers and A - b", "a word broken over two lines joined")

        let doc = PDFDocument(data: makePDF())!
        let page = doc.page(at: 0)!
        let hl = mark(.highlight, "counted by two blinded", on: page)
        hl.color = NSColor(srgbRed: 1, green: 0.85, blue: 0, alpha: 1)
        hl.contents = "Which marker?"
        hl.userName = "Ann"
        hl.setValue("hl-1", forAnnotationKey: .name)
        hl.modificationDate = Date(timeIntervalSince1970: 1_614_954_600)
        page.addAnnotation(hl)
        // loose by 5 points over and under the line, and as far as the column beside it
        let ul = mark(.underline, "Sections were cut", on: page, loose: 5, toX: 330)
        ul.color = NSColor(srgbRed: 0.1, green: 0.8, blue: 0.2, alpha: 1)
        page.addAnnotation(ul)
        let sticky = PDFAnnotation(bounds: CGRect(x: 20, y: 600, width: 20, height: 20), forType: .text, withProperties: nil)
        sticky.contents = "Check the scale bar"
        sticky.setValue("n-1", forAnnotationKey: .name)
        page.addAnnotation(sticky)
        page.addAnnotation(PDFAnnotation(bounds: CGRect(x: 72, y: 600, width: 100, height: 12), forType: .link, withProperties: nil))
        let own = mark(.highlight, "Sections", on: page)
        own.userName = "lunta:abc"
        page.addAnnotation(own)

        // written and opened again, as a PDF made in another app comes to Lunta
        guard let data = doc.dataRepresentation(), let back = PDFDocument(data: data) else { print("FAIL not written"); exit(1) }
        let marks = PDFMarkReader.read(back)
        check(marks.map(\.kind), ["highlight", "underline", "note"], "the marks, in order (no link, not Lunta's own)")
        guard marks.count == 3 else { print("\(failures + 1) failed"); exit(1) }
        let h = marks[0], u = marks[1]
        check(h.key, "p0/nm:hl-1", "a named mark's key")
        check(h.quote, "counted by two blinded", "the highlight's words")
        check([h.note, h.author, h.color, h.date], ["Which marker?", "Ann", "#ffd900", "D:20210305143000Z"], "comment, author, colour, date")
        check(h.prefix.hasSuffix("The cells were"), true, "the words before it")
        check(h.suffix.hasPrefix("observers."), true, "the words after it")
        let text = (back.page(at: 0)!.string ?? "") as NSString
        let at = text.range(of: "counted by two blinded")
        check(h.spans, "[[0,\(at.location),\(at.length)]]", "where the words are on the page")
        check(u.quote, "Sections were cut at forty microns.", "a loose underline: its line's words only, not the line above or the column beside")
        check(u.key.hasPrefix("p0/underline/"), true, "an unnamed mark's key: its kind and rectangle")
        check(u.color, "#1acc33", "the underline's colour")
        check([marks[2].note, marks[2].key, marks[2].quote], ["Check the scale bar", "p0/nm:n-1", ""], "a sticky note")

        // a comment with a reply, as Acrobat writes it (PDFKit can't write /IRT)
        let acrobat = PDFDocument(data: rawPDF([
            "<< /Type /Annot /Subtype /Highlight /Rect [70 696 400 712] /QuadPoints [70 712 400 712 70 696 400 696] /C [1 1 0] /Contents (Which marker?) /T (Ann) /NM (hl-2) >>",
            "<< /Type /Annot /Subtype /Text /Rect [20 700 40 720] /Contents (DAPI, see methods) /T (Bo) /IRT 6 0 R >>",
        ]))!
        let am = PDFMarkReader.read(acrobat)
        check(am.map(\.kind), ["highlight", "note"], "Acrobat's comment and its reply")
        if am.count == 2 {
            check(am[0].quote, "The cells were counted by two blinded observers.", "the comment's words")
            check([am[1].note, am[1].author, am[1].replyTo], ["DAPI, see methods", "Bo", "p0/nm:hl-2"], "the reply, to the comment")
        }

        print(failures == 0 ? "all passed" : "\(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
