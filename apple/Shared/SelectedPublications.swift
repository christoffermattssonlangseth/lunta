import SwiftUI
import UniformTypeIdentifiers
import LuntaCore

// Selected Publications: a few of your own papers for a grant application or CV, numbered, in a
// citation style, your name in bold, an optional contribution statement under each (core/src/
// selected.rs). The name is kept on this device only (user defaults): not in the library, not
// synced, never sent anywhere. The statements are kept with the papers (synced) to use again.

struct SelectedPublicationsRequest: Identifiable {
    let id = UUID()
    /// Papers to start with (a selection), in order.
    let ids: [String]
}

@MainActor
final class SelectedPublicationsUI: ObservableObject {
    static let shared = SelectedPublicationsUI()
    @Published var request: SelectedPublicationsRequest?

    func open(_ ids: [String] = []) {
        request = SelectedPublicationsRequest(ids: ids)
    }

    static let nameKey = "selectedPublicationsName"
    static let maxKey = "selectedPublicationsMax"
    static let styleKey = "selectedPublicationsStyle"
}

/// An HTML file to save (opens in Word, Pages and Google Docs as a numbered list).
struct HTMLFile: FileDocument {
    static var readableContentTypes: [UTType] { [.html] }
    var text: String
    init(text: String) { self.text = text }
    init(configuration: ReadConfiguration) throws {
        text = String(data: configuration.file.regularFileContents ?? Data(), encoding: .utf8) ?? ""
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: Data(text.utf8))
    }
}

