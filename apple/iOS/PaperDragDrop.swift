import SwiftUI
import LuntaCore
import UniformTypeIdentifiers

// Dragging papers out of the library and dropping PDFs (and papers) into it, on the iPhone and iPad.

extension UTType {
    /// A paper of this library, dragged inside Lunta (a row to a folder or tag in the sidebar, or
    /// to another Lunta window): its id. Seen only by Lunta (declared in the app's Info.plist).
    static let luntaPaper = UTType(exportedAs: "com.cmlangseth.margins.paper", conformingTo: .data)
}

/// What a paper row gives a drag: for Lunta, the paper; for other apps, in this order, its PDF
/// (a file: Files, Mail, Notes…), its citation (text: a document being written) and its DOI link
/// (Safari, a message). The PDF is only got ready (downloaded from iCloud or Google Drive, copied
/// under a readable name) if the drop asks for it.
enum PaperDrag {
    /// The window the last paper drag started in: a window doesn't take its own papers (a row
    /// dragged to the sidebar would otherwise light up the whole window as a target), only the
    /// sidebar's places do.
    @MainActor static var origin: UUID?

    @MainActor static func provider(_ p: Paper, model: LibraryModel, scene: UUID?) -> NSItemProvider {
        origin = scene
        let item = NSItemProvider()
        let id = p.id
        let payload = (try? JSONEncoder().encode([id])) ?? Data()
        item.registerDataRepresentation(forTypeIdentifier: UTType.luntaPaper.identifier, visibility: .ownProcess) { done in
            done(payload, nil)
            return nil
        }
        let name = SharePanel.fileName(p)
        if p.hasPdf {
            item.registerFileRepresentation(forTypeIdentifier: UTType.pdf.identifier, fileOptions: [], visibility: .all) { done in
                let progress = Progress(totalUnitCount: 1)
                Task { @MainActor in
                    switch await model.fetchFile(id, .pdf) {
                    case .ready(let src):
                        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("Dragged/\(UUID().uuidString)", isDirectory: true)
                        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                        let dest = dir.appendingPathComponent(name + ".pdf")
                        do {
                            try FileManager.default.copyItem(at: src, to: dest)
                            done(dest, false, nil)
                        } catch { done(nil, false, error) }
                    case .missing: done(nil, false, CocoaError(.fileNoSuchFile))
                    case .failed(let why): done(nil, false, NSError(domain: "Lunta", code: 1, userInfo: [NSLocalizedDescriptionKey: why]))
                    }
                    progress.completedUnitCount = 1
                }
                return progress
            }
        }
        let citation = model.citation(id, .apa)
        if !citation.isEmpty { item.registerObject(citation as NSString, visibility: .all) }
        if let link = link(p) { item.registerObject(link as NSURL, visibility: .all) }
        item.suggestedName = name
        return item
    }

    /// A reference from a PDF's citation card: its text, its link, and the paper when it is in
    /// the library.
    @MainActor static func citation(_ text: String, link: URL?, paperID: String?) -> NSItemProvider {
        origin = nil   // (a cited paper: any window may open it)
        let item = NSItemProvider()
        if let paperID, let payload = try? JSONEncoder().encode([paperID]) {
            item.registerDataRepresentation(forTypeIdentifier: UTType.luntaPaper.identifier, visibility: .ownProcess) { done in
                done(payload, nil)
                return nil
            }
        }
        item.registerObject(text as NSString, visibility: .all)
        if let link { item.registerObject(link as NSURL, visibility: .all) }
        return item
    }

    /// The paper's DOI link, or its web address.
    static func link(_ p: Paper) -> URL? {
        if !p.meta.doi.isEmpty { return URL(string: "https://doi.org/\(p.meta.doi)") }
        return URL(string: p.meta.url).flatMap { $0.scheme?.hasPrefix("http") == true ? $0 : nil }
    }

    /// Reads the papers out of dropped items. The loads start now, as a drop must (its items are
    /// only there while the drop is being performed); `then` gets the ids on the main thread.
    static func load(_ providers: [NSItemProvider], then: @escaping @MainActor ([String]) -> Void) {
        let group = DispatchGroup()
        let lock = NSLock()
        var ids: [[String]] = Array(repeating: [], count: providers.count)
        for (i, p) in providers.enumerated() where p.hasItemConformingToTypeIdentifier(UTType.luntaPaper.identifier) {
            group.enter()
            _ = p.loadDataRepresentation(forTypeIdentifier: UTType.luntaPaper.identifier) { data, _ in
                let got = data.flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
                lock.lock(); ids[i] = got; lock.unlock()
                group.leave()
            }
        }
        group.notify(queue: .main) {
            let all = ids.flatMap { $0 }.reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
            MainActor.assumeIsolated { then(all) }
        }
    }
}

