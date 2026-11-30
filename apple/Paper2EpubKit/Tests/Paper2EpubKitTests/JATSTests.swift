import XCTest
@testable import Paper2EpubKit

/// JATS XML → XHTML, on small hand-written fixtures (the same cases as the core's convert tests).
final class JATSTests: XCTestCase {

    private func chapters(_ xml: String, images: [String] = []) throws -> String {
        let root = try XML.parse(Data(xml.utf8))
        var imgs: [String: BookImage] = [:]
        for n in images { imgs[n] = BookImage(fileName: n, data: Data([1]), mediaType: "image/jpeg") }
        let conv = JATSConverter(root: root, images: imgs)
        return conv.chapters().map(\.html).joined()
    }

    /// PMC's eLife XML (PMC11684786): each figure supplement is a <fig> inside its figure.
    func testAFigureSupplementInsideItsFigureIsAFigureOfItsOwn() throws {
        let xml = """
        <article><body><sec id="s1"><title>Results</title><p>See <xref ref-type="fig" rid="fig1">Figure 1</xref> and <xref ref-type="fig" rid="fig1s1">Figure 1—figure supplement 1</xref>.</p>
        <fig id="fig1"><label>Figure 1.</label><caption><title>The main figure.</title><p>Its legend.</p></caption><graphic xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="fig1.jpg"/>
        <p content-type="supplemental-figure"><fig id="fig1s1" specific-use="child-fig"><label>Figure 1—figure supplement 1.</label><caption><title>The supplement.</title><p>Its own legend.</p></caption><graphic xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="fig1-figsupp1.jpg"/></fig></p></fig>
        </sec></body></article>
        """
        let html = try chapters(xml, images: ["fig1.jpg", "fig1-figsupp1.jpg"])
        let main = html[html.range(of: "<figure id=\"fig1\">")!.lowerBound...]
        let mainFig = String(main[..<main.range(of: "</figure>")!.lowerBound])
        XCTAssertTrue(mainFig.contains("fig1.jpg") && !mainFig.contains("figsupp1"), mainFig)
        XCTAssertTrue(mainFig.contains("The main figure.") && !mainFig.contains("The supplement."), mainFig)
        let sup = try XCTUnwrap(html.range(of: "<figure id=\"fig1s1\">")).lowerBound
        let supFig = String(html[sup...])
        XCTAssertTrue(supFig.contains("<img src=\"../images/fig1-figsupp1.jpg\""), supFig)
        XCTAssertTrue(supFig.contains("Figure 1—figure supplement 1.") && supFig.contains("Its own legend."), supFig)
        XCTAssertEqual(html.components(separatedBy: "<figure").count - 1, 2)
    }
}

extension JATSTests {
    private func li(_ html: String, _ id: String) -> String {
        guard let a = html.range(of: "<li id=\"\(id)\">") else { XCTFail("no \(id) in \(html)"); return "" }
        let rest = html[a.lowerBound...]
        return String(rest[..<rest.range(of: "</li>")!.lowerBound])
    }

