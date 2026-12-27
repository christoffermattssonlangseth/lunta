import Foundation
import PDFKit
import Vision
#if canImport(AppKit)
import AppKit
#endif

/// On-device text recognition (Apple's Vision) for scanned PDFs: each page with no text of its own
/// drawn at about 300 dpi and read, line by line, with where each line is. Its result is what
/// `Paper2Epub.recognizedText` takes. Nothing leaves the device.
public enum TextRecognizer {
    /// The languages asked for, in order: Swedish and English (with the language found on each
    /// page where Vision can tell), those of them this device's Vision reads.
    public static func languages(_ request: VNRecognizeTextRequest) -> [String] {
        let supported = (try? request.supportedRecognitionLanguages()) ?? []
        let wanted = ["sv-SE", "en-US"].filter { w in supported.contains(w) }
        return wanted.isEmpty ? ["en-US"] : wanted
    }

    /// Reads every page of the PDF that has (almost) no text of its own. `progress(done, pages)`
    /// after each page. Throws CancellationError when cancelled.
    public static func recognize(_ url: URL, progress: @escaping @MainActor (Int, Int) -> Void) async throws -> [Int: RecognizedPage] {
        try await Task.detached(priority: .userInitiated) {
            guard let doc = PDFDocument(url: url), !doc.isLocked || doc.unlock(withPassword: "") else { return [:] }
            let n = doc.pageCount
            var out: [Int: RecognizedPage] = [:]
            for i in 0..<n {
                try Task.checkCancellation()
                try autoreleasepool {
                    guard let page = doc.page(at: i), PDFAnalyzer.lacksText(page),
                          let r = try recognize(page) else { return }
                    out[i] = r
                }
                await progress(i + 1, n)
            }
            return out
        }.value
    }

    /// One page: drawn as it is shown (its /Rotate applied) at about 300 dpi, then read.
    public static func recognize(_ page: PDFPage) throws -> RecognizedPage? {
        let box = page.bounds(for: .mediaBox)
        let turned = page.rotation % 180 != 0
        let w = turned ? box.height : box.width, h = turned ? box.width : box.height
        guard w > 0, h > 0 else { return nil }
        // (about 300 dpi; at most 3,600 pixels on the long side)
        let scale = min(300.0 / 72.0, 3600 / max(w, h))
        let pw = Int((w * scale).rounded()), ph = Int((h * scale).rounded())
        guard let ctx = CGContext(data: nil, width: pw, height: ph, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return nil }
        ctx.setFillColor(gray: 1, alpha: 1)
        ctx.fill(CGRect(x: 0, y: 0, width: pw, height: ph))
        ctx.interpolationQuality = .high
        ctx.scaleBy(x: scale, y: scale)
        #if os(macOS)
        let g = NSGraphicsContext(cgContext: ctx, flipped: false)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = g
        page.draw(with: .mediaBox, to: ctx)
        NSGraphicsContext.restoreGraphicsState()
        #else
        page.draw(with: .mediaBox, to: ctx)
        #endif
        guard let image = ctx.makeImage() else { return nil }

        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        request.recognitionLanguages = languages(request)
        request.automaticallyDetectsLanguage = true
        try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
        let lines: [RecognizedLine] = (request.results ?? []).compactMap { o in
            guard let best = o.topCandidates(1).first, !best.string.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
            // (Vision's boxes: 0 to 1 of the image, from its bottom left)
            let b = o.boundingBox
            return RecognizedLine(text: best.string, x0: b.minX * w, y0: (1 - b.maxY) * h, x1: b.maxX * w, y1: (1 - b.minY) * h)
        }
        return RecognizedPage(width: w, height: h, lines: lines)
    }
}
