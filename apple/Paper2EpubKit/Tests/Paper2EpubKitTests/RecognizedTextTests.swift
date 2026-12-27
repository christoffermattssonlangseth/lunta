import XCTest
import PDFKit
import CoreText
@testable import Paper2EpubKit

/// Scanned PDFs: a PDF with no text layer is offered Recognize Text; the lines recognized (with
/// where they are) are read in place of the page's missing text, so the reading view is made from
/// them; and Vision reads a page drawn as a picture, Swedish letters too.
final class RecognizedTextTests: XCTestCase {

    /// The page's text, drawn into a picture, the picture the PDF's only content (a scan).
    static let paragraphs: [(String, CGFloat)] = [
        ("Lactate in the Cerebrospinal Fluid", 20),
        ("1 Introduction", 14),
        ("Lactate rises in the cerebrospinal fluid after a stroke and stays", 11),
        ("high for days. We measured it in forty patients and compared it", 11),
        ("with their recovery at three months.", 11),
        ("2 Methods", 14),
        ("Samples were taken on the first and the third day. Patienterna", 11),
        ("gav sitt samtycke och studien godkändes av etikprövningsnämnden.", 11),
    ]

    static func scannedPDF(pages: Int = 1, text: Bool = false) -> Data {
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 612, height: 792)
        let pdf = CGContext(consumer: CGDataConsumer(data: data as CFMutableData)!, mediaBox: &box, nil)!
        let scale: CGFloat = 150.0 / 72.0
        for _ in 0..<pages {
            // the page drawn at 150 dpi, black text on white
            let w = Int(612 * scale), h = Int(792 * scale)
            let bmp = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
            bmp.setFillColor(gray: 1, alpha: 1)
            bmp.fill(CGRect(x: 0, y: 0, width: w, height: h))
            bmp.scaleBy(x: scale, y: scale)
            var y: CGFloat = 90
            for (t, size) in paragraphs {
                let font = CTFontCreateWithName((size > 11 ? "Times-Bold" : "Times-Roman") as CFString, size, nil)
                let line = CTLineCreateWithAttributedString(NSAttributedString(string: t, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font]))
                if size > 11 { y += 10 }
                bmp.textPosition = CGPoint(x: 72, y: 792 - y)
                CTLineDraw(line, bmp)
                y += size * 1.45
            }
            let image = bmp.makeImage()!
            pdf.beginPDFPage(nil)
            pdf.draw(image, in: box)
            if text {
                let font = CTFontCreateWithName("Times-Roman" as CFString, 10, nil)
                let line = CTLineCreateWithAttributedString(NSAttributedString(string: String(repeating: "A page with its own text layer. ", count: 4),
                                                                               attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font]))
                pdf.textPosition = CGPoint(x: 72, y: 40)
                CTLineDraw(line, pdf)
            }
            pdf.endPDFPage()
        }
        pdf.closePDF()
        return data as Data
    }

    func testAScanNeedsTextRecognitionAndATextPDFDoesNot() {
        XCTAssertTrue(Paper2Epub.needsTextRecognition(PDFDocument(data: Self.scannedPDF(pages: 2))!))
        XCTAssertFalse(Paper2Epub.needsTextRecognition(PDFDocument(data: PDFTextTests.paperPDF(head: [("A Title", 18, true, 72, 100)]))!))
    }

    func testLinesOfTheTypicalHeightAreOneSize() {
        // body lines 12–14 pt tall (capitals, descenders), a heading 20 pt
        let s = PDFAnalyzer.recognizedSizes([12, 13.5, 12.5, 14, 20, 12])
        XCTAssertEqual(Set([s[0], s[1], s[2], s[3], s[5]]).count, 1)
        XCTAssertGreaterThan(s[4], s[0] + 3)
        XCTAssertEqual(PDFAnalyzer.recognizedSizes([]), [])
    }

    /// Lines given as recognized (no Vision): the reading view has their text, the heading as a heading.
    func testRecognizedLinesMakeTheReadingView() async throws {
        var lines: [RecognizedLine] = []
        var y = 90.0
        for (t, size) in Self.paragraphs {
            if size > 11 { y += 10 }
            let width = Double(t.count) * size * 0.45
            lines.append(RecognizedLine(text: t, x0: 72, y0: y - size * 0.8, x1: 72 + width, y1: y + size * 0.25))
            y += size * 1.45
        }
        let pages = [0: RecognizedPage(width: 612, height: 792, lines: lines)]
        let book = try await Paper2Epub.$recognizedText.withValue(pages) {
            try await PDFBook.build(Self.scannedPDF(), meta: PaperMeta(), log: { _ in })
        }
        let html = book.chapters.map(\.html).joined()
        XCTAssertTrue(html.contains("We measured it in forty patients"), html)
        XCTAssertTrue(html.contains("godkändes"), html)
        XCTAssertTrue(html.range(of: #"<h\d[^>]*>[^<]*Methods"#, options: .regularExpression) != nil, html)
        XCTAssertEqual(book.meta.title, "Lactate in the Cerebrospinal Fluid")
        // without them, no text at all
        do {
            _ = try await PDFBook.build(Self.scannedPDF(), meta: PaperMeta(), log: { _ in })
            XCTFail("a scan without recognized text has no reading view")
        } catch {}
    }

    /// A page with a text layer keeps its own text; recognized lines are for pages without.
    func testAPageWithTextKeepsIt() {
        let doc = PDFDocument(data: Self.scannedPDF(text: true))!
        XCTAssertFalse(PDFAnalyzer.lacksText(doc.page(at: 0)!))
        XCTAssertTrue(PDFAnalyzer.lacksText(PDFDocument(data: Self.scannedPDF())!.page(at: 0)!))
    }

    /// Vision reads the scanned page, with each line where it is drawn, and the reading view follows.
    func testVisionReadsAScannedPage() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("scan-\(UUID()).pdf")
        try Self.scannedPDF(pages: 2).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        var seen: [Int] = []
        let pages = try await TextRecognizer.recognize(url) { done, _ in seen.append(done) }
        XCTAssertEqual(seen, [1, 2])
        XCTAssertEqual(pages.keys.sorted(), [0, 1])
        let lines = pages[0]!.lines
        let all = lines.map(\.text).joined(separator: "\n")
        XCTAssertTrue(all.contains("Introduction"), all)
        XCTAssertTrue(all.contains("forty patients"), all)
        XCTAssertTrue(all.contains("etikprövningsnämnden") || all.contains("godkändes"), all)
        // where: the heading near the top, at the left margin
        let head = try XCTUnwrap(lines.first { $0.text.contains("Introduction") })
        XCTAssertEqual(head.x0, 72, accuracy: 6)
        XCTAssertTrue(head.y0 > 90 && head.y1 < 160, "\(head)")
        let book = try await Paper2Epub.$recognizedText.withValue(pages) {
            try await PDFBook.build(Data(contentsOf: url), meta: PaperMeta(), log: { _ in })
        }
        XCTAssertTrue(book.chapters.map(\.html).joined().contains("forty patients"))
    }
}
