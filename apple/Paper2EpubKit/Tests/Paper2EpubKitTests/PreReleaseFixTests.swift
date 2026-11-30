import XCTest
import PDFKit
@testable import Paper2EpubKit

/// Reading views before 1.3 (the same cases as the core's tests): DOIs in the text are links, a
/// formatted reference's journal is in italics, a supplementary file opens, an article information
/// box is no chapter; from a PDF, the title keeps its lines and loses its label, the typesetter is
/// no author, subsections are subsections, and a preprint's line numbers stay out of the words.
final class PreReleaseFixTests: XCTestCase {

    func testDOIsInTheTextAreLinks() {
        let l = EPUBWriter.linkDOIs
        XCTAssertEqual(
            l("<p>Correction to: <em>Scientific Reports</em> 10.1038/s41598-024-62405-4, published online 21 May 2024</p>"),
            "<p>Correction to: <em>Scientific Reports</em> <a href=\"https://doi.org/10.1038/s41598-024-62405-4\">10.1038/s41598-024-62405-4</a>, published online 21 May 2024</p>")
        XCTAssertEqual(
            l("<li>Ann Math Stat 23(2):193–212. https://doi.org/10.1214/aoms/1177729437</li>"),
            "<li>Ann Math Stat 23(2):193–212. <a href=\"https://doi.org/10.1214/aoms/1177729437\">https://doi.org/10.1214/aoms/1177729437</a></li>")
        XCTAssertEqual(
            l("<p>(doi: 10.1016/0006-8993(85)90345-0).</p>"),
            "<p>(<a href=\"https://doi.org/10.1016/0006-8993(85)90345-0\">doi: 10.1016/0006-8993(85)90345-0</a>).</p>")
        XCTAssertTrue(l("<li>Commun Biol 4(1):947. 10.1038/s42003-\u{200B}021-02482-7</li>").contains("href=\"https://doi.org/10.1038/s42003-021-02482-7\""))
        for unchanged in ["<p><a href=\"https://doi.org/10.1/x\">doi:10.1/x</a></p>",
                          "<p>see https://www.biorxiv.org/content/10.1101/2021.06.04.447052v1 here</p>",
                          "<p>10.5 mg/kg and 10.25/30 mm</p>",
                          "<p>an old Wiley DOI 10.1002/(SICI)1097-4636(199912)47:4&lt;146::AID-YEA24&gt;3.0.CO;2-E</p>"] {
            XCTAssertEqual(l(unchanged), unchanged)
        }
    }

    func testJATSSourcesInItalicsAndSupplementaryFilesLinked() throws {
        let xml = """
        <article><front><article-meta><article-id pub-id-type="pmcid">PMC7963486</article-id>
        <title-group><article-title>T</article-title></title-group></article-meta></front><body><sec><title>Results</title>
        <p>Text.</p><supplementary-material id="supp1"><label>Supplementary file 1.</label><caption><title>Distances.</title></caption>
        <media xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="elife-63167-supp1.xlsx"/></supplementary-material></sec></body>
        <back><ref-list><title>References</title><ref id="r1"><mixed-citation publication-type="journal">Abadi M, Agarwal A. 2015. TensorFlow. <source>Nature Methods</source> <volume>12</volume>:1-2.</mixed-citation></ref></ref-list></back></article>
        """
        func html(_ x: String) throws -> String {
            JATSConverter(root: try XML.parse(Data(x.utf8)), images: [:]).chapters().map(\.html).joined()
        }
        let h = try html(xml)
        XCTAssertTrue(h.contains("<em>Nature Methods</em>"), h)
        XCTAssertTrue(h.contains("<a href=\"https://pmc.ncbi.nlm.nih.gov/articles/PMC7963486/bin/elife-63167-supp1.xlsx\">elife-63167-supp1.xlsx</a>"), h)
        let noPMC = try html(xml.replacingOccurrences(of: "<article-id pub-id-type=\"pmcid\">PMC7963486</article-id>", with: ""))
        XCTAssertFalse(noPMC.contains("supp1.xlsx"), noPMC)
        XCTAssertTrue(noPMC.contains("Supplementary file 1."))
    }

