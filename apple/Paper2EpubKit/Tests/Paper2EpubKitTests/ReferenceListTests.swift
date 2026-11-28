import CoreGraphics
import XCTest
@testable import Paper2EpubKit

/// Reference-list entries (PDFReferences.swift, as `core/src/convert/pdf/refs_tests.rs`): numbers
/// before lower-case names and titles, and a number PDFKit gives as a line of its own put back in
/// front of its entry (eBioMedicine's list lost every two-digit number and ended at 35).
final class ReferenceListTests: XCTestCase {

    private func line(_ t: String, _ x0: CGFloat, _ y0: CGFloat, _ size: CGFloat = 7) -> PLine {
        PLine(text: t, bbox: R(x0: x0, y0: y0, x1: x0 + 0.5 * size * CGFloat(t.count), y1: y0 + 1.2 * size), size: size, bold: 0, math: 0,
              spans: [Span(text: t)], page: 0)
    }

    func testLabels() {
        XCTAssertEqual(PDFReferences.label("14 de Boer A, van den Bosch AMR, Mekkes NJ, et al."), 14)
        XCTAssertEqual(PDFReferences.label("29 van der Vliet D, Di X, Shamorkina TM"), 29)
        XCTAssertEqual(PDFReferences.label("12 d'Amico E, Patti F."), 12)
        XCTAssertEqual(PDFReferences.label("25 R: A Language and Environment for Statistical Computing; 2023."), 25)
        XCTAssertEqual(PDFReferences.label("[36] de Boer A, Smith B."), 36)
        XCTAssertEqual(PDFReferences.label("36. van den Bosch A, Fransen N."), 36)
        XCTAssertNil(PDFReferences.label("12 de novo mutations in the cohort"))
        XCTAssertNil(PDFReferences.label("15 patients were included"))
        XCTAssertNil(PDFReferences.label("2021;30:166–184."))
    }

    func testNumberOnALineOfItsOwn() {
        var ls = PDFReferences.joinLabels([line("10", 345.7, 723.8), line("Mina Y, Azodi S, Dubuche T, et al. Cervical and thoracic cord", 359.7, 723.8),
                                           line("atrophy in multiple sclerosis phenotypes.", 359.7, 731.8)])
        XCTAssertEqual(ls.count, 2)
        XCTAssertEqual(ls[0].text, "10 Mina Y, Azodi S, Dubuche T, et al. Cervical and thoracic cord")
        XCTAssertEqual(ls[0].spans.first?.text, "10 ")
        XCTAssertEqual(ls[0].bbox.x0, 345.7, accuracy: 0.01)
        // a preprint's line numbers stay apart
        ls = PDFReferences.joinLabels((0..<4).flatMap { k -> [PLine] in
            let y = 100 + 12 * CGFloat(k)
            return [line("\(k + 1)", 50, y, 10), line("the quick brown fox jumps over the lazy dog", 62, y, 10)]
        })
        XCTAssertEqual(ls.count, 8)
        // a number far from the text beside it
        XCTAssertEqual(PDFReferences.joinLabels([line("12", 40, 100, 9), line("Table of values", 120, 100, 9)]).count, 2)
    }

    /// bioRxiv 10.64898/2026.09.06.749692 (Word): "1.<tab>Valletta M, …", the entry's other lines at
    /// the margin under the number; each entry ended with the next one's number.
    func testNumberATabAwayWithTheEntryUnderIt() {
        var ls: [PLine] = []
        for (k, y) in [(1, 94.7), (2, 134.9)] as [(Int, CGFloat)] {
            ls.append(line("\(k).", 70.8, y, 11))
            ls.append(line("Valletta M, Briel N, Yuksekel I, et al. Fluid biomarkers for", 136, y, 11))
            ls.append(line("diseases: a comprehensive update. Alzheimers Res Ther. 2025;18(1):12.", 70.8, y + 13.4, 11))
            ls.append(line("doi:10.1186/s13195-025-01919-z", 70.8, y + 26.8, 11))
        }
        ls = PDFReferences.joinLabels(ls)
        XCTAssertEqual(ls.count, 6)
        XCTAssertTrue(ls[0].text.hasPrefix("1. Valletta M,"))
        XCTAssertTrue(ls[3].text.hasPrefix("2. Valletta M,"))
        // not without the entry's next line under the number, nor beside text that isn't an entry
        XCTAssertEqual(PDFReferences.joinLabels([line("1.", 70.8, 94.7, 11), line("Valletta M, Briel N, Yuksekel I, et al.", 136, 94.7, 11)]).count, 2)
        XCTAssertEqual(PDFReferences.joinLabels([line("3.", 70.8, 94.7, 11), line("Table of values for the cohort", 136, 94.7, 11),
                                                 line("the quick brown fox jumps over the lazy dog", 70.8, 108.1, 11)]).count, 3)
    }

    private func pline(_ t: String, page: Int, x0: CGFloat, y0: CGFloat, size: CGFloat = 8, wide: Bool = false) -> PLine {
        let w = wide ? 468 : 0.5 * size * CGFloat(t.count)
        return PLine(text: t, bbox: R(x0: x0, y0: y0, x1: x0 + w, y1: y0 + 1.2 * size), size: size, bold: 0, math: 0, spans: [Span(text: t)], page: page)
    }

