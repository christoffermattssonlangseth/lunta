import SwiftUI
import PDFKit
import LuntaCore

/// Import Highlights from PDF: highlights and notes made in another app (Preview, Acrobat, Mendeley,
/// Zotero's export, GoodNotes…) that are in a paper's PDF, read with PDFKit (PDFMarkReader.swift)
/// and made Lunta highlights by the core (`pdfmarks`), so they are listed, searched, outlined,
/// cited and synced like any. Never silently: the marks are shown first, to choose from (a review
/// manuscript's PDF can have an editor's comments in it). Offered when a PDF with marks is added
/// (the Mac's Added card) and in the reader's More menu.
extension LibraryModel {
    /// What a paper's PDF has: all its marks (replies included), and the highlights the core would
    /// make of those not imported yet and not already highlights of the paper.
    struct PDFMarksFound {
        let marks: [PdfMark]
        let offered: [PdfMarkImport]
    }

    /// Reads the paper's PDF (downloaded first if it's in iCloud or Google Drive) for its marks.
    func pdfMarksToImport(_ id: String) async -> Result<PDFMarksFound, PDFMarksProblem> {
        let url: URL
        switch await fetchFile(id, .pdf) {
        case .ready(let u): url = u
        case .missing: return .failure(.init(message: "This paper has no PDF."))
        case .failed(let why): return .failure(.init(message: why))
        }
        let read = await Task.detached(priority: .userInitiated) { () -> [PDFMarkReader.Mark]? in
            guard let doc = PDFDocument(url: url), !doc.isLocked else { return nil }
            return PDFMarkReader.read(doc)
        }.value
        guard let read else { return .failure(.init(message: "The PDF couldn’t be opened (it may be locked with a password).")) }
        let marks = read.map(Self.pdfMark)
        return .success(PDFMarksFound(marks: marks, offered: lib.pdfMarksToImport(paper: id, marks: marks)))
    }

    /// Imports the chosen marks; returns how many highlights and notes were added.
    @discardableResult
    func importPDFMarks(_ id: String, _ found: PDFMarksFound, chosen: Set<String>) -> Int {
        do {
            let saved = try lib.importPdfMarks(paper: id, marks: found.marks, chosen: Array(chosen))
            annotationsChanged()
            return saved.count
        } catch {
            errorMessage = error.readable
            return 0
        }
    }

    /// The keys of the paper's PDF marks imported so far (on any device).
    func importedPDFMarkKeys(_ id: String) -> Set<String> {
        Set(lib.importedPdfMarks(paper: id).map(\.key))
    }

    /// How many highlights and notes from other apps a PDF has (quick: their words aren't read).
    nonisolated static func otherAppsMarks(in data: Data) -> Int {
        guard let doc = PDFDocument(data: data), !doc.isLocked else { return 0 }
        var n = 0
        for i in 0..<doc.pageCount {
            guard let page = doc.page(at: i) else { continue }
            // a reply goes into its mark's note
            n += PDFMarkReader.marks(on: page, index: i, of: doc).filter(\.replyTo.isEmpty).count
        }
        return n
    }

    nonisolated static func pdfMark(_ m: PDFMarkReader.Mark) -> PdfMark {
        PdfMark(key: m.key, page: UInt32(m.page), kind: m.kind, quote: m.quote, prefix: m.prefix, suffix: m.suffix,
                spans: m.spans, start: Int64(m.start), note: m.note, color: m.color, author: m.author, date: m.date,
                replyTo: m.replyTo)
    }
}

struct PDFMarksProblem: Error { let message: String }

/// A paper whose PDF's marks are to be reviewed for import (a sheet's item).
struct PDFMarksRequest: Identifiable, Equatable {
    let paperID: String
    var id: String { paperID }
}

/// A PDF just added that has highlights or notes from another app.
struct PDFMarksOffer: Identifiable, Equatable {
    let paperID: String
    let title: String
    let count: Int
    var id: String { paperID }
}

/// iPhone and iPad: after adding a PDF with highlights or notes from another app, the library says
/// so and offers Import Highlights… (the Mac's Added card does it there). Never imports unasked.
struct PDFMarksOfferAlert: ViewModifier {
    @ObservedObject var model: LibraryModel

