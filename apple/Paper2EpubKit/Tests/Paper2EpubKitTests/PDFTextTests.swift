import XCTest
import PDFKit
@testable import Paper2EpubKit

/// A paper's title and text as the reader sees them: the title is not the article type over it or a
/// journal's logo, nor the typesetter's file name; a running foot a little inside the margin goes, and
/// so does the licence's second half at the foot of the next column; the next column's heading on a
/// line's baseline is a line of its own; a word broken across a figure's text is one word.
final class PDFTextTests: XCTestCase {

    func testArticleTypesAndLogosAreNoTitles() {
        for t in ["Research Article", "Clinical Study", "Review", "Original Paper", "Reflections", "Case Report",
                  "crossm", "ecancermedicalscience", "Medicine®", "HHS Public Access"] {
            XCTAssertTrue(PDFAnalyzer.titleLabel(t, top: true), t)
        }
        for t in ["Sensitivity of Beech Trees to Global Change", "Attention Is All You Need", "Research Article Writing in Practice",
                  "单细胞空间转录组的整合分析方法"] {
            XCTAssertFalse(PDFAnalyzer.titleLabel(t, top: true), t)
        }
        // a title of one word under the masthead
        XCTAssertFalse(PDFAnalyzer.titleLabel("TriQuinoline", top: false))
    }

    func testTheTitleIsNotTheArticleTypeOrALogo() async throws {
        let cases: [([(String, CGFloat, Bool, CGFloat, CGFloat)], String)] = [
            ([("Research Article", 18, false, 51, 136), ("Sensitivity of Beech Trees to Global Change", 18, true, 51, 170)],
             "Sensitivity of Beech Trees to Global Change"),
            ([("crossm", 26, false, 505, 69), ("Hacking the Cell: Network Intrusion by E1A", 18, true, 42, 133)],
             "Hacking the Cell: Network Intrusion by E1A"),
            ([("Clinical Study", 18, false, 51, 136), ("Risk Factors at Birth for Brachial Plexus Injury", 18, false, 51, 158)],
             "Risk Factors at Birth for Brachial Plexus Injury"),
            ([("BMC Neurology", 24, true, 55, 35), ("Proceedings", 14, false, 55, 87),
              ("ADDME: Avoiding Drug Development Mistakes Early", 16, true, 55, 105)],
             "ADDME: Avoiding Drug Development Mistakes Early"),
            ([("ARTICLE", 14, false, 44, 129), ("TriQuinoline", 24, false, 44, 170)], "TriQuinoline"),
        ]
        for (head, title) in cases {
            do {
                let book = try await PDFBook.build(Self.paperPDF(head: head), meta: PaperMeta(), log: { _ in })
                XCTAssertEqual(book.meta.title, title)
            } catch {
                XCTFail("\(title): \(error)")
            }
        }
    }

    func testFileNamesAreNoTitles() {
        let doc = PDFDocument(data: Self.paperPDF(head: [("A Tiny Test Paper About Boxes", 18, true, 150, 80)]))!
        let an = PDFAnalyzer(doc: doc, log: { _ in })
        let paras = an.analyze()
        for junk in ["1471-2105-5-154.fm", "ppat.1000572 1..15", "Xia et al.indd", "jth_2525 910..917", "Microsoft Word - 100710.docx"] {
            doc.documentAttributes = [PDFDocumentAttribute.titleAttribute: junk]
            XCTAssertEqual(an.metaGuess(paras).title, "A Tiny Test Paper About Boxes", junk)
        }
        doc.documentAttributes = [PDFDocumentAttribute.titleAttribute: "Redox&#x02010;Responsive Dendrimer Nanogels"]
        XCTAssertEqual(an.metaGuess(paras).title, "Redox\u{2010}Responsive Dendrimer Nanogels")
    }

    func testRunningFeetALittleInsideTheMarginGo() async throws {
        let book = try await PDFBook.build(Self.paperPDF(head: [("A Tiny Test Paper About Boxes", 18, true, 150, 80)], pages: 5,
                                                          foot: "Journal of Applied Clinical Medical Physics, Vol. 5, No. 4, Fall 2004"),
                                           meta: PaperMeta(), log: { _ in })
        let all = book.chapters.map(\.html).joined()
        XCTAssertFalse(all.contains("Journal of Applied Clinical Medical Physics"), all)
        XCTAssertTrue(all.contains("sentence 3 of page 4"), all)
    }

