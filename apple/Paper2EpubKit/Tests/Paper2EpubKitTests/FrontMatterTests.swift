import PDFKit
import XCTest
@testable import Paper2EpubKit

/// The title page's DOI and a section's heading said again in its first paragraph (a bioRxiv
/// preprint's PDF: "doi:10.1101/2021.06.04.447052doi:", "Introduction" over "INTRODUCTION Classically, …").
final class FrontMatterTests: XCTestCase {

    func testArxivStampAndFirstPageLabel() {
        let id = PDFAnalyzer.arxivOnFirstPage
        XCTAssertEqual(id("arXiv:1901.12345\nAbstract\nText\narXiv:2101.01234v2  [cs.LG]  5 Jan 2021"), "2101.01234")
        XCTAssertEqual(id("Abstract\nText\narXiv:hep-th/9901001v12  7 Jan 1999"), "hep-th/9901001")
        XCTAssertEqual(id("Title\narXiv: 0704.0001v3\nAuthor"), "0704.0001")
        XCTAssertEqual(id("arXiv:2101.01234"), "2101.01234")
        XCTAssertEqual(id("arXiv:hep-th/9901001"), "hep-th/9901001")
        XCTAssertEqual(id("arXiv:math.GT/0309136v2"), "math.GT/0309136")
        XCTAssertNil(id("Title\nReferences\n[1] Someone. A paper. arXiv:2101.01234v2"))
        XCTAssertNil(id("References\n[1] Someone. arXiv:hep-th/9901001 7 Jan 1999"))
        XCTAssertNil(id("Title\nBibliography\narXiv:hep-th/9901001"))
        XCTAssertNil(id("A comment on arXiv:2101.01234"))
        XCTAssertNil(id("1\n2\n3\n4\n5\n6\n7\n8\narXiv:2101.01234"))
        XCTAssertNil(id("arXiv:2101.012345"))
    }

    func testQuickDOIPrefersJournalToArxivStamp() throws {
        let stamp = "BT /F1 12 Tf 72 700 Td (arXiv:2101.01234v2 [cs.LG] 5 Jan 2021) Tj ET"
        let preprint = try XCTUnwrap(PDFDocument(data: WordSpacingTests.pdf(stamp)))
        XCTAssertEqual(PDFAnalyzer.quickDOI(preprint), "10.48550/arXiv.2101.01234")
        let meta = PDFAnalyzer(doc: preprint, log: { _ in }).metaGuess([])
        XCTAssertEqual(meta.arxiv, "2101.01234")
        XCTAssertEqual(meta.doi, "10.48550/arXiv.2101.01234")
        let journal = try XCTUnwrap(PDFDocument(data: WordSpacingTests.pdf(stamp + "\nBT /F1 12 Tf 72 600 Td (doi:10.1038/nature12373) Tj ET")))
        XCTAssertEqual(PDFAnalyzer.quickDOI(journal), "10.1038/nature12373")
        XCTAssertTrue(PDFAnalyzer(doc: journal, log: { _ in }).metaGuess([]).arxiv.isEmpty)
    }