/// PDFs dropped from Files or another app, copied out while the drop lasts.
enum PDFDrop {
    /// One dropped item: a copy of its PDF here, or why not.
    enum Staged {
        case file(URL)
        case failed(name: String, why: String)
    }

    /// Where dropped PDFs wait to be added (removed once they are).
    static let staging = FileManager.default.temporaryDirectory.appendingPathComponent("Dropped PDFs", isDirectory: true)

    /// Copies each item's PDF to the staging folder. Every load starts here, in the drop's perform
    /// callback, as UIKit and SwiftUI require: started later (in a task, after the callback
    /// returned) the items were often gone and the drop did nothing. A PDF is asked for as a
    /// file, which is also how a provider with only the PDF's data hands it over; an item that is
    /// only a file's URL (from some apps) is copied from there. `then` gets the results, in the
    /// items' order, on the main thread.
    static func stage(_ providers: [NSItemProvider], then: @escaping @MainActor ([Staged]) -> Void) {
        let group = DispatchGroup()
        let lock = NSLock()
        var out = [Staged?](repeating: nil, count: providers.count)
        func set(_ i: Int, _ s: Staged) { lock.lock(); out[i] = s; lock.unlock(); group.leave() }
        for (i, p) in providers.enumerated() {
            let label = p.suggestedName ?? "Item \(i + 1)"
            group.enter()
            if p.hasItemConformingToTypeIdentifier(UTType.pdf.identifier) {
                _ = p.loadFileRepresentation(forTypeIdentifier: UTType.pdf.identifier) { url, error in
                    // the file is only there until this returns: copied now
                    guard let url else { set(i, .failed(name: label, why: error?.localizedDescription ?? "The PDF couldn’t be read")); return }
                    set(i, copy(url, named: p.suggestedName ?? url.deletingPathExtension().lastPathComponent).map { .file($0) }
                        ?? .failed(name: label, why: "The PDF couldn’t be copied"))
                }
            } else if p.canLoadObject(ofClass: URL.self) {
                _ = p.loadObject(ofClass: URL.self) { url, _ in
                    guard let url, url.isFileURL else { set(i, .failed(name: label, why: "Not a PDF")); return }
                    let isPDF = url.pathExtension.lowercased() == "pdf"
                        || (try? url.resourceValues(forKeys: [.contentTypeKey]))?.contentType?.conforms(to: .pdf) == true
                    guard isPDF else { set(i, .failed(name: url.lastPathComponent, why: "Not a PDF")); return }
                    let scoped = url.startAccessingSecurityScopedResource()
                    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                    var copied: URL?
                    var err: NSError?
                    NSFileCoordinator().coordinate(readingItemAt: url, options: .withoutChanges, error: &err) { u in
                        copied = copy(u, named: url.deletingPathExtension().lastPathComponent)
                    }
                    set(i, copied.map { .file($0) } ?? .failed(name: url.lastPathComponent, why: "The PDF couldn’t be read"))
                }
            } else {
                set(i, .failed(name: label, why: "Not a PDF"))
            }
        }
        group.notify(queue: .main) {
            let results = out.enumerated().map { $0.element ?? .failed(name: "Item \($0.offset + 1)", why: "Not a PDF") }
            MainActor.assumeIsolated { then(results) }
        }
    }

    /// A copy in a folder of its own (two drops of files with the same name don't meet), named
    /// as the file was.
    private static func copy(_ src: URL, named name: String) -> URL? {
        let dir = staging.appendingPathComponent(UUID().uuidString, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let clean = name.replacingOccurrences(of: "/", with: "-").trimmingCharacters(in: .whitespaces)
            let dest = dir.appendingPathComponent((clean.isEmpty ? "Dropped" : clean) + ".pdf")
            try FileManager.default.copyItem(at: src, to: dest)
            return dest
        } catch { return nil }
    }

    /// Adds the staged PDFs to the library (read and converted off the main thread), and gives
    /// back what happened to each item, the ones that weren't PDFs too.
    @MainActor static func add(_ staged: [Staged], to model: LibraryModel) async -> [LibraryModel.AddOutcome] {
        let urls = staged.compactMap { if case .file(let u) = $0 { return u } else { return nil } }
        var added = urls.isEmpty ? [] : await model.addPDFs(urls)
        for u in urls { try? FileManager.default.removeItem(at: u.deletingLastPathComponent()) }
        var out: [LibraryModel.AddOutcome] = []
        for s in staged {
            switch s {
            case .file: if !added.isEmpty { out.append(added.removeFirst()) }
            case .failed(let name, let why): out.append(.init(file: name, kind: .failed, paperID: nil, title: why))
            }
        }
        return out
    }
}