    func testAHeadingBesideALineIsALineOfItsOwn() {
        // Helvetica 10 pt: "or even HIV (human" is 89.48 pt wide, from 72 to 161.48; the next column's heading
        // in 13 pt 1.4 em further on the same baseline
        let data = WordSpacingTests.pdf("BT /F1 10 Tf 72 700 Td (or even HIV \\(human) Tj ET BT /F1 13 Tf 180 700 Td (Experimental design) Tj ET "
            + "BT /F1 10 Tf 72 688 Td (immunodeficiency virus infection.) Tj ET")
        let an = PDFAnalyzer(doc: PDFDocument(data: data)!, log: { _ in })
        an.extract()
        let lines = an.pagesLines.joined().map { $0.text.trimmingCharacters(in: .whitespaces) }
        XCTAssertTrue(lines.contains("or even HIV (human"), "\(lines)")
        XCTAssertTrue(lines.contains("Experimental design"), "\(lines)")
        // and the paragraphs keep them apart
        let paras = PDFAnalyzer(doc: PDFDocument(data: data)!, log: { _ in }).analyze().map(\.text)
        XCTAssertFalse(paras.contains { $0.contains("(human Experimental") }, "\(paras)")
    }

    func testTheLicencesSecondHalfIsFrontMatter() {
        let t = "Attribution License (http://creativecommons.org/licenses/by/2.0), which permits unrestricted use, distribution, and reproduction in any medium, provided the original work is properly cited."
        XCTAssertTrue(PDFAnalyzer.frontFootnote(t, size: 7, body: 9, atFoot: false))
        XCTAssertFalse(PDFAnalyzer.frontFootnote("The attribution of the license was unclear in 2019.", size: 9, body: 9, atFoot: true))
    }

    func testAWordBrokenAcrossAFiguresTextIsJoined() {
        func p(_ t: String, _ page: Int, _ kind: Para.Kind = .text) -> Para {
            Para([PLine(text: t, bbox: R(x0: 72, y0: 100, x1: 500, y1: 110), size: 10, bold: 0, math: 0, spans: [Span(text: t)], page: page)],
                 page: page, kind: kind)
        }
        let merged = [
            p("Patients were told about the reason for the procedure, how it is done, its risks and its benefits, and possi-", 0),
            p("Figure 1", 1, .caption),
            p("Flow chart of the study design", 1),
            p("Flow chart of the study design: In the written group, patients read it first.", 1),
        ]
        XCTAssertEqual(PDFBook.brokenWordBefore(merged, p("bility of receiving a hypnotic drug.", 1)), 0)
        XCTAssertNil(PDFBook.brokenWordBefore(merged, p("Bility of receiving a hypnotic drug.", 1)))
        XCTAssertNil(PDFBook.brokenWordBefore(merged, p("bility of receiving a hypnotic drug.", 3)))
    }

    /// A one-column paper: the `head` lines (text, size, bold, x, y from the top) on the first page, then
    /// its first heading and paragraphs of body text; `foot` at 89% of every page's height.
    static func paperPDF(head: [(String, CGFloat, Bool, CGFloat, CGFloat)], pages: Int = 2, foot: String? = nil) -> Data {
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 612, height: 792)
        let ctx = CGContext(consumer: CGDataConsumer(data: data as CFMutableData)!, mediaBox: &box, nil)!
        func draw(_ s: String, _ f: CTFont, _ x: CGFloat, _ y: CGFloat) {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: s, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): f]))
            ctx.textPosition = CGPoint(x: x, y: 792 - y)
            CTLineDraw(line, ctx)
        }
        let body = CTFontCreateWithName("Times-Roman" as CFString, 10, nil)
        let small = CTFontCreateWithName("Times-Bold" as CFString, 8, nil)
        for pno in 0..<pages {
            ctx.beginPDFPage(nil)
            var y: CGFloat = 120
            if pno == 0 {
                for (t, size, bold, x, ty) in head {
                    draw(t, CTFontCreateWithName((bold ? "Times-Bold" : "Times-Roman") as CFString, size, nil), x, ty)
                }
                draw("1 Introduction", CTFontCreateWithName("Times-Bold" as CFString, 12, nil), 108, 280)
                y = 300
            }
            for par in 0..<3 {
                for k in 0..<6 {
                    draw(k == 5 ? "This is sentence \(k) of page \(pno), and it ends here." : "This is sentence \(k) of page \(pno) paragraph \(par), with words that run on to the margin",
                         body, 108, y)
                    y += 12
                }
                y += 8
            }
            if let foot { draw(foot, small, 108, 712) }
            ctx.endPDFPage()
        }
        ctx.closePDF()
        return data as Data
    }
}