    func testDOIsAreCleanedNeverDoubled() {
        for s in ["10.1101/2021.06.04.447052", " doi:10.1101/2021.06.04.447052 ", "DOI: 10.1101/2021.06.04.447052",
                  "https://doi.org/10.1101/2021.06.04.447052", "http://dx.doi.org/10.1101/2021.06.04.447052",
                  "doi:https://doi.org/10.1101/2021.06.04.447052", "10.1101/2021.06.04.447052doi:",
                  "doi:10.1101/2021.06.04.447052doi:", "10.1101/2021.06.04.447052v2doi"] {
            XCTAssertEqual(Resolver.cleanDOI(s), "10.1101/2021.06.04.447052", s)
        }
        XCTAssertEqual(Resolver.cleanDOI("  "), "")
        // a bioRxiv PDF's header line as PDFKit reads it: the next copy's "doi:" runs on
        let header = "bioRxiv preprint doi: https://doi.org/10.1101/2021.06.04.447052doi: https://doi.org/10.1101/2021.06.04.447052; this version"
        XCTAssertEqual(Resolver.doi(in: header), "10.1101/2021.06.04.447052")
        XCTAssertEqual(Resolver.doi(in: "10.1101/2021.06.04.447052https://x"), "10.1101/2021.06.04.447052")

        var m = PaperMeta()
        m.doi = "10.1101/2021.06.04.447052doi:"
        let page = EPUBWriter.titlePage(m)
        XCTAssertTrue(page.contains(#"<a href="https://doi.org/10.1101/2021.06.04.447052">doi:10.1101/2021.06.04.447052</a>"#), page)
        XCTAssertEqual(page.components(separatedBy: "doi:").count, 2)
    }

    func testARepeatedHeadingLeavesTheFirstParagraph() {
        let strip = EPUBWriter.withoutRepeatedHeadings
        XCTAssertEqual(strip(#"<section><h1 id="s2">Introduction</h1><p>INTRODUCTION Classically, oligodendrocytes</p></section>"#),
                       #"<section><h1 id="s2">Introduction</h1><p>Classically, oligodendrocytes</p></section>"#)
        XCTAssertEqual(strip(#"<h2 id="a">Methods</h2><p><strong>Methods.</strong> Mice were</p>"#), #"<h2 id="a">Methods</h2><p>Mice were</p>"#)
        XCTAssertEqual(strip(#"<h2 id="a">Results</h2><p>Results: we found</p>"#), #"<h2 id="a">Results</h2><p>we found</p>"#)
        XCTAssertEqual(strip(#"<h1 id="a">Discussion</h1><p>DISCUSSION</p><p>Here</p>"#), #"<h1 id="a">Discussion</h1><p>Here</p>"#)
        // the word in the sentence stays, and so does bold that goes on
        for keep in [#"<h2 id="a">Methods</h2><p>Methods were compared</p>"#,
                     #"<h2 id="a">Introduction</h2><p>INTRODUCTIONS are</p>"#,
                     #"<h2 id="a">Results</h2><p><strong>Results. We</strong> found</p>"#,
                     #"<h2 id="a">Results</h2><p>Our results</p>"#] {
            XCTAssertEqual(strip(keep), keep)
        }
    }
}

/// A LaTeX technical report with superscript affiliation markers (made-up names): the byline under the
/// title gives the authors, markers left off; the date above the title is the paper's; the affiliations'
/// footnote at the foot of the first page is front matter, not the abstract's; and the references' DOIs
/// on the last page are not the paper's.
final class ReportBylineTests: XCTestCase {
    typealias Piece = FootnoteTests.Piece

    func testBylineNamesWithoutTheirMarkers() {
        let names = { (t: String) in PDFAnalyzer.bylineNames(t, more: false) }
        XCTAssertEqual(names("Ada Byron*,1, Alan Turing*,1, Grace Hopper2,a, Donald E. Knuth3,‡, Niklaus Wirth†,2,a,b and Margaret Hamilton†,1"),
                       ["Ada Byron", "Alan Turing", "Grace Hopper", "Donald E. Knuth", "Niklaus Wirth", "Margaret Hamilton"])
        // the next line of the same byline: one name with its markers, or none at all
        XCTAssertEqual(PDFAnalyzer.bylineNames("Barbara Liskov1,", more: true), ["Barbara Liskov"])
        XCTAssertEqual(names("Ada Byron a, Alan Turing b, ⁎"), ["Ada Byron", "Alan Turing"])
        XCTAssertEqual(names("Ada Byron1., Alan Turing2., Jean-Pierre van der Berg1,3*"), ["Ada Byron", "Alan Turing", "Jean-Pierre van der Berg"])
        XCTAssertEqual(names("Ada Byron, MD, PhD, and Martin L. King Jr."), ["Ada Byron", "Martin L. King Jr."])
        XCTAssertEqual(names("J.-P. Sartre¹, M. Curie²"), ["J.-P. Sartre", "M. Curie"])
        for t in ["1 Example Lab, 2 University of Somewhere, 3 Another Institute",
                  "* These authors contributed equally. † These authors jointly supervised this work.",
                  "Corresponding author(s): ada@example.org", "A Case Study", "Research Article", "Nature Communications",
                  "Methods and Applications", "Ada Byron", "Deep Learning, Large Language Models and Cells"] {
            XCTAssertNil(names(t), t)
        }
        XCTAssertEqual(PDFAnalyzer.isoDate("2026-12-01"), "2026-12-01")
        XCTAssertEqual(PDFAnalyzer.isoDate("December 1, 2026"), "2026-12-01")
        XCTAssertEqual(PDFAnalyzer.isoDate("1 December 2026"), "2026-12-01")
        XCTAssertNil(PDFAnalyzer.isoDate("Received 1 December 2026"))
        XCTAssertEqual(PDFAnalyzer.loneDOI("Cite this article: … https://doi.org/10.1000/own.2026.1 …"), "10.1000/own.2026.1")
        XCTAssertNil(PDFAnalyzer.loneDOI("1. A. Author. J. Chem. 2009. doi:10.1000/ref.2009.1\n2. B. Author. 2010. doi:10.1000/ref.2010.2"))
    }

    /// A line of pieces, every other one a marker raised in small type ("Ada Byron", "*,1", ", Alan Turing", …).
    static func sup(_ pieces: [String], y: CGFloat, size: CGFloat, font: String = "Times-Roman") -> [Piece] {
        var out: [Piece] = []
        var x: CGFloat = 62
        for (i, p) in pieces.enumerated() where !p.isEmpty {
            let s = i % 2 == 1 ? size * 0.7 : size
            out.append(Piece(text: p, size: s, x: x, y: y, raise: i % 2 == 1 ? 3 : 0, font: font))
            x += FootnoteTests.width(p, s) + 0.2
        }
        return out
    }

    static func reportPDF() -> Data {
        let prose = "Predicting how simple organisms respond to many small interventions is central to understanding them"
        var p1: [Piece] = [Piece(text: "2026-12-01", size: 9, x: 500, y: 32),
                           Piece(text: "Forecasting Responses of Model Organisms", size: 20, x: 62, y: 92, font: "Times-Bold"),
                           Piece(text: "to Many Small Interventions", size: 20, x: 62, y: 116, font: "Times-Bold")]
        p1 += sup(["Ada Byron", "*,1", ", Alan Turing", "*,1", ", Grace Hopper", "2,a", ", Edsger Dijkstra", "2,b", ", Barbara Liskov", "1", ","],
                  y: 152, size: 9, font: "Times-Bold")
        p1 += sup(["Donald E. Knuth", "3,‡", ", Frances Allen", "1", ", Niklaus Wirth", "†,2,a,b", " and Margaret Hamilton", "†,1"],
                  y: 165, size: 9, font: "Times-Bold")
        p1 += sup(["", "1", "Example Lab, ", "2", "University of Somewhere, ", "3", "Another Institute"], y: 187, size: 8)
        p1 += sup(["", "*", "These authors contributed equally. ", "†", "These authors jointly supervised this work."], y: 207, size: 8)
        p1.append(Piece(text: "Corresponding author(s): ada@example.org, margaret@example.org", size: 8, x: 62, y: 219))
        for k in 0..<10 { p1.append(Piece(text: k == 9 ? "experiments that test them." : prose, x: 62, y: 252 + 12 * CGFloat(k))) }
        p1 += sup(["", "a", "Cardiac Institute; ", "b", "Center for Cell Therapy and Department of Pathology; ", "c", "Department of Medicine,"], y: 744, size: 6.5)
        p1 += sup(["University of Somewhere. ", "‡", "Work conducted in collaboration with the Example Lab."], y: 752, size: 6.5)
        var p2: [Piece] = [Piece(text: "1. Introduction", size: 13, x: 62, y: 72, font: "Times-Bold")]
        for k in 0..<30 { p2.append(Piece(text: k == 29 ? "experiments that test them." : prose, size: 11, x: 62, y: 92 + 13 * CGFloat(k))) }
        let p3: [Piece] = [Piece(text: "References", size: 13, x: 62, y: 72, font: "Times-Bold"),
                           Piece(text: "[1] A. Writer. Boxes in solution. J. Chem. 4:1-9, 2009. doi:10.1000/ref.2009.1", x: 62, y: 92),
                           Piece(text: "[2] B. Writer. More boxes. Nat. Boxes 2:3-4, 2010. https://doi.org/10.1000/ref.2010.2", x: 62, y: 106),
                           Piece(text: "[3] C. Writer. The last box. Box Lett. 1:1, 2011. doi:10.1000/ref.2011.3", x: 62, y: 120)]
        return FootnoteTests.pdf([p1, p2, p3])
    }

    func testAReportsBylineDateAndNoDOIFromItsReferences() async throws {
        let pdf = Self.reportPDF()
        XCTAssertNil(Paper2Epub.doi(inPDF: pdf))
        let book = try await PDFBook.build(pdf, meta: PaperMeta(), log: { _ in })
        XCTAssertEqual(book.meta.title, "Forecasting Responses of Model Organisms to Many Small Interventions")
        XCTAssertEqual(book.meta.authors, ["Ada Byron", "Alan Turing", "Grace Hopper", "Edsger Dijkstra", "Barbara Liskov", "Donald E. Knuth",
                                           "Frances Allen", "Niklaus Wirth", "Margaret Hamilton"])
        XCTAssertEqual(book.meta.date, "2026-12-01")
        XCTAssertEqual(book.meta.doi, "")
        for s in ["Example Lab", "contributed equally", "Corresponding author(s)", "Cardiac Institute"] {
            XCTAssertTrue(book.meta.affiliationsHTML.contains(s), "\(s) missing from \(book.meta.affiliationsHTML)")
        }
        let abstract = book.chapters.first?.html ?? ""
        XCTAssertTrue(abstract.contains("Predicting how simple organisms"), abstract)
        XCTAssertFalse(abstract.contains("Cardiac Institute"), abstract)
    }
}

/// A Nature first page: the dates in a side column beside the author list, ORCID icons after some names.
/// Read line by line, the author lines come mixed with the dates and split at the icons; the author list
/// is on the title page already, so those pieces are left out of the front matter (the dates kept).
final class AuthorListPieceTests: XCTestCase {
    let authors = ["Anna Berg", "Jonas Ödman", "Mia van Dijk", "Lars Holm", "Eva Lind"]

    func testAuthorLinesAndLeftoverCommasAreDropped() {
        XCTAssertTrue(PDFAnalyzer.isAuthorListPiece("Anna Berg", authors: authors))
        XCTAssertTrue(PDFAnalyzer.isAuthorListPiece(", Jonas Odman1, Mia van Dijk1,2, Lars Holm", authors: authors))
        XCTAssertTrue(PDFAnalyzer.isAuthorListPiece(",", authors: authors))
        XCTAssertTrue(PDFAnalyzer.isAuthorListPiece("Lars Holm3,5,6 & Eva Lind*", authors: authors))
    }

    func testDatesAffiliationsAndOtherNamesStay() {
        XCTAssertFalse(PDFAnalyzer.isAuthorListPiece("Received: 9 July 2025", authors: authors))
        XCTAssertFalse(PDFAnalyzer.isAuthorListPiece("1Department of Biology, Lund University, Lund, Sweden.", authors: authors))
        XCTAssertFalse(PDFAnalyzer.isAuthorListPiece("Anna Berg, Peter Nobody", authors: authors))
        XCTAssertFalse(PDFAnalyzer.isAuthorListPiece("Anna Berg", authors: []))
    }
}
