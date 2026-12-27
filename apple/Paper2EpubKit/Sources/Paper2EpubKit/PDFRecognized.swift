import Foundation
import PDFKit

/// A line of text recognized in a scanned page (on-device OCR in the app), for a PDF that has no
/// text layer: the converter reads such pages from these lines instead of the PDF's own text.
public struct RecognizedLine: Sendable, Codable, Equatable {
    public var text: String
    /// Where the line is, in points from the top left of its page (as `RecognizedPage` is drawn).
    public var x0: Double, y0: Double, x1: Double, y1: Double

    public init(text: String, x0: Double, y0: Double, x1: Double, y1: Double) {
        self.text = text; self.x0 = x0; self.y0 = y0; self.x1 = x1; self.y1 = y1
    }
}

/// A scanned page's recognized lines, and the size of the page as they were read on it (points;
/// a page turned by its /Rotate is read as shown, so its width and height may be swapped).
public struct RecognizedPage: Sendable, Codable, Equatable {
    public var width: Double, height: Double
    public var lines: [RecognizedLine]

    public init(width: Double, height: Double, lines: [RecognizedLine]) {
        self.width = width; self.height = height; self.lines = lines
    }
}

extension Paper2Epub {
    /// Text recognized in a scanned PDF (page index → its page): while set, converting a PDF reads
    /// those pages from it (pages with text of their own keep it).
    @TaskLocal public static var recognizedText: [Int: RecognizedPage] = [:]

    /// The PDF has no text layer, or almost none (a scanned paper): fewer than 40 letters and
    /// digits a page, on the first 12 pages. Recognize Text is offered for it.
    public static func needsTextRecognition(_ doc: PDFDocument) -> Bool {
        let n = min(doc.pageCount, 12)
        guard n > 0 else { return false }
        var letters = 0
        for i in 0..<n {
            letters += (doc.page(at: i)?.string ?? "").unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.count
        }
        return letters < 40 * n
    }

    public static func needsTextRecognition(pdf url: URL) -> Bool {
        guard let doc = PDFDocument(url: url), !doc.isLocked || doc.unlock(withPassword: "") else { return false }
        return needsTextRecognition(doc)
    }
}

extension PDFAnalyzer {
    /// A page with too little text of its own for its recognized lines to be second best.
    static func lacksText(_ page: PDFPage) -> Bool {
        (page.string ?? "").unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.count < 40
    }

    /// The type size of each recognized line, from its height. OCR boxes vary from line to line
    /// (capitals, descenders), so lines within a quarter of the typical height are given the
    /// typical size (the body text's), and the size is rounded to half a point: headings and
    /// small print still differ.
    static func recognizedSizes(_ heights: [Double]) -> [CGFloat] {
        let sorted = heights.filter { $0 > 0 }.sorted()
        guard !sorted.isEmpty else { return heights.map { _ in 10 } }
        let typical = sorted[sorted.count / 2]
        func size(_ h: Double) -> CGFloat { CGFloat(((h * 0.85) * 2).rounded() / 2) }
        return heights.map { h in abs(h - typical) <= 0.25 * typical ? size(typical) : size(h) }
    }

    /// PDF lines from a page's recognized lines (`sizes`: from `recognizedSizes`, in the same order).
    static func recognizedLines(_ page: RecognizedPage, sizes: [CGFloat], pno: Int) -> [PLine] {
        var out: [PLine] = []
        for (l, size) in zip(page.lines, sizes) {
            let text = l.text.replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression).trimmingCharacters(in: .whitespaces)
            guard !text.isEmpty, l.x1 > l.x0, l.y1 > l.y0 else { continue }
            let box = R(x0: CGFloat(l.x0), y0: CGFloat(l.y0), x1: CGFloat(l.x1), y1: CGFloat(l.y1))
            out.append(PLine(text: text, bbox: box, size: size, bold: 0, math: 0, spans: [Span(text: text)], page: pno))
        }
        // top to bottom, then left to right (the order PDFKit gives a page's lines in)
        return out.sorted { a, b in
            abs(a.bbox.y0 - b.bbox.y0) > 0.5 * min(a.bbox.h, b.bbox.h) ? a.bbox.y0 < b.bbox.y0 : a.bbox.x0 < b.bbox.x0
        }
    }
}
