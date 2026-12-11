import XCTest
@testable import Paper2EpubKit

/// arXiv's LaTeXML HTML → chapters (the same cases as the core's convert tests).
final class ArxivHTMLTests: XCTestCase {

    private func convert(_ html: String) throws -> (html: String, keywords: [String]) {
        let root = try ArxivHTML.parse(html)
        let conv = ArxivConverter(root: root, base: URL(string: "https://arxiv.org/html/0000.00000/")!)
        let chapters = conv.chapters(meta: PaperMeta())
        return (chapters.map(\.html).joined(), conv.keywords)
    }

    /// LaTeXML puts the keyword line in a block of its own before the first section, with
    /// "keywords" as a heading of its own. Rendered as text it became a heading at the top of the
    /// main text, competing with the paper's real ones; it belongs in the paper's details.
    func testKeywordsLeaveTheTextForTheDetails() throws {
        let page = """
        <!DOCTYPE html><html><body><article class="ltx_document">
        <h1 class="ltx_title ltx_title_document">A Paper</h1>
        <div class="ltx_abstract"><h6 class="ltx_title">Abstract</h6><p class="ltx_p">We do things.</p></div>
        <div class="ltx_classification"><h6 class="ltx_title ltx_title_classification">keywords</h6>spatial omics, causal inference; double machine learning
        </div>
        <div id="p1" class="ltx_para"><p class="ltx_p">PADDING.</p></div>
        <section id="S1" class="ltx_section"><h2 class="ltx_title">Intro</h2>
        <div id="S1.p1" class="ltx_para"><p class="ltx_p">Body.</p></div></section></article></body></html>
        """
        let out = try convert(page)
        XCTAssertFalse(out.html.contains("keywords"), out.html)
        XCTAssertFalse(out.html.contains("spatial omics"), out.html)
        XCTAssertEqual(out.keywords, ["spatial omics", "causal inference", "double machine learning"])
    }

    /// Some papers write the label in the text itself ("Keywords: a, b"), with no heading.
    func testTheLabelInTheTextIsDroppedToo() throws {
        let page = """
        <!DOCTYPE html><html><body><article class="ltx_document">
        <div class="ltx_abstract"><p class="ltx_p">We do things.</p></div>
        <div class="ltx_keywords"><p class="ltx_p">Keywords: one, two</p></div>
        <section id="S1" class="ltx_section"><h2 class="ltx_title">Intro</h2>
        <div id="S1.p1" class="ltx_para"><p class="ltx_p">Body.</p></div></section></article></body></html>
        """
        let out = try convert(page)
        XCTAssertFalse(out.html.lowercased().contains("keywords"), out.html)
        XCTAssertEqual(out.keywords, ["one", "two"])
    }

    /// The same wrapper carries MSC/ACM/PACS classifications: out of the text, but not keywords.
    func testASubjectClassificationIsNotTakenForKeywords() throws {
        let page = """
        <!DOCTYPE html><html><body><article class="ltx_document">
        <div class="ltx_abstract"><p class="ltx_p">We do things.</p></div>
        <div class="ltx_classification"><h6 class="ltx_title ltx_title_classification">MSC classification</h6>68T07, 62H35
        </div>
        <section id="S1" class="ltx_section"><h2 class="ltx_title">Intro</h2>
        <div id="S1.p1" class="ltx_para"><p class="ltx_p">Body.</p></div></section></article></body></html>
        """
        let out = try convert(page)
        XCTAssertFalse(out.html.contains("68T07"), out.html)
        XCTAssertTrue(out.keywords.isEmpty, "\(out.keywords)")
    }
}