    func testReferencesReadAsThePaperPrintsThem() throws {
        let xml = """
        <article><body><sec><title>Text</title><p>Text.</p></sec></body><back><ref-list><title>References</title>
        <ref id="B1"><mixed-citation publication-type="webpage"><person-group person-group-type="author"><name name-style="western"><surname>Abadi</surname><given-names>M.</given-names></name><name name-style="western"><surname>Agarwal</surname><given-names>A.</given-names></name><etal/></person-group>. (<year>2015</year>). <source>TensorFlow: Large-Scale Machine Learning.</source> Available at: <ext-link xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="http://download.tensorflow.org/paper/whitepaper2015.pdf">http://download.tensorflow.org/paper/whitepaper2015.pdf</ext-link></mixed-citation></ref>
        <ref id="B2"><mixed-citation publication-type="book"><name name-style="western"><surname>Lyketsos</surname><given-names>C G</given-names></name>
        <etal>et al</etal>. “<source>Behavioral disturbances in dementia</source> (5th ed.).” <publisher-name>Williams and Wilkins</publisher-name> (<year>1999</year>)</mixed-citation></ref>
        <ref id="CR50"><label>50.</label><citation-alternatives><element-citation id="ec-CR50" publication-type="journal"><person-group person-group-type="author"><name name-style="western"><surname>Cheng</surname><given-names>XT</given-names></name><etal/></person-group><article-title>Characterization of LAMP1-labeled compartments in neurons</article-title><source>J. Cell Biol.</source><year>2018</year><volume>217</volume><fpage>3127</fpage><lpage>3139</lpage><pub-id pub-id-type="doi">10.1083/jcb.201711083</pub-id></element-citation><mixed-citation id="mc-CR50" publication-type="journal">Cheng, X. T. et al. Characterization of LAMP1-labeled compartments in neurons. <italic toggle="yes">J. Cell Biol.</italic> <bold>217</bold>, 3127–3139 (2018).<pub-id pub-id-type="doi">10.1083/jcb.201711083</pub-id></mixed-citation></citation-alternatives></ref>
        <ref id="CR51"><citation-alternatives><element-citation publication-type="journal"><person-group person-group-type="author"><name><surname>Lie</surname><given-names>PP</given-names></name><etal/></person-group><article-title>Post-Golgi carriers</article-title><source>Cell Rep.</source><year>2021</year></element-citation></citation-alternatives></ref>
        <ref id="bib47"><element-citation publication-type="book"><person-group person-group-type="author"><name><surname>Panov</surname><given-names>A.</given-names></name></person-group><part-title>Practical Mitochondriology</part-title><year>2013</year><publisher-name>CreateSpace Independent Publishing Platform</publisher-name></element-citation></ref>
        <ref id="bib71"><element-citation publication-type="software"><person-group person-group-type="author"><name><surname>Shcherbina</surname><given-names>M</given-names></name></person-group><year>2023</year><data-title>Nuclear-counts</data-title><source>Software Heritage</source><ext-link xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="https://archive.softwareheritage.org/swh:1:dir:e45e" ext-link-type="uri">https://archive.softwareheritage.org/swh:1:dir:e45e</ext-link></element-citation></ref>
        <ref id="CR1"><citation-alternatives><element-citation publication-type="journal"><person-group person-group-type="author"><name><surname>Wang</surname><given-names>J</given-names></name></person-group><article-title>Quantum anomalous Hall effect</article-title><source>Phys. Scr. T</source><year>2015</year><pub-id pub-id-type="doi">10.1088/0031-8949/2015/T164/014003</pub-id></element-citation><mixed-citation publication-type="journal">Wang, J., Lian, B. &amp; Zhang, S.-C. Quantum anomalous Hall effect. <italic toggle="yes">Phys. Scr. T</italic><bold>164</bold>, 014003 (2015).</mixed-citation></citation-alternatives></ref>
        <ref id="ref001"><label>1</label><mixed-citation publication-type="journal">
        <name name-style="western"><surname>Hanahan</surname><given-names>D</given-names></name>, <name name-style="western"><surname>Weinberg</surname><given-names>RA</given-names></name>. <article-title>The Hallmarks of Cancer</article-title>. <source>Cell</source>. <year>2000</year>;<volume>100</volume>(<issue>1</issue>):<fpage>57</fpage>–<lpage>70</lpage>. <comment>doi: </comment><pub-id pub-id-type="doi">10.1016/S0092-8674(00)81683-9</pub-id>
        <pub-id pub-id-type="pmid">10647931</pub-id>
        </mixed-citation></ref>
        </ref-list></back></article>
        """
        let html = try chapters(xml)
        XCTAssertTrue(li(html, "CR1").hasSuffix("<em>Phys. Scr. T</em> <strong>164</strong>, 014003 (2015). <a href=\"https://doi.org/10.1088/0031-8949/2015/T164/014003\">doi:10.1088/0031-8949/2015/T164/014003</a>"), li(html, "CR1"))
        XCTAssertTrue(li(html, "ref001").contains("Hanahan D, Weinberg RA. The Hallmarks of Cancer."), li(html, "ref001"))
        XCTAssertTrue(li(html, "ref001").hasSuffix("57–70. <a href=\"https://doi.org/10.1016/S0092-8674(00)81683-9\">doi:10.1016/S0092-8674(00)81683-9</a>"), li(html, "ref001"))
        XCTAssertTrue(li(html, "B1").contains("Abadi M., Agarwal A., et al. (2015). <em>TensorFlow"), li(html, "B1"))
        XCTAssertTrue(li(html, "B2").contains("Lyketsos C G\net al. “<em>Behavioral disturbances in dementia</em> (5th ed.).” Williams"), li(html, "B2"))
        XCTAssertTrue(li(html, "CR50").contains("Cheng, X. T. et al. Characterization"), li(html, "CR50"))
        XCTAssertTrue(li(html, "CR51").hasPrefix("<li id=\"CR51\">Lie PP, et al. 2021. Post-Golgi carriers."), li(html, "CR51"))
        XCTAssertEqual(li(html, "bib47"), "<li id=\"bib47\">Panov A. 2013. Practical Mitochondriology. CreateSpace Independent Publishing Platform.")
        let sw = li(html, "bib71")
        XCTAssertTrue(sw.contains("Shcherbina M. 2023. Nuclear-counts. <em>Software Heritage</em>."), sw)
        XCTAssertTrue(sw.contains("<a href=\"https://archive.softwareheritage.org/swh:1:dir:e45e\">"), sw)
    }

    /// eLife (PMC11684786): <element-citation publication-type="data"> inside a paragraph.
    func testADatasetCitedUnderDataAvailabilityReadsAsAReference() throws {
        let xml = """
        <article><body><sec><title>Text</title><p>Text.</p></sec></body><back><sec sec-type="data-availability"><title>Data availability</title><p>The following dataset was generated:</p><p><element-citation publication-type="data" id="dataset1"><person-group person-group-type="author">
        <name><surname>Bosch</surname><given-names>PS</given-names></name>
        <name><surname>Cho</surname><given-names>B</given-names></name>
        </person-group><year>2024</year><data-title>Flamingo participates in multiple models of cell competition</data-title><source>ArrayExpress</source><pub-id pub-id-type="accession" xlink:href="https://www.ebi.ac.uk/biostudies/bioimages/studies/S-BIAD1513" xmlns:xlink="http://www.w3.org/1999/xlink">S-BIAD1513</pub-id></element-citation></p></sec></back></article>
        """
        let html = try chapters(xml)
        XCTAssertTrue(html.contains("<p>Bosch PS, Cho B. 2024. Flamingo participates in multiple models of cell competition. <em>ArrayExpress</em>. S-BIAD1513.</p>"), html)
    }
}
