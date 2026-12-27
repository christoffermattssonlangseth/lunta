import XCTest
@testable import Paper2EpubKit

/// Markup a page or XML file puts inside its MathML (or an arXiv figure's SVG) never reaches the
/// reading view as anything that runs or loads (the same cases as the core's convert tests,
/// `*_is_inert`).
final class SanitizeTests: XCTestCase {
    static let nastyMath = #"<math display="block" alttext="x" onload="alert(0)" href="javascript:alert(0)"><semantics><mrow><mi onclick="alert(1)" href="javascript:alert(1)" style="background:url(https://tracker.example/x)" mathvariant="bold">x</mi><mo stretchy="false">=</mo><mtext><img src="https://tracker.example/p.png" onerror="alert(2)"/><span>text</span></mtext><mglyph src="https://tracker.example/g.png"/><maction actiontype="statusline"><mn>1</mn><mtext>s</mtext></maction><script>alert(3)</script><mstyle displaystyle="true" xlink:href="data:text/html,x"><mn>2</mn></mstyle><iframe src="javascript:alert(4)"></iframe></mrow><annotation-xml encoding="text/html"><script>alert(5)</script></annotation-xml></semantics></math>"#

    private func assertInert(_ html: String, file: StaticString = #filePath, line: UInt = #line) {
        let lower = html.lowercased()
        for bad in ["<script", "onerror", "onclick", "onload", "onmouseover", "javascript:", "data:text", "<img", "<iframe", "<image", "<a ", "href=", "src=", "<animate", "<set", " style=", "altimg", "<mglyph"] {
            XCTAssertFalse(lower.contains(bad), "\(bad) in \(html)", file: file, line: line)
        }
    }

    private func assertMathKept(_ html: String, file: StaticString = #filePath, line: UInt = #line) {
        for want in [#"<mi mathvariant="bold">x</mi>"#, #"<mo stretchy="false">=</mo>"#, "text", "<mn>1</mn>", #"<mstyle displaystyle="true"><mn>2</mn></mstyle>"#] {
            XCTAssertTrue(html.contains(want), "no \(want) in \(html)", file: file, line: line)
        }
        XCTAssertFalse(html.contains("alert"), html, file: file, line: line)
    }

    func testWebPageMathMLIsInert() {
        let root = HTMLDOM.parse("<html><body><p>\(Self.nastyMath)</p></body></html>")
        let m = root.firstDescendant("math")!
        let out = MathML.serialize(m, display: true)
        assertInert(out)
        assertMathKept(out)
    }

    func testArxivMathMLAndSVGAreInert() throws {
        let page = """
        <!DOCTYPE html><html><head><title>x</title></head><body><article class="ltx_document">
        <h1 class="ltx_title ltx_title_document">A Paper</h1>
        <section id="S1" class="ltx_section"><h2 class="ltx_title ltx_title_section">Intro</h2>
        <div id="S1.p1" class="ltx_para"><p class="ltx_p">See \(Self.nastyMath).</p>
        <p class="ltx_p"><svg onload="alert(6)" width="10" height="10" viewBox="0 0 10 10"><script>alert(7)</script><g fill="#000" style="fill:url(https://tracker.example/s)"><path d="M0 0L10 10" stroke="black" onmouseover="alert(8)"/><a href="javascript:alert(9)"><text x="1" y="2">label</text></a><animate attributeName="href" to="javascript:alert(10)"/><set attributeName="onclick" to="alert(11)"/><image href="https://tracker.example/i.png"/><use href="#p1"/><use href="https://tracker.example/u.svg#x"/><foreignObject width="5" height="5"><span class="ltx_text">fo <b>bold</b></span><img src="x" onerror="alert(12)"/><iframe src="javascript:alert(13)"></iframe></foreignObject></g></svg></p></div>
        </section></article></body></html>
        """
        let root = try ArxivHTML.parse(page)
        let conv = ArxivConverter(root: root, base: URL(string: "https://arxiv.org/html/0000.00000/")!)
        var all = conv.chapters(meta: PaperMeta()).map(\.html).joined()
        // the same-document reference stays (it is checked separately)
        XCTAssertTrue(all.contains(##"<use href="#p1"/>"##), all)
        all = all.replacingOccurrences(of: ##"<use href="#p1"/>"##, with: "<use/>")
        assertInert(all)
        assertMathKept(all)
        XCTAssertTrue(all.contains(#"<path d="M0 0L10 10" stroke="black"/>"#), all)
        XCTAssertTrue(all.contains("label") && all.contains("fo ") && all.contains("bold"), all)
    }

    func testJATSMathMLIsInert() throws {
        let math = Self.nastyMath.replacingOccurrences(of: "<math ", with: "<mml:math ").replacingOccurrences(of: "</math>", with: "</mml:math>")
        let xml = """
        <article xmlns:mml="http://www.w3.org/1998/Math/MathML" xmlns:xlink="http://www.w3.org/1999/xlink"><front><article-meta><title-group><article-title>T</article-title></title-group></article-meta></front><body><sec><title>Intro</title><p>See <inline-formula>\(math)</inline-formula> and <ext-link ext-link-type="uri" xlink:href="javascript:alert(14)">this</ext-link> and <ext-link xlink:href="httpx:alert(15)">that</ext-link>.</p><disp-formula>\(math)</disp-formula></sec></body></article>
        """
        let root = try XML.parse(Data(xml.utf8))
        let html = JATSConverter(root: root, images: [:]).chapters().map(\.html).joined()
        assertInert(html)
        assertMathKept(html)
    }

    func testLinks() {
        for ok in ["https://doi.org/10.1/x", "http://a.b", "mailto:a@b.c", "ftp://x/y"] { XCTAssertTrue(Sanitize.safeLink(ok), ok) }
        for bad in ["javascript:alert(1)", "httpx:alert(1)", "data:text/html,x", "file:///etc/passwd", "lunta://cite?doi=x", " JavaScript:x", "http:alert(1)"] {
            XCTAssertFalse(Sanitize.safeLink(bad), bad)
        }
    }
}