    func body(content: Content) -> some View {
        content
            .alert("Highlights in the PDF", isPresented: Binding(get: { model.pdfMarksOffer != nil }, set: { if !$0 { model.pdfMarksOffer = nil } }),
                   presenting: model.pdfMarksOffer) { o in
                Button("Import Highlights…") { model.pdfMarksOffer = nil; model.pdfMarksRequest = PDFMarksRequest(paperID: o.paperID) }
                Button("Not Now", role: .cancel) { model.pdfMarksOffer = nil }
            } message: { o in
                Text("“\(o.title)” has \(o.count == 1 ? "a highlight or note" : "\(o.count) highlights and notes") made in another app. You can choose which to add to the paper’s highlights.")
            }
            .sheet(item: $model.pdfMarksRequest) { r in ImportPDFMarksSheet(paperID: r.paperID).environmentObject(model) }
    }
}

/// The review step: the PDF's highlights and notes from other apps, each with its page, kind,
/// author and comment, all chosen at first; Import adds the chosen ones.
struct ImportPDFMarksSheet: View {
    let paperID: String
    var onDone: (Int) -> Void = { _ in }
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @State private var found: LibraryModel.PDFMarksFound?
    @State private var problem: String?
    @State private var chosen: Set<String> = []

    var body: some View {
        NavigationStack {
            content
                .navigationTitle("Import Highlights from PDF")
                #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
                #endif
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button(chosen.isEmpty ? "Import" : "Import \(chosen.count)") {
                            guard let found else { return }
                            let n = model.importPDFMarks(paperID, found, chosen: chosen)
                            onDone(n)
                            dismiss()
                        }
                        .disabled(chosen.isEmpty)
                    }
                }
        }
        #if os(macOS)
        .frame(minWidth: 520, minHeight: 460)
        #endif
        .task {
            switch await model.pdfMarksToImport(paperID) {
            case .success(let f):
                found = f
                chosen = Set(f.offered.map(\.key))
            case .failure(let p): problem = p.message
            }
        }
    }

    @ViewBuilder private var content: some View {
        if let problem {
            ContentUnavailableView("Can’t Read the PDF", systemImage: "exclamationmark.triangle", description: Text(problem))
        } else if let found {
            if found.offered.isEmpty {
                ContentUnavailableView(found.marks.isEmpty ? "No Highlights in This PDF" : "Already Imported",
                                       systemImage: "highlighter",
                                       description: Text(found.marks.isEmpty
                                                         ? "This PDF has no highlights or notes made in another app."
                                                         : "This PDF’s highlights and notes are in Lunta already."))
            } else {
                List {
                    Section {
                        ForEach(found.offered, id: \.key) { o in row(o) }
                    } header: {
                        HStack {
                            Text(found.offered.count == 1 ? "1 highlight or note made in another app" : "\(found.offered.count) highlights and notes made in another app")
                            Spacer()
                            Button(chosen.count == found.offered.count ? "Select None" : "Select All") {
                                chosen = chosen.count == found.offered.count ? [] : Set(found.offered.map(\.key))
                            }
                            .buttonStyle(.borderless)
                            .font(.caption)
                        }
                    } footer: {
                        Text("Choose the ones to add to the paper’s highlights. They sync to your other devices. The PDF itself isn’t changed.")
                    }
                }
            }
        } else {
            ProgressView("Reading the PDF…").frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func row(_ o: PdfMarkImport) -> some View {
        let on = Binding(get: { chosen.contains(o.key) }, set: { v in if v { chosen.insert(o.key) } else { chosen.remove(o.key) } })
        let h = o.highlight
        return Toggle(isOn: on) {
            HStack(alignment: .top, spacing: 8) {
                RoundedRectangle(cornerRadius: 2)
                    .fill((HighlightColor(rawValue: h.color) ?? .yellow).color)
                    .frame(width: 4)
                VStack(alignment: .leading, spacing: 3) {
                    if !h.quote.isEmpty { Text(h.quote).lineLimit(4) }
                    if !h.note.isEmpty {
                        Text(h.note).lineLimit(4).foregroundStyle(h.quote.isEmpty ? .primary : .secondary)
                            .font(h.quote.isEmpty ? .body : .callout)
                    }
                    Text(caption(o)).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        #if os(macOS)
        .toggleStyle(.checkbox)
        #endif
    }

    private func caption(_ o: PdfMarkImport) -> String {
        let kind: String
        switch o.kind {
        case "underline": kind = "Underline"
        case "strikeout": kind = "Strikethrough"
        case "squiggly": kind = "Squiggly underline"
        case "note": kind = "Note"
        case "text": kind = "Text box"
        default: kind = "Highlight"
        }
        var parts = ["Page \(o.page + 1)", kind]
        if !o.author.isEmpty { parts.append(o.author) }
        let t = o.highlight.created
        if t > 0 { parts.append(Date(timeIntervalSince1970: TimeInterval(t) / 1000).formatted(date: .abbreviated, time: .omitted)) }
        return parts.joined(separator: " · ")
    }
}