    func testAnArticleInformationBoxIsNoChapter() async throws {
        let words = (0..<1500).map { "word\($0 % 97)" }.joined(separator: " ")
        let html = """
        <html><head><title>T</title><meta name="citation_title" content="Nuxcell Neo improves vaccine efficacy">
        <meta name="citation_keywords" content="vaccine; immunization; probiotic"></head><body><article>
        <h1>Nuxcell Neo improves vaccine efficacy</h1>
        <section><h2>Introduction</h2><p>\(words)</p></section>
        <section><h2>Methods</h2><p>The samples were received and accepted for analysis. Copyright of the images is the authors'. \(words.prefix(300))</p></section>
        <section><h2>References</h2><ol><li>One A. A paper. J Test. 2020.</li><li>Two B. Another paper. J Test. 2021.</li></ol></section>
        <div class="Summary"><h2 class="acc-hidden">Summary</h2><p class="h5">Keywords</p><p>vaccine, immunization, probiotic</p>
        <p class="h5">Citation</p><p>Jesus GFA (2024) Nuxcell Neo improves vaccine efficacy. Front. Vet. Sci. 11:1248811.</p>
        <div class="Summary__dates"><div><p class="h5">Received</p><p>27 June 2023</p></div><div><p class="h5">Accepted</p><p>22 January 2024</p></div></div>
        <p class="h5">Copyright</p><p>© 2024 Jesus. This is an open-access article distributed under the terms of the Creative Commons Attribution License (CC BY).</p>
        <p class="h5">Disclaimer</p><p>All claims expressed in this article are solely those of the authors.</p></div>
        </article></body></html>
        """
        let b = try await Paper2Epub.pageBook(html: html, url: URL(string: "https://www.frontiersin.org/journals/x/articles/10.3389/x/full"), images: [], log: { _ in })
        XCTAssertFalse(b.chapters.map(\.title).contains("Summary"), "\(b.chapters.map(\.title))")
        let all = b.chapters.map(\.html).joined()
        XCTAssertFalse(all.contains("All claims expressed"), all)
        XCTAssertTrue(all.contains("received and accepted for analysis"))
        XCTAssertEqual(b.meta.keywords, ["vaccine", "immunization", "probiotic"])
        // PLOS's box gives the funding and competing interests too: it stays
        let plos = html.replacingOccurrences(of: "<p class=\"h5\">Disclaimer</p>",
                                             with: "<p><strong>Funding:</strong> This study was supported by grant CA96533.</p><p class=\"h5\">Disclaimer</p>")
        let pb = try await Paper2Epub.pageBook(html: plos, url: URL(string: "https://journals.plos.org/plosone/article?id=10.1371/x"), images: [], log: { _ in })
        XCTAssertTrue(pb.chapters.map(\.html).joined().contains("supported by grant CA96533"))
    }

    func testTitleLabelsTypesettersAndLowerCase() {
        XCTAssertEqual(PDFAnalyzer.withoutTitleLabel("Data Descriptor: A catalogue of 136 microbial draft genomes"), "A catalogue of 136 microbial draft genomes")
        XCTAssertEqual(PDFAnalyzer.withoutTitleLabel("Title: A Unified World Model in Human Posterior Parietal Cortex"), "A Unified World Model in Human Posterior Parietal Cortex")
        XCTAssertEqual(PDFAnalyzer.withoutTitleLabel("SARS-CoV-2: a new virus"), "SARS-CoV-2: a new virus")
        XCTAssertEqual(PDFAnalyzer.withoutTitleLabel("Hacking the Cell: Network Intrusion by E1A"), "Hacking the Cell: Network Intrusion by E1A")
        for n in ["csproduction", "Mosud.Ali", "sufi01", "Technical Editor", "Medknow Publications Pvt Ltd", "Compaq", "10061", "Unknown"] {
            XCTAssertFalse(PDFAnalyzer.personName(n), n)
        }
        for n in ["Woo Seok Choi", "M.A. (Ken) Kenward", "Jorge A. Delgado D.", "Małgorzata Wiśniewska"] {
            XCTAssertTrue(PDFAnalyzer.personName(n), n)
        }
        XCTAssertTrue(PDFAnalyzer.lowerCaseStart("and can predict spinal cord degeneration"))
        XCTAssertFalse(PDFAnalyzer.lowerCaseStart("mRNA levels in the cortex"))
        XCTAssertFalse(PDFAnalyzer.lowerCaseStart("p53 signalling"))
    }

