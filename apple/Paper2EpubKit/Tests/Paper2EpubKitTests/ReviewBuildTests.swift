import CoreGraphics
import ImageIO
import XCTest
@testable import Paper2EpubKit

/// A journal's review build, laid out as Editorial Manager makes them: the submission's form (in a ruled
/// table), the manuscript under its banner ("Manuscript" / "Click here to view linked References"),
/// double-spaced, its figure legends in the text; the figures one to a page under the banner of their
/// file ("Figure" / "Click here to access/download;Figure;Figures.pdf"), the first labelled "Figure 1"
/// at the foot of the page, its panels far apart, the second with no label; a declaration form. The
/// legends' titles run onto a second line. The same PDF as the core's `pdfium_review_build_figures_with_their_legends`.
final class ReviewBuildTests: XCTestCase {

    static let body = "Boxes are everywhere in science and their careful study rewards the patient reader with "
        + "insight into containers of every kind, from cardboard to the abstract sets used by mathematicians, and we "
        + "describe here a few simple experiments with grey rectangles drawn on a page, measured by a ruler and "
        + "recorded in a notebook for later analysis by the authors (Figure 1), who are grateful to everyone who "
        + "helped with the boxes during the long winter months of this year and the next (Figure 2)."
    static let legend1 = ["Figure 1. Two boxes side by side over", "a wide one.", "(A) The left box. (B) The right box. (C) The wide box below them."]
    static let legend2 = ["Figure 2. One narrow box over a wide", "one.", "(A) The narrow box. (B) The wide box, drawn last."]