    private func heading(_ t: String, page: Int, x0: CGFloat, y0: CGFloat) -> Para {
        let h = Para([pline(t, page: page, x0: x0, y0: y0)], page: page, kind: .heading)
        h.level = 1
        return h
    }

    private func entries(_ paras: [Para]) -> [String] {
        let (out, flags) = PDFReferences.mark(paras, body: 10)
        return zip(out, flags).filter(\.1).map(\.0.text)
    }

    /// A bioRxiv preprint's author–year list from Word (10.1101/2021.06.04.447052): every line at
    /// the margin, no gap between entries, entries broken across pages in their authors, before their
    /// year and in their title; its 42 references were read as 5 entries (as refs_tests.rs).
    func testAuthorYearListWithoutIndents() {
        let pages: [[String]] = [
            ["Asp M, Bergenstråhle J & Lundeberg J (2020) Spatially Resolved Transcriptomes-Next",
             "Generation Tools for Tissue Exploration. Bioessays News Rev Mol Cell Dev Biology: e1900221",
             "Brink SC van den, Sage F, Vértesy Á, Spanjaard B, Peterson-Maduro J, Baron CS, Robin C &",
             "Oudenaarden A van (2017) Single-cell sequencing reveals dissociation-induced gene",
             "expression in tissue subpopulations. Nat Methods 14: 935–936",
             "Buchanan J, Elabaddy L, Collman F, Jorstad NL, Bakken TE, Ott C, Glatzer J, Bleckert AA,"],
            ["Bodor AL, Brittan D, et al (2021) Oligodendrocyte precursor cells prune axons in the mouse",
             "neocortex.",
             "Kinney HC, Brody BA, Kloman AS & Gilles FH (1988) Sequence of Central Nervous System",
             "Myelination in Human Infancy. II. Patterns of Myelination in Autopsied Infants.",
             "Plant J. 47: 217–234",
             "Niu J, Tsai H-H, Hoi KK, Huang N, Yu G, Kim K, Baranzini SE, Xiao L, Chan JR & Fancy SPJ"],
            ["(2019) Aberrant oligodendroglial–vascular interactions disrupt the blood–brain barrier, triggering",
             "CNS inflammation. Nat Neurosci 22: 709–718",
             "Sturrock RR (1980) MYELINATION OF THE MOUSE CORPUS CALLOSUM. Neuropath Appl",
             "Neuro 6: 415–420",
             "Tsai H-H, Niu J, Munji R, Davalos D, Chang J, Zhang H, Tien A-C, Kuo CJ, Chan JR, Daneman",
             "R, et al (2016) Oligodendrocyte precursors migrate along vasculature in the developing nervous",
             "system. Science 351: 379–384",
             "Xiao Y, Hoodless LJ, Petrucco L, Portugues R & Czopka T (2021) Oligodendrocyte Precursor"],
            ["Cells Sculpt the Visual System by Regulating Axonal Remodeling. Biorxiv: 2021.03.11.434829",
             "Yuste R, Hawrylycz M, Aalling N, Aguilar-Valles A, Arendt D, Arnedillo RA, Ascoli GA, Bielza C,",
             "Bokharaie V, Bergmann TB, et al (2020) A community-based transcriptomics classification and",
             "nomenclature of neocortical cell types. Nat Neurosci: 1–13"],
        ]
        var paras = [heading("REFERENCES", page: 1, x0: 72, y0: 480)]
        for (k, ls) in pages.enumerated() {
            let page = k + 1
            paras.append(Para(ls.enumerated().map { pline($1, page: page, x0: 72, y0: 72 + 14.5 * CGFloat($0), size: 11, wide: $1.count > 60) },
                              page: page, kind: .text))
        }
        let items = entries(paras)
        XCTAssertEqual(items.map { String($0.prefix(8)) },
                       ["Asp M, B", "Brink SC", "Buchanan", "Kinney H", "Niu J, T", "Sturrock", "Tsai H-H", "Xiao Y, ", "Yuste R,"], "\(items)")
        guard items.count == 9 else { return }
        XCTAssertTrue(items[2].contains("Bleckert AA, Bodor AL, Brittan D, et al (2021)"), items[2])
        XCTAssertTrue(items[3].hasSuffix("Plant J. 47: 217–234"), items[3])
        XCTAssertTrue(items[4].contains("Fancy SPJ (2019) Aberrant"), items[4])
        XCTAssertTrue(items[7].hasSuffix("Precursor Cells Sculpt the Visual System by Regulating Axonal Remodeling. Biorxiv: 2021.03.11.434829"), items[7])
    }