    func testTheTitleKeepsItsSubtitleAndTheTypesetterIsNoAuthor() async throws {
        let pdf = PDFTextTests.paperPDF(head: [("Homonymous hemianopia due to cerebral venous thrombosis", 20, true, 51, 87),
                                               ("A case report", 16, true, 51, 109)])
        let book = try await PDFBook.build(pdf, meta: PaperMeta(), log: { _ in })
        XCTAssertEqual(book.meta.title, "Homonymous hemianopia due to cerebral venous thrombosis: A case report")
        let doc = PDFDocument(data: pdf)!
        let an = PDFAnalyzer(doc: doc, log: { _ in })
        let paras = an.analyze()
        doc.documentAttributes = [PDFDocumentAttribute.authorAttribute: "Mosud.Ali"]
        XCTAssertEqual(an.metaGuess(paras).authors, [])
        doc.documentAttributes = [PDFDocumentAttribute.authorAttribute: "Justine Rizon"]
        XCTAssertEqual(an.metaGuess(paras).authors, [], "a name the first page doesn't give")
    }

    func testLineNumbersAtTheEndsOfLinesGo() {
        func line(_ t: String, _ y: CGFloat) -> PLine {
            PLine(text: t, bbox: R(x0: 72, y0: y, x1: 500, y1: y + 10), size: 10, bold: 0, math: 0, spans: [Span(text: t)], page: 0)
        }
        let texts = ["Evidence suggests that individuals108", "with IBD have higher abundance of aero-tolerant bacterial109",
                     "activity and lower abundance of anti-inflammatory clades110", "(Lloyd-Price et al., 2019). Common findings also111",
                     "diversity and a decrease in the abundance of species112", "et al., 2018). However, it remains unclear whether113",
                     "arises as a consequence of the disease (Caruso et al., 2020)."]
        let lines = texts.enumerated().map { line($1, CGFloat($0) * 12) }
        PDFAnalyzer.stripLineNumbers(lines)
        XCTAssertEqual(lines[0].text, "Evidence suggests that individuals")
        XCTAssertEqual(lines[5].text, "et al., 2018). However, it remains unclear whether")
        XCTAssertEqual(lines[0].spans[0].text, "Evidence suggests that individuals")
        // one glued number among the page's line numbers read as lines of their own
        var page = [line("inflammation (Caruso et al., 2020). Evidence suggests that individuals58", 0)]
        for k in 1...6 {
            page.append(PLine(text: "\(58 + k)", bbox: R(x0: 55, y0: CGFloat(k) * 12 + 2, x1: 62, y1: CGFloat(k) * 12 + 8), size: 6, bold: 0, math: 0, spans: [Span(text: "\(58 + k)")], page: 0))
            page.append(line("with IBD have higher abundance of aero-tolerant bacterial clades", CGFloat(k) * 12))
        }
        PDFAnalyzer.stripLineNumbers(page)
        XCTAssertEqual(page[0].text, "inflammation (Caruso et al., 2020). Evidence suggests that individuals")
        // a few names ending in a number are no line numbers
        let few = ["the cells expressed CD4", "and IL6", "and the COVID19", "while", "text"].enumerated().map { line($1, CGFloat($0) * 12) }
        PDFAnalyzer.stripLineNumbers(few)
        XCTAssertEqual(few[0].text, "the cells expressed CD4")
    }
}