/// A library window as a drop target: PDFs from Files or another app are added to the library,
/// and (`onPapers`) papers dragged from Lunta (another window's list) are handed over. The whole
/// window takes the drop, at any width: in a narrow window the list may not be showing at all.
/// What happened to each dropped PDF shows in a card at the bottom (added, already in the
/// library, or why not), with a button to open it.
struct LibraryDropTarget: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.luntaScene) private var scene
    /// Papers dragged from Lunta, dropped here; nil: not taken (one window: there is nowhere
    /// else they could come from).
    var onPapers: (([String]) -> Void)?
    /// A PDF just added: shown (Open in the results card, or the only PDF of a drop).
    var onOpen: (String) -> Void
    @State private var targeted: Kind?
    @State private var outcomes: [LibraryModel.AddOutcome] = []

    enum Kind { case pdfs, papers }

    func body(content: Content) -> some View {
        content
            .onDrop(of: [.luntaPaper, .pdf, .fileURL], delegate: Delegate(model: model, onPapers: onPapers, scene: scene, targeted: $targeted, done: { out in
                outcomes = out
                // one PDF added: opened, as before; several: the card says what each was
                if out.count == 1, let id = out[0].paperID { onOpen(id) }
            }))
            .overlay {
                if let targeted {
                    RoundedRectangle(cornerRadius: 16)
                        .strokeBorder(Color.luntaTeal, style: StrokeStyle(lineWidth: 3, dash: [8, 6]))
                        .background(Color.luntaTeal.opacity(0.08), in: RoundedRectangle(cornerRadius: 16))
                        .overlay {
                            Label(targeted == .papers ? "Open Here" : "Add PDF to Lunta", systemImage: targeted == .papers ? "doc.text" : "doc.badge.plus")
                                .font(.headline).foregroundStyle(Color.luntaTeal)
                                .padding(.horizontal, 16).padding(.vertical, 10)
                                .background(.regularMaterial, in: Capsule())
                        }
                        .padding(10)
                        .allowsHitTesting(false)
                        .accessibilityIdentifier("drop-hint")
                }
            }
            .overlay(alignment: .bottom) {
                if !outcomes.isEmpty {
                    AddedPDFsCard(outcomes: $outcomes, onOpen: onOpen)
                        .padding(.horizontal, 12).padding(.bottom, 56)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(.easeOut(duration: 0.18), value: targeted)
            .animation(.spring(duration: 0.3), value: outcomes)
            // the card's Replace PDF… (asked here: the card closes by itself)
            .modifier(ReplacePDFConfirm(pending: $model.replacePDFRequest))
            #if DEBUG
            .task { await dropForTest() }
            #endif
    }

    #if DEBUG
    /// UI tests (`-dropTestItems`, DragDropTests): a drop of a PDF given as a file, one given only
    /// as data, and a text that isn't a PDF, through the same staging and adding as a real drop
    /// (a test can't drag from another app). Once, in the first window.
    private static var droppedForTest = false
    private func dropForTest() async {
        guard ProcessInfo.processInfo.arguments.contains("-dropTestItems"), !Self.droppedForTest else { return }
        Self.droppedForTest = true
        try? await Task.sleep(for: .seconds(1.5))
        let asFile = NSItemProvider()
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("Dropped one.pdf")
        try? UITestFixture.pdf("Dropped one").write(to: file)
        asFile.registerFileRepresentation(forTypeIdentifier: UTType.pdf.identifier, fileOptions: [], visibility: .all) { done in
            done(file, false, nil); return nil
        }
        asFile.suggestedName = "Dropped one"
        let asData = NSItemProvider()
        let data = UITestFixture.pdf("Dropped two")
        asData.registerDataRepresentation(forTypeIdentifier: UTType.pdf.identifier, visibility: .all) { done in done(data, nil); return nil }
        asData.suggestedName = "Dropped two"
        let text = NSItemProvider(object: "not a PDF" as NSString)
        text.suggestedName = "A note"
        let m = model
        PDFDrop.stage([asFile, asData, text]) { staged in
            Task { @MainActor in outcomes = await PDFDrop.add(staged, to: m) }
        }
    }
    #endif

    private struct Delegate: DropDelegate {
        let model: LibraryModel
        let onPapers: (([String]) -> Void)?
        let scene: UUID?
        @Binding var targeted: Kind?
        let done: ([LibraryModel.AddOutcome]) -> Void

        /// Lunta's own papers (their rows carry a PDF too: they are papers here, not PDFs to add).
        private func isPapers(_ info: DropInfo) -> Bool { info.hasItemsConforming(to: [.luntaPaper]) }

        func validateDrop(info: DropInfo) -> Bool {
            if isPapers(info) { return onPapers != nil && MainActor.assumeIsolated { PaperDrag.origin } != scene }
            return info.hasItemsConforming(to: [.pdf, .fileURL])
        }
        func dropEntered(info: DropInfo) { if validateDrop(info: info) { targeted = isPapers(info) ? .papers : .pdfs } }
        func dropExited(info: DropInfo) { targeted = nil }
        func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: .copy) }

        func performDrop(info: DropInfo) -> Bool {
            targeted = nil
            if isPapers(info) {
                guard let onPapers else { return false }
                PaperDrag.load(info.itemProviders(for: [.luntaPaper])) { ids in if !ids.isEmpty { onPapers(ids) } }
                return true
            }
            // every item, so that what isn't a PDF is reported too
            PDFDrop.stage(info.itemProviders(for: [.item])) { staged in
                Task { @MainActor in done(await PDFDrop.add(staged, to: model)) }
            }
            return true
        }
    }
}

