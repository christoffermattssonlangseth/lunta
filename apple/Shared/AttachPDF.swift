import SwiftUI
import LuntaCore

/// A PDF waiting for "Replace PDF?" before it goes onto a paper that already has one: a file
/// picked or dropped (`url`), or one already read (`data`: a PDF added for a paper that kept
/// another, from the Added card). `warning`: what replacing does to the highlights made in the
/// PDF it has (the core's `pdfReplaceImpact`).
struct PendingPDF: Identifiable, Equatable {
    let id = UUID()
    var url: URL? = nil
    var data: Data? = nil
    let paperID: String
    let title: String
    var warning = ""
}

extension LibraryModel {
    /// Attaches a PDF to this paper (replacing any it had) and makes the reading view if it has none.
    @discardableResult
    func attachPDF(_ url: URL, to id: String) async -> Bool {
        guard let data = Self.readPDF(url) else {
            errorMessage = "“\(url.lastPathComponent)” isn't a readable PDF."
            return false
        }
        return await attachPDF(data: data, to: id)
    }

    /// `attachPDF` for a PDF already read.
    @discardableResult
    func attachPDF(data: Data, to id: String) async -> Bool {
        status = "Adding the PDF…"
        defer { status = nil }
        let lib = self.lib
        do {
            try await Task.detached { try lib.attachFile(id: id, kind: .pdf, data: data) }.value
        } catch {
            errorMessage = error.readable
            return false
        }
        reload()
        if lib.paper(id: id)?.hasEpub == false {
            status = "Making the reading view…"
            await makeReadingView(id)
            reload()
        }
        return true
    }

    /// The file's bytes if it is a PDF (a file picked from Files or another app's folder included).
    nonisolated static func readPDF(_ url: URL) -> Data? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url), data.starts(with: Array("%PDF".utf8)) else { return nil }
        return data
    }

    /// Attaches right away, or asks first when the paper already has a PDF, saying what
    /// replacing it does to the highlights and drawings made in it.
    func offerPDF(_ url: URL, to p: Paper, pending: Binding<PendingPDF?>) {
        if p.hasPdf {
            let data = Self.readPDF(url)
            let warning = lib.pdfReplaceImpact(id: p.id, data: data).warning
            pending.wrappedValue = PendingPDF(url: url, data: data, paperID: p.id, title: p.meta.title, warning: warning)
        } else {
            Task { await attachPDF(url, to: p.id) }
        }
    }

    /// Replace PDF… for a PDF that was added for a paper that kept its own (the Added card):
    /// asks first, in the library window (`replacePDFRequest`).
    func offerReplacement(_ data: Data, for id: String) {
        guard let p = paper(id) else { return }
        let warning = lib.pdfReplaceImpact(id: id, data: data).warning
        replacePDFRequest = PendingPDF(data: data, paperID: id, title: p.meta.title, warning: warning)
    }
}

/// The "Replace PDF?" question for `offerPDF` and `offerReplacement`.
struct ReplacePDFConfirm: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @Binding var pending: PendingPDF?

    func body(content: Content) -> some View {
        content.confirmationDialog("Replace the PDF of “\(pending?.title ?? "")”?",
                                   isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }),
                                   titleVisibility: .visible) {
            Button("Replace PDF") {
                if let p = pending {
                    pending = nil
                    Task {
                        if let data = p.data { await model.attachPDF(data: data, to: p.paperID) }
                        else if let url = p.url { await model.attachPDF(url, to: p.paperID) }
                    }
                }
            }
            Button("Cancel", role: .cancel) { pending = nil }
        } message: {
            Text(pending?.warning.isEmpty == false ? pending!.warning : "The paper keeps its details, reading view, highlights and notes; only the PDF changes.")
        }
    }
}