struct SelectedPublicationsView: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    let request: SelectedPublicationsRequest
    @AppStorage(SelectedPublicationsUI.nameKey) private var name = ""
    @AppStorage(SelectedPublicationsUI.maxKey) private var maxCount = 5
    @AppStorage(SelectedPublicationsUI.styleKey) private var styleKey = "apa"
    @State private var ids: [String] = []
    /// Contribution statements as typed (saved to the library when the list is copied or closed).
    @State private var statements: [String: String] = [:]
    @State private var result: SelectedPublications?
    @State private var copied: String?
    @State private var saving = false
    @State private var editing: String?

    private var style: CitationStyle { citationStyles().first { $0.key == styleKey }?.style ?? .apa }
    /// The library's papers by your name not in the list yet (for Add One of Your Papers).
    @State private var yours: [Paper] = []

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Your name", text: $name, prompt: Text("e.g. Anna Svensson; A. K. Svensson"))
                        .autocorrectionDisabled()
                        .onSubmit { render() }
                    Text("Shown in bold in each paper’s authors. Write other forms of it after a semicolon. Kept on this device only: not synced, never sent anywhere.")
                        .font(.caption).foregroundStyle(.secondary)
                    Picker("Style", selection: $styleKey) {
                        ForEach(citationStyles(), id: \.key) { Text($0.name).tag($0.key) }
                    }
                    Stepper("Up to \(maxCount) papers", value: $maxCount, in: 1...30)
                }
                Section {
                    ForEach(Array(ids.enumerated()), id: \.element) { i, id in row(i, id) }
                        .onMove { from, to in ids.move(fromOffsets: from, toOffset: to); render() }
                    if ids.count < maxCount {
                        Menu("Add One of Your Papers") {
                            ForEach(yours.prefix(40), id: \.id) { p in
                                Button("\(p.meta.date.prefix(4)) · \(p.meta.title)") { add(p.id) }
                            }
                        }
                        .disabled(yours.isEmpty)
                    }
                } header: {
                    Text("Papers (\(ids.count) of up to \(maxCount))")
                } footer: {
                    if ids.count > maxCount {
                        Text("More papers than the \(maxCount) you set: the first \(maxCount) are in the list.").foregroundStyle(.orange)
                    } else if name.trimmingCharacters(in: .whitespaces).isEmpty {
                        Text("Write your name to find your papers.")
                    }
                }
                if let result {
                    Section("Preview") {
                        if !result.notFound.isEmpty {
                            Text("Your name isn’t among the authors of \(result.notFound.count == 1 ? "1 paper" : "\(result.notFound.count) papers"). Check how it is written there and add that form after a semicolon.")
                                .font(.callout).foregroundStyle(.orange)
                        }
                        Text(preview(result.markdown)).textSelection(.enabled)
                    }
                    Section {
                        HStack {
                            Button("Copy") { copyRich(result) }
                            Button("Copy as Markdown") { copyPlain(result.markdown, "Copied as Markdown.") }
                            Button("Copy as Plain Text") { copyPlain(result.plain, "Copied as plain text.") }
                            Button("Save for Word…") { saving = true }
                        }
                        .buttonStyle(.borderless)
                        if let copied { Text(copied).font(.caption).foregroundStyle(.secondary) }
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Selected Publications")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { saveStatements(); dismiss() } }
                #if os(iOS)
                ToolbarItem(placement: .primaryAction) { EditButton() }
                #endif
            }
            .fileExporter(isPresented: $saving, document: HTMLFile(text: result?.html ?? ""), contentType: .html,
                          defaultFilename: "Selected publications") { _ in }
        }
        .onAppear {
            ids = request.ids.filter { model.paper($0) != nil }
            for id in ids { statements[id] = model.lib.contribution(id: id) }
            render()
        }
        .onChange(of: styleKey) { render() }
        .onChange(of: name) { render() }
        .onChange(of: maxCount) { render() }
        #if os(macOS)
        .frame(minWidth: 640, minHeight: 620)
        #endif
    }

    @ViewBuilder private func row(_ i: Int, _ id: String) -> some View {
        if let p = model.paper(id) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .firstTextBaseline) {
                    Text("\(i + 1).").monospacedDigit().foregroundStyle(i < maxCount ? .primary : .secondary)
                    Text(p.meta.title).lineLimit(2)
                    Spacer()
                    #if os(macOS)
                    Button { move(i, by: -1) } label: { Image(systemName: "chevron.up") }
                        .buttonStyle(.borderless).disabled(i == 0).help("Move Up")
                    Button { move(i, by: 1) } label: { Image(systemName: "chevron.down") }
                        .buttonStyle(.borderless).disabled(i == ids.count - 1).help("Move Down")
                    #endif
                    Button { remove(id) } label: { Image(systemName: "minus.circle") }
                        .buttonStyle(.borderless).help("Remove from the List")
                }
                TextField("Your contribution (optional, kept for next time)", text: Binding(
                    get: { statements[id] ?? "" },
                    set: { statements[id] = $0 }), axis: .vertical)
                    .lineLimit(1...4)
                    .onSubmit { saveStatements(); render() }
                    .font(.callout)
            }
            .padding(.vertical, 2)
        }
    }

    private func add(_ id: String) {
        ids.append(id)
        statements[id] = model.lib.contribution(id: id)
        render()
    }

    private func remove(_ id: String) {
        saveStatements()
        ids.removeAll { $0 == id }
        render()
    }

    private func move(_ i: Int, by d: Int) {
        let j = i + d
        guard ids.indices.contains(j) else { return }
        ids.swapAt(i, j)
        render()
    }

    /// The statements typed, into the library (synced), where they changed.
    private func saveStatements() {
        for (id, text) in statements where text.trimmingCharacters(in: .whitespacesAndNewlines) != model.lib.contribution(id: id) {
            try? model.lib.setContribution(id: id, text: text)
        }
    }

    private func render() {
        let me = name.trimmingCharacters(in: .whitespaces)
        yours = me.isEmpty ? [] : model.lib.papersByAuthor(myName: me).filter { !ids.contains($0.id) }
        let shown = Array(ids.prefix(maxCount))
        guard !shown.isEmpty else { result = nil; return }
        let papers = shown.compactMap { id in model.paper(id).map { SelectedPaper(paper: $0, contribution: statements[id] ?? "") } }
        result = selectedPublications(papers: papers, myName: name, style: style)
        copied = nil
    }

    private func preview(_ markdown: String) -> AttributedString {
        (try? AttributedString(markdown: markdown, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(markdown)
    }

    /// Formatted text (Word, Pages, Mail, a grant portal's rich text box) with plain text beside it.
    private func copyRich(_ r: SelectedPublications) {
        saveStatements()
        let data = Data(r.html.utf8)
        #if os(macOS)
        let pb = NSPasteboard.general
        pb.clearContents()
        if let rich = NSAttributedString(html: data, documentAttributes: nil),
           let rtf = rich.rtf(from: NSRange(location: 0, length: rich.length)) {
            pb.setData(rtf, forType: .rtf)
        }
        pb.setString(r.html, forType: .html)
        pb.setString(r.plain, forType: .string)
        #else
        var item: [String: Any] = [UTType.html.identifier: r.html, UTType.utf8PlainText.identifier: r.plain]
        if let rich = try? NSAttributedString(data: data, options: [.documentType: NSAttributedString.DocumentType.html, .characterEncoding: String.Encoding.utf8.rawValue], documentAttributes: nil),
           let rtf = try? rich.data(from: NSRange(location: 0, length: rich.length), documentAttributes: [.documentType: NSAttributedString.DocumentType.rtf]) {
            item[UTType.rtf.identifier] = rtf
        }
        UIPasteboard.general.items = [item]
        #endif
        copied = "Copied as formatted text."
    }

    private func copyPlain(_ s: String, _ message: String) {
        saveStatements()
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(s, forType: .string)
        #else
        UIPasteboard.general.string = s
        #endif
        copied = message
    }
}

/// The Selected Publications sheet, on the library window (Mac) and the library (iPhone, iPad).
struct SelectedPublicationsSheet: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var ui = SelectedPublicationsUI.shared
    #if os(iOS)
    @Environment(\.luntaScene) private var scene
    #endif

    func body(content: Content) -> some View {
        #if os(iOS)
        content.sheet(item: $ui.request.inScene("selectedPublications", scene, id: { AnyHashable($0.id) })) { r in
            SelectedPublicationsView(request: r).environmentObject(model)
        }
        #else
        content.sheet(item: $ui.request) { r in SelectedPublicationsView(request: r).environmentObject(model) }
        #endif
    }
}

extension View {
    func selectedPublicationsSheet() -> some View { modifier(SelectedPublicationsSheet()) }
}