    /// Frontiers: each entry's first line indented, its other lines at the edge, and the list's next
    /// column read after "Data availability statement" and "Author contributions" (PMC10999593,
    /// PMC8789677).
    func testAuthorYearListWithIndentedFirstLinesAndItsColumnReadLate() {
        let l = { (t: String, x: CGFloat, y: CGFloat) in self.pline(t, page: 13, x0: x, y0: y) }
        let list = Para([
            l("Abdulkader, R. C. R. M., Ho, Y. L., Santos, S., de, S., Caires, R., et al.", 56.1, 381),
            l("(2010). Characteristics of acute kidney injury in patients infected with the 2009", 49.6, 389),
            l("influenza A (H1N1) virus. CJASN 5, 1916–1921. doi: 10.2215/CJN.00840110", 49.6, 397),
            l("Baer, P. C., Nockher, W. A., Haase, W., and Scherberich, J. E. (1997). Isolation of", 56.1, 408),
            l("proximal and distal tubule cells from human kidney by immunomagnetic separation:", 49.6, 416),
            l("Technical Note. Kidney Int. 52, 1321–1331. doi: 10.1038/ki.1997.457", 49.6, 424),
            l("Chen, Q., Shi, P., Wang, Y., Zou, D., Wu, X., Wang, D., et al. (2018). GSDMB", 56.1, 435),
            l("promotes non-canonical pyroptosis by enhancing caspase-4 activity. J. Mol. Cell Biol.", 49.6, 443),
            l("11, 496–508. doi: 10.1093/jmcb/mjy056", 49.6, 451),
            l("Faust, H., and Mangalmurti, N. S. (2020). Collateral damage: necroptosis in the", 56.1, 462),
            l("development of lung injury. Am. J. Physiol. 318, L215–L225. doi: 10.1152/ajplung.00065.2019", 49.6, 470),
        ], page: 13, kind: .text)
        let prose = { (t: String, y: CGFloat) in Para([l(t, 304.9, y)], page: 13, kind: .text) }
        let stray = { (a: String, b: String, y: CGFloat) in Para([l(a, 311.4, y), l(b, 304.9, y + 8)], page: 13, kind: .text) }
        let paras = [
            heading("References", page: 13, x0: 49.6, y0: 351), list,
            heading("Data availability statement", page: 13, x0: 304.9, y0: 100),
            prose("The data that support the findings of this study are available from the corresponding author on request, and we have shared them.", 110),
            heading("Author contributions", page: 13, x0: 304.9, y0: 150),
            prose("JS wrote the manuscript and was responsible for the analysis that we described; all authors have read it.", 160),
            stray("Feng, Y., Li, M., Yangzhong, X., Zhang, X., Zu, A., Hou, Y., et al. (2022). Pyroptosis in",
                  "inflammation-related respiratory disease. J. Physiol. Biochem. 78, 721–737. doi: 10.1007/s13105-022-00909-1", 381),
            stray("Gamboa, E. T., Eastwood, A. B., Hays, A. P., Maxwell, J., and Penn, A. S. (1979).",
                  "Isolation of influenza virus from muscle in myoglobinuric polymyositis. Neurology 29, 1323–1335.", 400),
            stray("Ge, S. X., Jung, D., and Yao, R. (2019). ShinyGO: a graphical gene-set enrichment",
                  "tool for animals and plants. Bioinformatics 36, 2628–2629. doi: 10.1093/bioinformatics/btz931", 420),
        ]
        let (out, flags) = PDFReferences.mark(paras, body: 10)
        let items = zip(out, flags).filter(\.1).map(\.0.text)
        XCTAssertEqual(items.map { $0.components(separatedBy: ",")[0] }, ["Abdulkader", "Baer", "Chen", "Faust", "Feng", "Gamboa", "Ge"], "\(items)")
        let after = zip(out, flags).drop { !$0.1 }.filter { !$0.1 }.map(\.0.text)
        XCTAssertEqual(after.count, 4, "\(after)")
        XCTAssertTrue(after.first?.hasPrefix("Data availability") == true && after.last?.hasPrefix("JS wrote") == true, "\(after)")
    }

    func testAuthorsAndEntryEnds() {
        XCTAssertTrue(PDFReferences.authorStart("Brink SC van den, Sage F, Vértesy Á"))
        XCTAssertTrue(PDFReferences.authorStart("Tsai H-H, Niu J, Munji R"))
        XCTAssertTrue(PDFReferences.authorStart("Sturrock RR (1980) MYELINATION OF THE MOUSE"))
        XCTAssertFalse(PDFReferences.authorStart("Cells Sculpt the Visual System"))
        XCTAssertFalse(PDFReferences.authorsLine("Plant J. 50, 649–659."))
        XCTAssertTrue(PDFReferences.authorsLine("Barres BA, Hart IK, Coles HSR, Burne JF"))
        XCTAssertTrue(PDFReferences.lineEndsEntry("Cell 70: 31–46") && PDFReferences.lineEndsEntry("doi: 10.1093/bioinformatics/"))
        XCTAssertFalse(PDFReferences.lineEndsEntry("Glatzer J, Bleckert AA,") || PDFReferences.lineEndsEntry("Robin C &")
                       || PDFReferences.lineEndsEntry("Oligodendrocyte Precursor"))
        XCTAssertTrue(PDFReferences.authorsGoOn("Buchanan J, Elabaddy L, Bleckert AA,"))
        XCTAssertFalse(PDFReferences.authorsGoOn("Smith J (2020) Title,"))
    }
}