    /// The form and the declaration are left out and the banners go, the title is the manuscript's, and
    /// each figure page is one figure, all of the page but the banner, numbered by its label or its place,
    /// where its legend is in the text with all of it as its caption.
    func testFiguresGoWithTheirLegends() async throws {
        let book = try await PDFBook.build(Self.reviewPDF(), meta: PaperMeta(), log: { _ in })
        let html = book.chapters.map(\.html).joined()
        XCTAssertEqual(book.meta.title, "A Tiny Paper Under Review")
        for t in ["Manuscript Number", "Article Type", "Click here", "access/download", "DECLARATION", "competing interests"] {
            XCTAssertFalse(html.contains(t) || book.meta.affiliationsHTML.contains(t), "\(t): \(html)")
        }
        let figs = book.images.filter { !$0.fileName.contains("cover") }
        XCTAssertEqual(figs.count, 2, figs.map(\.fileName).joined(separator: ", "))
        func figure(_ n: Int) -> (image: String, caption: String) {
            let parts = html.components(separatedBy: "<figure>")
            guard parts.count > n else { return ("", "") }
            let f = parts[n]
            let img = f.components(separatedBy: "src=\"../images/").dropFirst().first?.components(separatedBy: "\"").first ?? ""
            let cap = f.components(separatedBy: "<figcaption>").dropFirst().first?.components(separatedBy: "</figcaption>").first ?? ""
            return (img, cap)
        }
        let (img1, cap1) = figure(1), (img2, cap2) = figure(2)
        XCTAssertTrue(img1.hasPrefix("p3-") && img2.hasPrefix("p4-"), "\(img1) \(img2)")
        // (the titles in bold)
        func plain(_ s: String) -> String { s.replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression) }
        XCTAssertTrue(cap1.hasPrefix("<strong>Figure 1."), cap1)
        XCTAssertEqual(plain(cap1), Self.legend1.joined(separator: " "))
        XCTAssertEqual(plain(cap2), Self.legend2.joined(separator: " "))
        XCTAssertTrue(html.contains("alt=\"Figure 1\"") && html.contains("alt=\"Figure 2\""), html)
        // (in the legends' place, and nothing else of them left in the text)
        XCTAssertLessThan(html.range(of: "Figure legends")!.lowerBound, html.range(of: "<figure>")!.lowerBound)
        XCTAssertEqual(html.components(separatedBy: "The left box").count, 2, html)
        XCTAssertFalse(html.contains(">Figure 1<"), "the page's label is no caption: \(html)")
        // Figure 1 is all of its page: panels A and B and, far below them, C (490 × 656 pt with its letters)
        let data = try XCTUnwrap(figs.first { $0.fileName == img1 }?.data)
        let src = try XCTUnwrap(CGImageSourceCreateWithData(data as CFData, nil))
        let img = try XCTUnwrap(CGImageSourceCreateImageAtIndex(src, 0, nil))
        XCTAssertGreaterThan(Double(img.height) / Double(img.width), 1.25, "\(img.width) × \(img.height)")
    }

    func testBannersFormsAndFilesThatAreNotThePaper() {
        func l(_ t: String, _ x: CGFloat, _ y: CGFloat) -> PLine {
            PLine(text: t, bbox: R(x0: x, y0: y, x1: x + 4.7 * CGFloat(t.count), y1: y + 11.3), size: 9.4, bold: 0, math: 0,
                  spans: [Span(text: t)], page: 0)
        }
        let form = [l("Manuscript Number:", 50, 120), l("Full Title: A Paper", 50, 160), l("Order of Authors:", 50, 200)]
        XCTAssertTrue(PDFAnalyzer.isFormPage(form))
        XCTAssertFalse(PDFAnalyzer.isFormPage([l("Abstract: we study boxes", 50, 100), l("Keywords: boxes", 50, 120)]))
        let b = PDFAnalyzer.reviewBanner([l("Figure", 5, 4.7), l("Click here to", 306, 4.7), l("access/download;Figure;Figure3.tif", 306, 14.7)],
                                         width: 612, height: 792, review: false)
        XCTAssertEqual(b?.item, "Figure")
        XCTAssertEqual(b?.file, "Figure3.tif")
        XCTAssertNil(PDFAnalyzer.reviewBanner([l("Table S1", 5, 4.7)], width: 612, height: 792, review: false))
        XCTAssertEqual(PDFAnalyzer.reviewBanner([l("Table S1", 5, 4.7)], width: 612, height: 792, review: true)?.item, "Table S1")
        for item in ["Cover Letter", "Response to Reviewers", "Declaration of Interests form", "Reporting summary"] {
            XCTAssertTrue(PDFAnalyzer.notThePaper(item), item)
        }
        for item in ["Manuscript", "Figure", "Supplemental figure", "Table S1"] { XCTAssertFalse(PDFAnalyzer.notThePaper(item), item) }
        XCTAssertEqual(PDFAnalyzer.figureItem("Figure 3"), false)
        XCTAssertEqual(PDFAnalyzer.figureItem("Supplemental figure"), true)
        XCTAssertNil(PDFAnalyzer.figureItem("Table S1"))
        XCTAssertEqual(PDFAnalyzer.figurePageLabel("Figure 4"), "Figure 4")
        XCTAssertNil(PDFAnalyzer.figurePageLabel("Figure 4. Boxes"))
        XCTAssertTrue(PDFAnalyzer.ownLegend("Figure S1. Experimental design"))
        XCTAssertFalse(PDFAnalyzer.ownLegend("Figure 1"))
    }

    static func reviewPDF() -> Data {
        // (`top`: the top of the line's type, from the top of the page)
        func t(_ font: String, _ size: Double, _ x: Double, _ top: Double, _ s: String) -> String {
            "BT /\(font) \(size) Tf \(x) \(792 - top - size) Td (\(s)) Tj ET\n"
        }
        func num(_ v: Double) -> String { v == v.rounded() ? String(Int(v)) : String(v) }
        var form = t("F1", 16, 280, 40, "Journal of Tests") + t("F2", 12, 250, 88, "--Manuscript Draft--")
        let rows = [("Manuscript Number:", ""), ("Full Title:", "A Tiny Paper Under Review"), ("Article Type:", "Research Article"),
                    ("Keywords:", "boxes; rectangles"), ("Order of Authors:", "Ada Lovelace"), ("Abstract:", "We describe boxes drawn on a page.")]
        for (i, (k, v)) in rows.enumerated() {
            let top = 120 + 40 * Double(i)
            form += t("F2", 10, 50, top, k) + t("F2", 10, 190, top, v)
            form += "0.5 w 44 \(num(792 - top - 20)) m 568 \(num(792 - top - 20)) l S\n"
        }
        form += "0.5 w 44 412 524 280 re S 180 412 m 180 692 l S\n"
        func banner(_ item: String, _ right: [String]) -> String {
            t("F2", 9.4, 5, 4.7, item) + right.enumerated().map { t("F2", 9.4, 306, 4.7 + 10 * Double($0), $1) }.joined()
        }
        var lines: [String] = [""]
        for w in body.split(separator: " ") {
            if !lines[lines.count - 1].isEmpty && lines[lines.count - 1].count + 1 + w.count > 80 { lines.append(String(w)) }
            else { lines[lines.count - 1] += (lines[lines.count - 1].isEmpty ? "" : " ") + w }
        }
        var ms = banner("Manuscript", ["Click here to view linked References"]) + t("F1", 16, 160, 80, "A Tiny Paper Under Review")
            + t("F2", 12, 210, 120, "Ada Lovelace and Alan Turing") + t("F1", 12, 72, 170, "Introduction")
        for (i, l) in lines.enumerated() { ms += t("F2", 12, 72, 200 + 21 * Double(i), l) }
        for (i, l) in lines.enumerated() { ms += t("F2", 12, 72, 420 + 21 * Double(i), l) }
        var legends = t("F1", 12, 72, 72, "Figure legends")
        for (k, leg) in [legend1, legend2].enumerated() {
            // (the title in bold on two lines, the rest in roman)
            let top = 110 + 110 * Double(k)
            legends += t("F1", 12, 72, top, leg[0]) + t("F1", 12, 72, top + 21, leg[1]) + t("F2", 12, 72, top + 42, leg[2])
        }
        legends += t("F1", 12, 72, 360, "References") + t("F2", 12, 72, 390, "1. Someone. A paper about boxes. Journal of Boxes 2020.")
        func rect(_ g: Double, _ x0: Double, _ top: Double, _ x1: Double, _ bottom: Double) -> String {
            "\(num(g)) g \(num(x0)) \(num(792 - bottom)) \(num(x1 - x0)) \(num(bottom - top)) re f 0 g\n"
        }
        let fig1 = banner("Figure", ["Click here to", "access/download;Figure;Figures.pdf"])
            + rect(0.4, 60, 60, 300, 300) + rect(0.7, 320, 60, 550, 300) + rect(0.5, 60, 520, 550, 700)
            + t("F1", 12, 62, 44, "A") + t("F1", 12, 322, 44, "B") + t("F1", 12, 62, 504, "C") + t("F1", 10, 528, 757, "Figure 1")
        let fig2 = rect(0.3, 150, 60, 460, 380) + rect(0.6, 60, 400, 550, 720) + t("F1", 12, 62, 44, "A")
        let decl = banner("Declaration of Interests form", []) + t("F1", 14, 72, 70, "DECLARATION OF INTERESTS FORM")
            + t("F2", 12, 72, 110, "Please declare any competing interests of the authors on this form.")
        let contents = [form, ms, legends, fig1, fig2, decl]
        // objects: 1 catalog, 2 pages, 3–4 fonts, then each page and its content
        let pageRefs = contents.indices.map { "\(5 + 2 * $0) 0 R" }.joined(separator: " ")
        var objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [\(pageRefs)] /Count \(contents.count) >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>",
        ]
        for (i, c) in contents.enumerated() {
            objects.append("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> "
                           + "/Contents \(6 + 2 * i) 0 R >>")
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
