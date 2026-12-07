import XCTest
@testable import Paper2EpubKit

/// Two columns set 10 pt apart (a bioRxiv LaTeX preprint): each left line and the right line beside it
/// are a wide word space apart, and must not be read as one line across the page.
final class ColumnGutterTests: XCTestCase {
    func testColumnsTenPointsApartHaveAGutter() {
        var boxes: [R] = []
        for k in 0..<6 {
            let y = 45 + CGFloat(k) * 12
            boxes.append(R(x0: 42.5, y0: y, x1: 301, y1: y + 9))
            boxes.append(R(x0: 311, y0: y, x1: 569.5, y1: y + 9))
        }
        let g = PDFAnalyzer.columnGutter(boxes, sizes: Array(repeating: 10, count: boxes.count), pageWidth: 612)
        XCTAssertNotNil(g)
        XCTAssertTrue((301...311).contains(g ?? 0))
    }

    func testOneColumnWithAWideGapHasNone() {
        // "Partel et al.   [2] proposed …": a gap in one line, a narrow piece before it
        let boxes = [R(x0: 42.5, y0: 166, x1: 100.3, y1: 175), R(x0: 113.8, y0: 166, x1: 301, y1: 175),
                     R(x0: 42.5, y0: 178, x1: 301, y1: 187), R(x0: 42.5, y0: 190, x1: 301, y1: 199)]
        XCTAssertNil(PDFAnalyzer.columnGutter(boxes, sizes: [10, 10, 10, 10], pageWidth: 612))
    }
}
