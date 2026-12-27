import SwiftUI
import UniformTypeIdentifiers
import LuntaCore
#if os(macOS)
import AppKit
#endif

/// A notes folder kept up to date ("Keep Notes Folder Updated…"): one Markdown file per paper,
/// for Obsidian, Logseq or a Git repository. Lunta writes the paper's details, summary,
/// highlights and notes (core/src/notesfolder.rs renders them and merges with the file as it is)
/// and never touches what the reader writes below “## My notes”, nor Markdown files it didn't
/// make. Rewritten a moment after the library changes, on this or another device. Off until a
/// folder is chosen; the folder is this device's own (a bookmark in its settings, not synced).
@MainActor
final class NotesFolder: ObservableObject {
    static let shared = NotesFolder()

    /// The folder's name, while one is kept.
    @Published private(set) var folderName: String?
    @Published private(set) var problem: String?
    /// "120 papers" after the last update.
    @Published private(set) var status: String?
    @Published var choosing = false

    private var pending: Task<Void, Never>?
    private var writing = false
    private var again = false
    /// The open library (Settings has no environment of its own on the Mac).
    private(set) weak var model: LibraryModel?

    /// Scratch libraries (-testLibrary) keep their own folder.
    private var key: String { LibraryModel.testLibrary == nil ? "notesFolderBookmark" : "notesFolderBookmark-test" }

    private init() {
        if let url = resolve() { folderName = url.lastPathComponent }
    }

    private func resolve() -> URL? {
        guard let data = UserDefaults.standard.data(forKey: key) else { return nil }
        var stale = false
        let url = try? URL(resolvingBookmarkData: data, options: [], relativeTo: nil, bookmarkDataIsStale: &stale)
        if let url, stale, let fresh = try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil) {
            UserDefaults.standard.set(fresh, forKey: key)
        }
        return url
    }

    var url: URL? { resolve() }

    /// The folder was chosen (NSOpenPanel on the Mac, the Files picker on iPhone and iPad).
    func use(_ url: URL, model: LibraryModel) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let data = try url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
            UserDefaults.standard.set(data, forKey: key)
            folderName = url.lastPathComponent
            problem = nil
            status = nil
            update(model, delay: 0)
        } catch {
            problem = error.localizedDescription
        }
    }

    func stop() {
        pending?.cancel()
        UserDefaults.standard.removeObject(forKey: key)
        folderName = nil
        problem = nil
        status = nil
    }

    #if os(macOS)
    func choose(model: LibraryModel) {
        let panel = NSOpenPanel()
        panel.title = "Keep Notes Folder Updated"
        panel.message = "Lunta writes a Markdown file for each paper here (an Obsidian vault, for example) and keeps it up to date. What you write below “## My notes” in a file is kept."
        panel.prompt = "Keep Updated"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        if let old = url { panel.directoryURL = old }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        use(url, model: model)
    }
    #endif

    /// The library changed (called from `LibraryModel.reload` and after highlights change).
    func libraryChanged(_ model: LibraryModel) {
        self.model = model
        guard folderName != nil else { return }
        update(model, delay: 1.5)
    }

    /// Writes the files that changed, after `delay` seconds without further changes.
    func update(_ model: LibraryModel, delay: Double) {
        self.model = model
        pending?.cancel()
        pending = Task { [weak self, weak model] in
            if delay > 0 { try? await Task.sleep(nanoseconds: UInt64(delay * 1e9)) }
            guard !Task.isCancelled, let self, let model else { return }
            await self.write(model)
        }
    }

    private func write(_ model: LibraryModel) async {
        if writing { again = true; return }
        guard let url = resolve() else { return }
        writing = true
        defer { writing = false }
        let lib = model.lib
        let report = await Task.detached(priority: .utility) { () -> NotesFolderReport in
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            return lib.updateNotesFolder(dir: url.path, collection: nil)
        }.value
        if folderName == nil { return }   // stopped meanwhile
        if !report.problem.isEmpty {
            problem = report.problem
        } else if !report.skipped.isEmpty {
            let names = report.skipped.prefix(3).joined(separator: ", ") + (report.skipped.count > 3 ? "…" : "")
            problem = "Not updated, because the “## My notes” line was taken out: \(names)"
        } else {
            problem = nil
        }
        let n = Int(report.written + report.unchanged)
        if n > 0 { status = n == 1 ? "1 paper" : "\(n) papers" }
        if again {
            again = false
            await write(model)
        }
    }
}

/// Settings: the notes folder, or the way to choose one.
struct NotesFolderSetting: View {
    @ObservedObject private var folder = NotesFolder.shared

    var body: some View {
        if let model = folder.model { content(model) } else { content(nil).disabled(true) }
    }

    @ViewBuilder private func content(_ model: LibraryModel?) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let name = folder.folderName {
                LabeledContent("Notes folder") {
                    Text(folder.status.map { "\(name) · \($0)" } ?? name).foregroundStyle(.secondary)
                }
                if let p = folder.problem {
                    Text("Couldn't write: \(p)").font(.caption).foregroundStyle(.red)
                }
                HStack {
                    #if os(macOS)
                    Button("Show in Finder") { if let u = folder.url { NSWorkspace.shared.activateFileViewerSelecting([u]) } }
                    Button("Choose Another Folder…") { if let model { folder.choose(model: model) } }
                    #else
                    Button("Choose Another Folder…") { folder.choosing = true }
                    #endif
                    Button("Update Now") { if let model { folder.update(model, delay: 0) } }
                    Button("Stop Updating", role: .destructive) { folder.stop() }
                }
                #if os(iOS)
                .buttonStyle(.borderless)
                #endif
            } else {
                #if os(macOS)
                Button("Keep Notes Folder Updated…") { if let model { folder.choose(model: model) } }
                #else
                Button("Keep Notes Folder Updated…") { folder.choosing = true }
                #endif
            }
        }
        #if os(iOS)
        .fileImporter(isPresented: $folder.choosing, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result, let model { folder.use(url, model: model) }
        }
        #endif
    }

    static let explanation = "One Markdown file per paper, for Obsidian or another notes app: its details, summary, highlights and notes, with links back to Lunta, kept up to date. What you write below “## My notes” in a file is never changed. This device only."
}

#if os(iOS)
/// iPhone and iPad: the notes folder, from the library's list.
struct NotesFolderSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    NotesFolderSetting()
                } footer: {
                    Text(NotesFolderSetting.explanation)
                }
            }
            .navigationTitle("Notes Folder")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}
#endif
