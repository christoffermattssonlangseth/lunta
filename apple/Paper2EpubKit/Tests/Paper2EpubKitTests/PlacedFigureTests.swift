import CoreGraphics
import ImageIO
import PDFKit
import XCTest
@testable import Paper2EpubKit

/// A preprint laid out as bioRxiv's KaroSpace (10.64898/2026.03.10.710790): the body text sits on white
/// bands (a Word paragraph with white shading), Fig. 1 fills a page with no caption, its caption heads
/// the next page above Fig. 2, a raster image placed with room for its own caption, which is drawn over
/// the image's white. The same PDF as the core's `pdfium_full_page_figure_and_white_shading`.
final class PlacedFigureTests: XCTestCase {

    static let body = "Most models in biology are built for a single task and trained on examples that someone has labelled by "
        + "hand, which takes a great deal of expert effort for every new question. A foundation model is trained "
        + "once on a broad collection of one kind of data and then adapted to many tasks with little extra training, "
        + "so that the costly part of the work is shared between laboratories and problems. The model learns a "
        + "numerical summary of each protein, cell or image that places similar inputs close together, and "
        + "researchers can use these summaries as inputs to familiar analyses or adapt the model to their own data "
        + "with a small set of examples they have outlined themselves. Such models do not remove the need for "
        + "validation: in careful comparisons they do not always beat simple baselines designed for one task, and "
        + "their predictions should be checked against established methods and confirmed by experiments before "
        + "anyone relies on them in practice for decisions about patients or the direction of a research programme. "
        + "A reasonable approach is to compare a foundation model with the methods already in use, to test it on "
        + "data that resemble the intended use, and to report how it was adapted so that others can repeat the work "
        + "and learn from its failures as well as from its successes over the coming years of rapid development."
    static let fig1 = ["Fig. 1 Boxes in grey across the whole page. a, Two boxes side by side, each drawn as a",
                       "vector rectangle in its own shade. b, One wide box below them, in a lighter shade of",
                       "grey, drawn last."]
    static let fig2 = ["Fig. 2 | A picture placed with room for its caption. a, The picture is a raster image that",
                       "reaches below this legend, which is drawn over its white margin. b, The legend must not",
                       "be part of the picture."]

    func testWhiteBandsAreNoFigureAndEachFigureHasItsCaption() async throws {
        let book = try await PDFBook.build(Self.placedPDF(), meta: PaperMeta(), log: { _ in })
        let html = book.chapters.map(\.html).joined()
        let text = html.replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
        XCTAssertTrue(text.contains(Self.body), text)
        XCTAssertEqual(book.images.filter { !$0.fileName.contains("cover") }.count, 2, book.images.map(\.fileName).joined(separator: ", "))
        func caption(_ image: String) -> String {
            guard let f = html.components(separatedBy: "<figure>").first(where: { $0.contains(image) }),
                  let c = f.components(separatedBy: "<figcaption>").dropFirst().first else { return "" }
            return c.components(separatedBy: "</figcaption>")[0]
        }
        XCTAssertEqual(caption("p3-figure1"), Self.fig1.joined(separator: " "), html)
        XCTAssertEqual(caption("p4-figure1"), Self.fig2.joined(separator: " "), html)
    }

    func testFiguresByLabelAreTheRightPicturesWithoutLegends() throws {
        let figs = PDFBook.figuresByLabel(Self.placedPDF(), log: { _ in })
        XCTAssertEqual(Set(figs.keys), ["fig 1", "fig 2"])
        XCTAssertTrue(figs["fig 1"]?.fileName.hasPrefix("p3-") == true, figs["fig 1"]?.fileName ?? "")
        XCTAssertTrue(figs["fig 2"]?.fileName.hasPrefix("p4-") == true, figs["fig 2"]?.fileName ?? "")
        // Fig. 2 is the picture above its legend: 480 × 476 pt (and 4 pt around), not the 592 pt of the image
        let src = try XCTUnwrap(CGImageSourceCreateWithData(figs["fig 2"]!.data as CFData, nil))
        let img = try XCTUnwrap(CGImageSourceCreateImageAtIndex(src, 0, nil))
        XCTAssertLessThan(Double(img.height) / Double(img.width), 1.02, "\(img.width) × \(img.height)")
    }

    /// Four pages: a title, the banded text, Fig. 1's shapes, Fig. 1's caption over Fig. 2's picture with
    /// Fig. 2's caption drawn over it.
    static func placedPDF() -> Data {
        func t(_ font: String, _ size: Double, _ x: Double, _ top: Double, _ s: String) -> String {
            "BT /\(font) \(size) Tf \(x) \(792 - top - size) Td (\(s)) Tj ET\n"
        }
        var lines: [String] = [""]
        for w in body.split(separator: " ") {
            if !lines[lines.count - 1].isEmpty && lines[lines.count - 1].count + 1 + w.count > 80 { lines.append(String(w)) }
            else { lines[lines.count - 1] += (lines[lines.count - 1].isEmpty ? "" : " ") + w }
        }
        let p0 = t("F1", 18, 72, 60, "A Tiny Test Paper About Placed Figures")
        var p1 = ""
        for (i, l) in lines.enumerated() {
            let top = 72 + 15 * Double(i)
            p1 += "1 1 1 rg 70 \(792 - top - 15) 460 15 re f 0 g\n" + t("F2", 11, 72, top + 2, l)
        }
        let p2 = "0.5 g 60 420 240 300 re f 0.3 g 310 420 240 300 re f 0.7 g 60 80 490 330 re f 0 g\n" + t("F1", 10, 62, 60, "a")
        let p3 = fig1.enumerated().map { t("F2", 9, 72, 72 + 12 * Double($0), $1) }.joined()
            + "q 480 0 0 592 59 68 cm /Im1 Do Q\n"
            + fig2.enumerated().map { t("F2", 9, 72, 608 + 12 * Double($0), $1) }.joined()
        let contents = [p0, p1, p2, p3]
        // objects: 1 catalog, 2 pages, 3–4 fonts, 5 image, then each page and its content
        let pageRefs = contents.indices.map { "\(6 + 2 * $0) 0 R" }.joined(separator: " ")
        var objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [\(pageRefs)] /Count \(contents.count) >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>",
            "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 "
                + "/Filter /ASCIIHexDecode /Length 9 >>\nstream\n4080C0FF>\nendstream",
        ]
        for (i, c) in contents.enumerated() {
            objects.append("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im1 5 0 R >> "
                           + "/Font << /F1 3 0 R /F2 4 0 R >> >> /Contents \(7 + 2 * i) 0 R >>")
            objects.append("<< /Length \(c.utf8.count) >>\nstream\n\(c)endstream")
        }
        var out = "%PDF-1.4\n"
        var offsets: [Int] = []
        for (i, o) in objects.enumerated() {
            offsets.append(out.utf8.count)
            out += "\(i + 1) 0 obj\n\(o)\nendobj\n"
        }
        let xref = out.utf8.count
        out += "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for o in offsets { out += String(format: "%010d 00000 n \n", o) }
        out += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
        return Data(out.utf8)
    }
}
