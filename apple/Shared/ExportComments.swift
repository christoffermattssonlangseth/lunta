import LuntaCore
import PDFKit
import SwiftUI
import UniformTypeIdentifiers

/// **Export Comments…** (Highlights & Notes): the paper's highlights and notes as a document for
/// co-reviewers or a supervisor, Markdown or PDF, each with its page and line in the PDF (the core's
/// `export_comments`; the PDF's lines read here with PDFKit). Nothing leaves the device.
struct ExportCommentsSheet: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    let paperID: String

    /// For a manuscript under review: not remembered, so it is chosen each time.
    @State private var leaveOutTitle = false
    @AppStorage("commentsIncludeBare") private var includeBare = true
    @AppStorage("commentsGroupByColour") private var groupByColour = false
    @AppStorage("commentsIncludeExplanations") private var includeExplanations = true
    @State private var lines: [TextLine]?
    @State private var result: CommentsExport?
    @State private var failure: String?
    #if os(macOS)
    @State private var saving: ExportFile?
    #else
    /// The Markdown and PDF files to share.
    @State private var files: (md: URL, pdf: URL)?
    #endif

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Toggle("Leave out the paper's title and authors", isOn: $leaveOutTitle)
                        .accessibilityIdentifier("comments-leave-out-title")
                    Toggle("Include highlights without a note", isOn: $includeBare)
                    Toggle("Include explanations", isOn: $includeExplanations)
                    Toggle("Group by color", isOn: $groupByColour)
                } footer: {
                    Text("Each highlight with its page and line in the PDF (the manuscript's line numbers when it has them), its section or figure, and your note. Explanations are marked as written by a language model. Made on this device.")
                }
                #if os(iOS)
                Section {
                    if let files {
                        ShareLink(item: files.pdf) { Label("Share PDF…", systemImage: "doc.richtext") }
                            .accessibilityIdentifier("comments-share-pdf")
                        ShareLink(item: files.md) { Label("Share Markdown…", systemImage: "doc.plaintext") }
                            .accessibilityIdentifier("comments-share-markdown")
                    }
                }
                #endif
                Section("Preview") {
                    if let failure {
                        Label(failure, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                    } else if let r = result {
                        Text(summary(r)).font(.footnote).foregroundStyle(.secondary)
                        ScrollView {
                            Text(r.markdown)
                                .font(.system(.caption, design: .monospaced))
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(minHeight: 160, maxHeight: 260)
                        .accessibilityIdentifier("comments-preview")
                    } else {
                        HStack { ProgressView(); Text("Finding each passage in the PDF…").foregroundStyle(.secondary) }
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Export Comments")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                #if os(macOS)
                ToolbarItem(placement: .confirmationAction) {
                    HStack {
                        Button("Save Markdown…") { if let r = result { saving = ExportFile(data: Data(r.markdown.utf8), type: Self.markdownType, name: r.fileName) } }
                        Button("Save PDF…") { if let r = result { saving = ExportFile(data: r.pdf, type: .pdf, name: r.fileName) } }
                            .keyboardShortcut(.defaultAction)
                    }
                    .disabled(result == nil)
                }
                #endif
            }
        }
        #if os(macOS)
        .frame(minWidth: 480, minHeight: 520)
        .fileExporter(isPresented: Binding(get: { saving != nil }, set: { if !$0 { saving = nil } }),
                      document: saving, contentType: saving?.type ?? .pdf, defaultFilename: saving?.name) { _ in saving = nil }
        #endif
        .task { await load() }
        .onChange(of: leaveOutTitle) { Task { await make() } }
        .onChange(of: includeBare) { Task { await make() } }
        .onChange(of: includeExplanations) { Task { await make() } }
        .onChange(of: groupByColour) { Task { await make() } }
    }

    static let markdownType = UTType(filenameExtension: "md") ?? .plainText

    private func summary(_ r: CommentsExport) -> String {
        var s = r.comments == 1 ? "1 highlight" : "\(r.comments) highlights"
        if r.notLocated > 0 { s += " · \(r.notLocated) not found in the PDF (shown with their section)" }
        return s
    }

    /// US Letter where it is the paper size, else A4.
    static var letter: Bool {
        ["US", "CA", "MX", "PH", "CL", "CO", "VE", "PR", "GT", "CR", "PA", "DO", "SV", "NI"].contains(Locale.current.region?.identifier ?? "")
    }

    private func load() async {
        let url = model.fileURL(paperID, .pdf)
        lines = await Task.detached { url.map(Self.pdfLines) ?? [] }.value
        await make()
    }

    private func make() async {
        guard let lines else { return }
        let lib = model.lib
        let id = paperID
        let opts = CommentsOptions(leaveOutTitle: leaveOutTitle, includeBare: includeBare, groupByColour: groupByColour, letter: Self.letter, includeExplanations: includeExplanations)
        do {
            let r = try await Task.detached { try lib.exportComments(paper: id, options: opts, pdfLines: lines) }.value
            result = r
            failure = nil
            #if os(iOS)
            if let md = file(r, "md", Data(r.markdown.utf8)), let pdf = file(r, "pdf", r.pdf) { files = (md, pdf) } else { files = nil }
            #endif
        } catch {
            failure = error.localizedDescription
        }
    }

    /// The PDF's lines (PDFKit), page coordinates from the top left.
    nonisolated static func pdfLines(_ url: URL) -> [TextLine] {
        guard let doc = PDFDocument(url: url) else { return [] }
        var lines: [TextLine] = []
        for i in 0..<doc.pageCount {
            guard let page = doc.page(at: i) else { continue }
            let box = page.bounds(for: .mediaBox)
            for s in page.selection(for: box)?.selectionsByLine() ?? [] {
                guard let t = s.string?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty else { continue }
                let r = s.bounds(for: page)
                lines.append(TextLine(page: UInt32(i), text: t, left: Double(r.minX - box.minX), top: Double(box.maxY - r.maxY),
                                      right: Double(r.maxX - box.minX), bottom: Double(box.maxY - r.minY)))
            }
        }
        return lines
    }

    #if os(iOS)
    /// The document as a file to share, in a folder of its own (the name is the file's).
    private func file(_ r: CommentsExport, _ ext: String, _ data: Data) -> URL? {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("Comments", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(r.fileName).appendingPathExtension(ext)
        return (try? data.write(to: url, options: .atomic)) != nil ? url : nil
    }
    #endif
}

/// A file to save (Markdown or PDF).
struct ExportFile: FileDocument {
    static var readableContentTypes: [UTType] { [.pdf, ExportCommentsSheet.markdownType] }
    var data: Data
    var type: UTType
    var name: String
    init(data: Data, type: UTType, name: String) {
        self.data = data
        self.type = type
        self.name = name
    }
    init(configuration: ReadConfiguration) throws {
        data = configuration.file.regularFileContents ?? Data()
        type = configuration.contentType
        name = ""
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: data)
    }
}