/// What happened to each PDF of a drop (the Mac's AddedCard, for the iPhone and iPad).
struct AddedPDFsCard: View {
    @EnvironmentObject var model: LibraryModel
    @Binding var outcomes: [LibraryModel.AddOutcome]
    var onOpen: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(LibraryModel.AddOutcome.headline(outcomes)).font(.headline)
                Spacer()
                Button { outcomes = [] } label: { Image(systemName: "xmark.circle.fill").font(.title3).foregroundStyle(.secondary) }
                    .buttonStyle(.plain).accessibilityLabel("Close")
            }
            ForEach(outcomes.prefix(6)) { o in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Image(systemName: icon(o.kind)).foregroundStyle(color(o.kind))
                    VStack(alignment: .leading, spacing: 1) {
                        Text(o.title).lineLimit(2).font(.callout)
                        Text(detail(o)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 6)
                    if let id = o.paperID, let data = o.replacement {
                        Button("Replace PDF…") { model.offerReplacement(data, for: id) }.buttonStyle(.bordered).controlSize(.small)
                    }
                    if let id = o.paperID {
                        Button("Open") { onOpen(id); outcomes = [] }.buttonStyle(.bordered).controlSize(.small)
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("added-pdf")
            }
            if outcomes.count > 6 {
                Text("and \(outcomes.count - 6) more").font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(14)
        .frame(maxWidth: 460)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14))
        .shadow(color: .black.opacity(0.15), radius: 12, y: 4)
        .task(id: outcomes) {
            try? await Task.sleep(for: .seconds(outcomes.contains { $0.replacement != nil } ? 30 : 12))
            outcomes = []
        }
    }

    private func detail(_ o: LibraryModel.AddOutcome) -> String { o.detail }

    private func icon(_ k: LibraryModel.AddOutcome.Kind) -> String {
        switch k {
        case .added: return "checkmark.circle.fill"; case .attached: return "paperclip.circle.fill"
        case .alreadyInLibrary: return "books.vertical.circle.fill"; case .otherPDF: return "doc.on.doc.fill"
        case .failed: return "exclamationmark.triangle.fill"
        }
    }

    private func color(_ k: LibraryModel.AddOutcome.Kind) -> Color {
        switch k {
        case .added: return .luntaTeal; case .attached: return .luntaCopper; case .alreadyInLibrary, .otherPDF: return .secondary
        case .failed: return .orange
        }
    }
}

/// Paper rows' drag (PaperDrag): papers can be dragged to the sidebar's folders and tags, to
/// another window, or out of Lunta.
struct PaperRowDrag: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.luntaScene) private var scene
    let paper: Paper
    func body(content: Content) -> some View {
        content.onDrag { PaperDrag.provider(paper, model: model, scene: scene) }
    }
}

/// A sidebar place papers can be dropped on: a folder or tag gets them, Starred and Must Read mark them.
struct SidebarPaperDrop: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    let item: SidebarItem
    @State private var over = false

    /// Whether papers can be dropped on this place.
    static func accepts(_ item: SidebarItem) -> Bool {
        switch item {
        case .collection, .tag, .starred, .mustRead: return true
        default: return false
        }
    }

    func body(content: Content) -> some View {
        if Self.accepts(item) {
            content
                .onDrop(of: [.luntaPaper], isTargeted: $over) { providers in
                    let place = item
                    PaperDrag.load(providers) { ids in drop(ids, on: place) }
                    return true
                }
                .listRowBackground(over ? RoundedRectangle(cornerRadius: 10).fill(Color.luntaTeal.opacity(0.3)) : nil)
        } else {
            content
        }
    }

    @MainActor private func drop(_ ids: [String], on place: SidebarItem) {
        let papers = ids.compactMap { model.paper($0) }
        guard !papers.isEmpty else { return }
        switch place {
        case .collection(let c): model.setMembership(papers.map(\.id), collection: c, true)
        case .tag(let t): model.setTag(papers.map(\.id), t, true)
        case .starred: for p in papers where !p.starred { model.toggleStar(p) }
        case .mustRead: for p in papers where !p.mustRead { model.toggleMustRead(p) }
        default: break
        }
    }
}
