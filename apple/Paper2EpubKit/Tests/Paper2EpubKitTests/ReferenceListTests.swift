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
}
