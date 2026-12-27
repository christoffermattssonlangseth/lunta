import SwiftUI
import PDFKit
import LuntaCore
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Annotated PDF (Share): the paper's PDF with the reader's highlights, notes and Pencil ink
/// written in (AnnotatedPDF.swift), made from what they are now, as a file to send or save.
extension LibraryModel {
    enum AnnotatedExport {
        case ready(URL, AnnotatedPDF.Summary)
        /// Why not, for the user.
        case failed(String)
    }

    /// The reader's own highlights and notes an annotated PDF writes (not figure marks, which are
    /// on the reading view's images, nor a language model's explanations and summaries, nor
    /// highlights in the summary card).
    private func markup(_ id: String) -> (marks: [AnnotatedPDF.Mark], notes: [String]) {
        let anns = annotations(id).filter { !$0.isFigureMark && !$0.isExplanation && !$0.isInSummary }
        let marks = anns.filter { !$0.isPaperNote }.map { a in
            AnnotatedPDF.Mark(passage: .init(a), color: (HighlightColor(rawValue: a.color) ?? .yellow).cgColor,
                              note: a.note.trimmingCharacters(in: .whitespacesAndNewlines),
                              modified: Date(timeIntervalSince1970: TimeInterval(a.modified) / 1000))
        }
        let notes = anns.filter(\.isPaperNote).map(\.note).filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        return (marks, notes)
    }

    /// Whether an annotated PDF of the paper would have anything in it: highlights or notes, or
    /// Pencil drawings (their files, here or still in iCloud).
    func hasMarkup(_ id: String) -> Bool {
        guard let p = paper(id), p.hasPdf else { return false }
        let m = markup(id)
        if !m.marks.isEmpty || !m.notes.isEmpty { return true }
        let folder = URL(fileURLWithPath: lib.expectedFilePath(id: id, kind: .pdf)).deletingLastPathComponent()
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        return names.contains { InkFiles.page(of: $0) != nil }
    }

    /// Makes the paper's annotated PDF in `dir` ("<author year - title> (annotated).pdf"), from
    /// the highlights and the drawings as they are now (an open reader's strokes not yet saved
    /// too). The PDF is read and written off the main thread.
    func annotatedPDF(_ id: String, in dir: URL) async -> AnnotatedExport {
        guard let p = paper(id) else { return .failed("This paper isn’t in your library.") }
        let src: URL
        switch await fetchFile(id, .pdf) {
        case .ready(let u): src = u
        case .missing: return .failed("This paper has no PDF.")
        case .failed(let why): return .failed(why)
        }
        let (marks, notes) = markup(id)
        let replacing = importedPDFMarkKeys(id)
        let ink = await PDFInk.current(folder: src.deletingLastPathComponent())
        let dest = dir.appendingPathComponent(SharePanel.fileName(p) + " (annotated).pdf")
        return await Task.detached(priority: .userInitiated) { () -> AnnotatedExport in
            guard let data = try? Data(contentsOf: src) else { return .failed("The PDF couldn’t be read.") }
            switch AnnotatedPDF.make(pdf: data, marks: marks, paperNotes: notes, ink: ink, replacing: replacing) {
            case .failure(.unreadable): return .failed("This PDF can’t be opened to write into (it may be locked with a password).")
            case .failure: return .failed("The annotated PDF couldn’t be written.")
            case .success(let (out, summary)):
                try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                try? FileManager.default.removeItem(at: dest)
                do { try out.write(to: dest, options: .atomic) } catch { return .failed("The annotated PDF couldn’t be saved: \(error.localizedDescription)") }
                return .ready(dest, summary)
            }
        }.value
    }
}

#if os(macOS)
extension LibraryModel {
    /// Export Annotated PDF… (the Mac reader's More menu): made, then saved where the user picks.
    func saveAnnotatedPDF(_ id: String) async {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("Lunta Share/Annotated", isDirectory: true)
        status = "Writing the highlights and ink into the PDF…"
        let made = await annotatedPDF(id, in: tmp)
        status = nil
        switch made {
        case .failed(let why): errorMessage = why
        case .ready(let u, let summary):
            let panel = NSSavePanel()
            panel.allowedContentTypes = [.pdf]
            panel.nameFieldStringValue = u.lastPathComponent
            panel.message = summary.text
            guard panel.runModal() == .OK, let dest = panel.url else { return }
            do {
                if FileManager.default.fileExists(atPath: dest.path) { _ = try FileManager.default.replaceItemAt(dest, withItemAt: u) }
                else { try FileManager.default.moveItem(at: u, to: dest) }
            } catch { errorMessage = "The annotated PDF couldn’t be saved: \(error.localizedDescription)" }
        }
    }
}
#endif

extension HighlightColor {
    /// The colour, for a PDF annotation.
    var cgColor: CGColor {
        #if os(macOS)
        NSColor(color).usingColorSpace(.sRGB)?.cgColor ?? NSColor.systemYellow.cgColor
        #else
        UIColor(color).cgColor
        #endif
    }
}

extension AnnotatedPDF.Summary {
    /// "12 highlights, 3 notes, ink on 4 pages", and what was left out.
    var text: String {
        var parts: [String] = []
        if highlights > 0 { parts.append(highlights == 1 ? "1 highlight" : "\(highlights) highlights") }
        if notes > 0 { parts.append(notes == 1 ? "1 note" : "\(notes) notes") }
        if inkPages > 0 { parts.append(inkPages == 1 ? "ink on 1 page" : "ink on \(inkPages) pages") }
        var s = parts.isEmpty ? "Nothing to add to the PDF" : parts.joined(separator: ", ")
        if notFound > 0 { s += notFound == 1 ? " · 1 highlight isn’t in the PDF’s text" : " · \(notFound) highlights aren’t in the PDF’s text" }
        return s
    }
}
