import XCTest
@testable import Paper2EpubKit

/// The title page's DOI and a section's heading said again in its first paragraph (a bioRxiv
/// preprint's PDF: "doi:10.1101/2021.06.04.447052doi:", "Introduction" over "INTRODUCTION Classically, …").
final class FrontMatterTests: XCTestCase {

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
