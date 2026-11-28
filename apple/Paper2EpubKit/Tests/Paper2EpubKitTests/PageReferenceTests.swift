import XCTest
@testable import Paper2EpubKit

/// References on publishers' article pages (the same cases as the core's pages_tests).
final class PageReferenceTests: XCTestCase {

    /// Frontiers' page (10.3389/fnins.2024.1523331): each part of a name in its own span, nothing
    /// between the spans but the style sheet's spacing and commas.
    func testNamesSetApartByTheStyleSheetAreSpaced() async throws {
        func name(_ s: String, _ g: String) -> String {
            "<span class=\"References__name\"><!--[--><span class=\"References__surname\">\(s)</span><!--]--><span class=\"References__givenNames\">\(g)</span></span>"
        }
        let words = (0..<1500).map { "word\($0 % 97)" }.joined(separator: " ")
        let html = """
        <!DOCTYPE html><html><head><meta name="citation_title" content="A Generic Test Article"><meta name="citation_doi" content="10.5555/generic.1"></head><body>
        <article><h1>A Generic Test Article</h1>
        <section id="abstract"><h2>Abstract</h2><p>\(words.prefix(300))</p></section>
        <section id="s1"><h2>Introduction</h2><p>Intro text (Abadi et al., 2015). \(words)</p></section>
        <section id="refs"><h2>References</h2><ol><li class="References__item" id="ref1"><div class="References__content"><p class="notranslate"><span person-group-type="author" class="References__personGroup">\(name("Abadi", "M."))\(name("Agarwal", "A."))\(name("Citro", "C."))<span class="ReferencesList_etal">et al</span></span>. (2015). <i class="References__source">TensorFlow.</i> Whitepaper.</p></div></li></ol></section>
        </article></body></html>
        """
        let b = try await Paper2Epub.pageBook(html: html, url: URL(string: "https://journal.example/articles/1"), images: [], log: { _ in })
        let refs = b.chapters.last?.html ?? ""
        XCTAssertTrue(refs.contains(">Abadi M., Agarwal A., Citro C., et al. (2015). <i>TensorFlow.</i> Whitepaper."), refs)
    }

    private func page(refs: String, before: String = "") -> String {
        let words = (0..<1500).map { "word\($0 % 97)" }.joined(separator: " ")
        return """
        <!DOCTYPE html><html><head><meta name="citation_title" content="A Generic Test Article"><meta name="citation_doi" content="10.5555/generic.1"></head><body>
        <article><h1>A Generic Test Article</h1>
        <section id="abstract"><h2>Abstract</h2><p>\(words.prefix(300))</p></section>
        <section id="s1"><h2>Introduction</h2><p>Intro text <a href="#ref1">[1]</a>. \(words)</p></section>
        \(before)<section id="refs"><h2>References</h2><ol>\(refs)</ol></section>
        </article></body></html>
        """
    }

    /// PLOS's page: <li><span class="order">1.</span><a id="…ref001"></a>…; Frontiers' "1" label.
    func testAReferenceLosesTheNumberTheListGivesIt() async throws {
        let html = page(refs: """
        <li id="r1"><span class="order">1.
          </span><a name="ref1" id="ref1" class="link-target"></a>Hopper G. The education of a computer. 1952.</li>
        <li><div class="References__label"><p>2</p></div><div class="References__content"><p>Turing A. Computing machinery and intelligence. 1950.</p></div></li>
        <li>4 Tesla scanners. Lovelace A. Notes. 1843.</li>
        """)
        let b = try await Paper2Epub.pageBook(html: html, url: URL(string: "https://journal.example/articles/1"), images: [], log: { _ in })
        let refs = b.chapters.last?.html ?? ""
        XCTAssertTrue(refs.contains("<li><span id=\"ref1\"></span>Hopper G. The education"), refs)
        XCTAssertTrue(refs.contains("<li>Turing A. Computing"), refs)
        XCTAssertTrue(refs.contains("<li>4 Tesla scanners."), refs)
    }

    /// PLOS's page: each section a <div class="section toc-section">, the short ones too.
    func testShortSectionsInTheContentsListStay() async throws {
        let html = page(refs: "<li id=\"ref1\">Hopper G. The education of a computer. 1952.</li>", before: """
        <div class="section toc-section"><a id="sec026" name="sec026" class="link-target" title="Supporting information"></a><h2>Supporting information</h2><div class="supplementary-material"><h3 class="siTitle title-small"><a href="https://journal.example/s001">S1 Data.</a></h3><p>(XLSX)</p></div></div>
        <div class="section toc-section"><a id="ack" name="ack" class="link-target"></a><h2>Acknowledgments</h2><p>Fig 10 was created with BioRender.com.</p></div>
        <div class="toc"><h2>Contents</h2><ul><li><a href="#s1">Introduction</a></li></ul></div>
        """)
        let b = try await Paper2Epub.pageBook(html: html, url: URL(string: "https://journal.example/articles/1"), images: [], log: { _ in })
        XCTAssertEqual(b.chapters.map(\.title), ["Abstract", "Introduction", "Supporting information", "Acknowledgments", "References"])
        XCTAssertTrue(b.chapters.map(\.html).joined().contains("Fig 10 was created with BioRender.com."))
    }
}
