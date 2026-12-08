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

    /// SportRxiv's foot: in the body's type, at 84% of the page, the same words at the same height on
    /// every page. It goes; the text stays.
    func testAFootInBodyTypeAtTheSameHeightGoes() async throws {
        let book = try await PDFBook.build(Self.paperPDF(head: [("A Tiny Test Paper About Boxes", 18, true, 150, 80)], pages: 5,
                                                          foot: "SportRxiv is free to access, but not to run. Please consider",
                                                          footY: 668, footInBody: true),
                                           meta: PaperMeta(), log: { _ in })
        let all = book.chapters.map(\.html).joined()
        XCTAssertFalse(all.contains("free to access"), all)
        XCTAssertTrue(all.contains("sentence 3 of page 4"), all)
    }

    /// NEJM's "Methods" in spaced capitals, with a space a tenth of an em wide inside the word: one
    /// word. A word space in a heading stays.
    func testANarrowSpaceInsideAHeadingWordGoes() {
        // Helvetica's space is 0.278 em (2.9 pt at 10.5 pt); 1.7 pt less character spacing on it: 1.2 pt
        let data = WordSpacingTests.pdf("BT /F1 10.5 Tf 135 600 Td (Me) Tj -1.7 Tc ( ) Tj 0 Tc (thods) Tj ET "
            + "BT /F1 9 Tf 62 580 Td (Study Design) Tj ET")
        let an = PDFAnalyzer(doc: PDFDocument(data: data)!, log: { _ in })
        an.extract()
        let lines = an.pagesLines.joined().map { $0.text.trimmingCharacters(in: .whitespaces) }
        XCTAssertTrue(lines.contains("Methods"), "\(lines)")
        XCTAssertTrue(lines.contains("Study Design"), "\(lines)")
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

    func testDetachedFigureLabelsDoNotJoinBodyParagraphs() {
        func p(_ text: String, _ page: Int, _ size: CGFloat = 10, _ kind: Para.Kind = .text, y: CGFloat = 100) -> Para {
            let line = PLine(text: text, bbox: R(x0: 72, y0: y, x1: 500, y1: y + 10), size: size,
                             bold: 0, math: 0, spans: [Span(text: text)], page: page)
            return Para([line], page: page, kind: kind)
        }
        let panels = p("d", 1)
        panels.lines += p("e", 1, y: 120).lines + p("f", 1, y: 140).lines
        let paras = [
            p("The cells were measured at a", 0),
            p("Figure 1. Measurements of", 1, 8, .caption),
            p("cells in culture.", 1, 8, y: 110),
            p("(A) Measured fluorescence.", 1, 8),
            panels,
            p("npg", 1),
            p("range of temperatures.", 2),
            p("The summation stops at", 4),
            p("k", 4, y: 112),
            p("Mitochondrial metabolism is central to", 5),
            p("Key", 5, 8, y: 500),
            p("astrocytes and glia.", 6),
        ]
        XCTAssertEqual(PDFBook.mergeContinuations(paras).map(\.text), [
            "The cells were measured at a range of temperatures.",
            "Figure 1. Measurements of cells in culture.", "(A) Measured fluorescence.", "d e f", "npg", "The summation stops at k",
            "Mitochondrial metabolism is central to astrocytes and glia.", "Key",
        ])
    }

    /// A one-column paper: the `head` lines (text, size, bold, x, y from the top) on the first page, then
    /// its first heading and paragraphs of body text; `foot` at 89% of every page's height.
    /// `footY`, `footInBody`: where the foot is drawn, and in the body's type rather than small bold.
    static func paperPDF(head: [(String, CGFloat, Bool, CGFloat, CGFloat)], pages: Int = 2, foot: String? = nil,
                         footY: CGFloat = 712, footInBody: Bool = false) -> Data {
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
            if let foot { draw(foot, footInBody ? body : small, 108, footY) }
            ctx.endPDFPage()
        }
        ctx.closePDF()
        return data as Data
    }

    /// A manuscript's page as a word processor writes it (12 pt, lines 20.7 pt apart, each run placed on
    /// its own; the same page as the core's `wrapped_pdf`): a superscript citation range broken over two
    /// lines, "41-" at one line's end and "45" at the next one's start, drawn after the rest of that line
    /// (PDFKit read it at the line's end, "never45"); a table whose identifier wraps in its cell
    /// ("RRID:IMSR_JAX:00012" / "3", the "3" dropped as a page number). One superscript "41-45", and
    /// the identifier whole.
    func testACitationRangeAndATableCellWrappedOverLines() async throws {
        func t(_ font: String, _ size: Double, _ x: Double, _ y: Double, _ s: String) -> String {
            "BT /\(font) \(size) Tf 1 0 0 1 \(x) \(y) Tm (\(s)) Tj ET\n"
        }
        var c = t("F1", 14, 72, 740, "Small Boxes in a Long Winter") + t("F2", 12, 72, 716, "Ada Lovelace and Alan Turing")
            + t("F1", 12, 72, 680, "Introduction")
            + t("F2", 12, 72, 655, "Boxes have been studied for more than a century, and many groups have")
            + t("F2", 12, 72, 634.3, "reported that small boxes last longer than large ones in the same room.")
            + t("F2", 12, 72, 613.6, "Damp, light and the weight of other boxes all shape the outcome,")
            + t("F2", 12, 72, 592.9, "and each has been examined in several models of growth and decay")
            + t("F2", 8, 396.91, 597.1, "41-")
            + t("F2", 12, 80, 572.2, ". Here we ask whether the same holds for boxes, which have never")
            + t("F2", 8, 72, 576.4, "45")
            + t("F2", 12, 72, 551.5, "been studied in this way, and we find that dry boxes last longest.")
            + t("F1", 12, 72, 515, "Key resources table")
            + t("F1", 9, 72, 495, "REAGENT or RESOURCE") + t("F1", 9, 260, 495, "SOURCE") + t("F1", 9, 440, 495, "IDENTIFIER")
        let rows: [(String, String, String, String?)] = [("Strain: grey boxes", "The Box Laboratory", "RRID:IMSR_JAX:00012", "3"),
                                                       ("Strain: brown boxes", "Box Supplies", "RRID:RGD_734476", nil),
                                                       ("ImageJ", "Schneider et al.", "RRID:SCR_003070", nil)]
        for (k, (a, b, id, more)) in rows.enumerated() {
            let y = 481 - 25 * Double(k)
            c += t("F2", 9, 72, y, a) + t("F2", 9, 260, y, b) + t("F2", 9, 440, y, id)
            if let more { c += t("F2", 9, 440, y - 11, more) }
        }
        c += t("F2", 12, 72, 390, "Boxes were kept in a dry room and weighed every morning.")
        let fonts = ["<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
                     "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"]
        let book = try await PDFBook.build(WordSpacingTests.pdf(c, fonts: fonts), meta: PaperMeta(), log: { _ in })
        let html = book.chapters.map(\.html).joined()
        XCTAssertTrue(html.contains("growth and decay<sup>41-45</sup>. Here we ask whether"), html)
        XCTAssertTrue(html.contains("which have never been studied"), html)
        XCTAssertTrue(html.contains("RRID:IMSR_JAX:000123"), html)
        XCTAssertFalse(html.contains("RRID:IMSR_JAX:00012 ") || html.contains("RRID:IMSR_JAX:00012<"), html)
    }

    /// Science's one-page summary draws vertical column-divider rules as thin full-height stencil
    /// images and paints unstroked white knockout rectangles behind the title/authors and behind the
    /// summary figure plus its caption. Neither the thin strip images nor the white knockout boxes
    /// should merge the figure with the page's text or eat the title: the summary figure stays a
    /// figure and its labels stay out of the body text.
    func testSummaryPageGutterRulesAndWhiteKnockoutsKeepSummaryFigure() async throws {
        func t(_ font: String, _ size: Double, _ x: Double, _ top: Double, _ s: String) -> String {
            "BT /\(font) \(size) Tf 1 0 0 1 \(x) \(792.0 - top - size) Tm (\(s)) Tj ET\n"
        }
        var c = ""
        // Thin gutter-rule and header-rule stencil images (like Science's 12.4 pt strips)
        c += "q 12.4 0 0 660 202 82 cm /Im1 Do Q\n"
        c += "q 12.4 0 0 660 380 82 cm /Im1 Do Q\n"
        c += "q 520 0 0 12.4 37 752 cm /Im1 Do Q\n"
        // Unstroked white knockout rectangles behind title/authors and behind summary figure + caption
        c += "1 1 1 rg 37 560 342 150 re f\n"
        c += "1 1 1 rg 37 80 342 300 re f\n"
        // Summary figure image spanning across the x=202 column gutter (top-down y=450..550)
        c += "q 180 0 0 100 120 242 cm /Im1 Do Q\n"
        c += "0 g\n"
        // Title and authors
        c += t("F1", 18, 37, 105, "Single-cell profiling of myeloid cells")
        c += t("F2", 8, 37, 140, "Ada Lovelace and Alan Turing")
        // Running summary prose in column 3
        c += t("F1", 11, 37, 170, "Introduction")
        let prose = [
            "INTRODUCTION: Under homeostasis, the central nervous",
            "system hosts a diverse compartment of resident myeloid",
            "cells with distinct developmental origins and roles.",
            "RESULTS: High-throughput single-cell sequencing of",
            "immune cells from several compartments revealed new",
            "disease-associated subsets during neuroinflammation.",
        ]
        for (i, line) in prose.enumerated() {
            c += t("F2", 8, 395, 220 + 11 * Double(i), line)
        }
        // Short labels inside the summary figure (top-down y=470..530)
        c += t("F2", 7, 140, 470, "Arachnoid mater")
        c += t("F2", 7, 140, 495, "Pia mater")
        c += t("F2", 7, 220, 520, "Microglia")
        // 6-line summary figure caption inside the lower white knockout box (top-down y=580..640)
        let caption = [
            "Myeloid cell diversity during neuroinflammation in",
            "the central nervous system. Resident macrophages and",
            "microglia occupy distinct anatomical niches and shift",
            "their transcriptional programs during disease states,",
            "accompanied by infiltrating monocyte-derived cells",
            "that contribute to local antigen presentation.",
        ]
        for (i, line) in caption.enumerated() {
            c += t("F2", 8, 37, 580 + 11 * Double(i), line)
        }
        let fonts = ["<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
                     "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"]
        let img = "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 9 >>\nstream\n4080C0FF>\nendstream"
        let data = WordSpacingTests.pdf(c, fonts: fonts, extra: [img], xobject: "/Im1 7 0 R")
        let book = try await PDFBook.build(data, meta: PaperMeta(), log: { _ in })
        let html = book.chapters.map(\.html).joined()
        XCTAssertEqual(book.meta.title, "Single-cell profiling of myeloid cells")
        XCTAssertTrue(html.contains("<figure"), html)
        XCTAssertFalse(html.contains("Arachnoid mater"), html)
        XCTAssertFalse(html.contains("Pia mater"), html)
        XCTAssertFalse(html.contains("Microglia"), html)
        XCTAssertTrue(html.contains("Myeloid cell diversity during neuroinflammation"), html)
        XCTAssertTrue(html.contains("resident myeloid"), html)
    }
}
