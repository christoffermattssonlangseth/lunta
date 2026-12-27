import Foundation
import PDFKit
import Paper2EpubKit

/// Recognize Text: a scanned PDF (pages that are pictures, no text layer) read on this device with
/// Apple's Vision text recognition, page by page, and its reading view made from that text, so the
/// reading view, search and Listen work for it. Nothing is uploaded or downloaded.
enum TextRecognition {
    /// The PDF has no text layer, or almost none.
    static func isScanned(_ url: URL) async -> Bool {
        await Task.detached(priority: .utility) { Paper2Epub.needsTextRecognition(pdf: url) }.value
    }
}

extension LibraryModel {
    /// Recognize Text for a paper whose PDF is scanned: its pages read on this device, then its
    /// reading view made from that text (an open XML version, where there is one, still comes
    /// first). `progress(done, pages)` after each page.
    func recognizeText(_ id: String, progress: @escaping @MainActor (Int, Int) -> Void) async -> Bool {
        guard let pdf = await ensureLocal(id, .pdf) else { return false }
        guard let pages = try? await TextRecognizer.recognize(pdf, progress: progress),
              pages.values.contains(where: { !$0.lines.isEmpty }) else { return false }
        return await Paper2Epub.$recognizedText.withValue(pages) { await makeReadingView(id) }
    }
}
