import SwiftUI
import UniformTypeIdentifiers
import LuntaCore
#if os(macOS)
import AppKit
#endif

// Back Up & Restore: a snapshot of the library's sync state once a day, on this device only, and
// Restore from one (or from an exported library); Export Library… writes everything into a folder.
// The work is the core's (core/src/backup.rs, core/src/library_export.rs); this is the apps' part.
//
// Snapshots are kept in Application Support/Lunta/Snapshots (on iPhone and iPad excluded from
// backups, as the rest of that folder): never in the library's folder, so a deletion or a damaged
// log that iCloud or Google Drive syncs everywhere doesn't reach them. Mac: Lunta › Back Up &
// Restore… (and Settings), File › Export Library…; iPhone and iPad: Back Up & Export… in the list.

/// Passes the export's progress on, and stops it when asked.
final class LibraryExportProgress: ExportListener, @unchecked Sendable {
    private let update: @Sendable (UInt64, UInt64, String) -> Void
    private let lock = NSLock()
    private var stop = false
    init(_ update: @escaping @Sendable (UInt64, UInt64, String) -> Void) { self.update = update }
    func onProgress(done: UInt64, total: UInt64, step: String) { update(done, total, step) }
    func isCancelled() -> Bool { lock.lock(); defer { lock.unlock() }; return stop }
    func cancel() { lock.lock(); stop = true; lock.unlock() }
}

/// A restore that can be undone, with what it brought back.
struct DoneRestore {
    let report: RestoreReport
    let source: String
    let at = Date()
}

/// The restore asked about: where from and what it would bring back.
struct PendingRestore: Identifiable {
    let id = UUID()
    /// As picked (on iPhone and iPad a security-scoped URL from the Files picker).
    let source: URL
    let name: String
    let preview: RestorePreview
}

@MainActor
final class LibraryBackup: ObservableObject {
    static let shared = LibraryBackup()

    @Published private(set) var snapshots: [LibrarySnapshot] = []
    @Published var pending: PendingRestore?
    @Published private(set) var lastRestore: DoneRestore?
    @Published private(set) var working: String?
    @Published var problem: String?
    /// The export going on: (done, total, step).
    @Published private(set) var exporting: (done: UInt64, total: UInt64, step: String)?
    @Published private(set) var exported: LibraryExportReport?
    /// iPhone and iPad: the Files picker is open, for this.
    @Published var picking: FolderPick? { didSet { if let picking { pickedFor = picking } } }
    /// What the picker was last opened for (the sheet may close before its answer comes).
    private(set) var pickedFor: FolderPick = .export
    enum FolderPick { case export, restore }
    private var exportProgress: LibraryExportProgress?
    private var timer: Timer?
    /// The open library (Settings has no environment of its own on the Mac).
    private(set) weak var model: LibraryModel?

    nonisolated static var folder: URL {
        let name = LibraryModel.testLibrary == nil ? "Snapshots" : "Snapshots-test"
        return DriveLibrarySync.dir.appendingPathComponent(name, isDirectory: true)
    }

    static let explanation = "Once a day Lunta keeps a copy of your library’s changes on this device only: papers, details, tags, folders, highlights, notes and drawings (not the PDFs). The last 14 days are kept. Restore brings back what was deleted or damaged since, without changing anything else."

    /// The library opened: today's snapshot in a little while (after start-up's own work), and a
    /// look every hour after that, for a Mac that stays open for days.
    func libraryOpened(_ model: LibraryModel) {
        self.model = model
        reloadList()
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 3600, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.dailySnapshot() }
        }
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(LibraryModel.uiTesting ? 1 : 45))
            self?.dailySnapshot()
        }
    }

    func reloadList() {
        snapshots = librarySnapshots(dir: Self.folder.path)
    }

    private func dailySnapshot() {
        guard let lib = model?.lib else { return }
        let dir = Self.folder.path
        Task.detached(priority: .background) {
            _ = try? lib.dailySnapshot(dir: dir)
            await MainActor.run { LibraryBackup.shared.reloadList() }
        }
    }

    func snapshotNow() {
        guard let lib = model?.lib else { return }
        let dir = Self.folder.path
        working = "Making a snapshot…"
        Task {
            let r = await Task.detached { Result { try lib.makeSnapshot(dir: dir) } }.value
            working = nil
            switch r {
            case .success(let s) where s.reason == .unchanged: problem = "Nothing has changed since the last snapshot."
            case .success: problem = nil
            case .failure(let e): problem = "Couldn’t make a snapshot: \(e.readable)"
            }
            reloadList()
        }
    }

    /// Works out what restoring `source` would bring back, then asks (`pending`).
    func askRestore(_ source: URL, name: String) {
        guard let lib = model?.lib else { return }
        working = "Comparing with your library…"
        problem = nil
        Task {
            let r = await Task.detached { () -> Result<RestorePreview, Error> in
                let scoped = source.startAccessingSecurityScopedResource()
                defer { if scoped { source.stopAccessingSecurityScopedResource() } }
                return Result { try lib.restorePreview(source: source.path) }
            }.value
            working = nil
            switch r {
            case .success(let p): pending = PendingRestore(source: source, name: name, preview: p)
            case .failure(let e): problem = e.readable
            }
        }
    }

    func restore(_ p: PendingRestore) {
        guard let model else { return }
        let lib = model.lib
        pending = nil
        working = "Restoring…"
        let source = p.source
        Task {
            let r = await Task.detached { () -> Result<RestoreReport, Error> in
                let scoped = source.startAccessingSecurityScopedResource()
                defer { if scoped { source.stopAccessingSecurityScopedResource() } }
                return Result { try lib.restoreFrom(source: source.path) }
            }.value
            working = nil
            switch r {
            case .success(let report):
                lastRestore = DoneRestore(report: report, source: p.name)
                problem = report.failed.isEmpty ? nil : "Some files couldn’t be copied back: \(report.failed.prefix(3).joined(separator: ", "))"
            case .failure(let e): problem = "Couldn’t restore: \(e.readable)"
            }
            model.reload()
        }
    }

    func undoRestore() {
        guard let model, let done = lastRestore else { return }
        let lib = model.lib
        working = "Undoing the restore…"
        Task {
            let r = await Task.detached { Result { try lib.undoRestore(report: done.report) } }.value
            working = nil
            if case .failure(let e) = r { problem = "Couldn’t undo the restore: \(e.readable)" }
            lastRestore = nil
            model.reload()
        }
    }

    /// Exports the library into a new folder inside `into`.
    func export(into: URL) {
        guard let lib = model?.lib, exporting == nil else { return }
        exported = nil
        problem = nil
        let progress = LibraryExportProgress { done, total, step in
            Task { @MainActor in
                if LibraryBackup.shared.exporting != nil { LibraryBackup.shared.exporting = (done, total, step) }
            }
        }
        exportProgress = progress
        exporting = (0, 1, "Starting…")
        Task {
            let r = await Task.detached(priority: .userInitiated) { () -> Result<LibraryExportReport, Error> in
                let scoped = into.startAccessingSecurityScopedResource()
                defer { if scoped { into.stopAccessingSecurityScopedResource() } }
                return Result { try lib.exportLibrary(into: into.path, listener: progress) }
            }.value
            exporting = nil
            exportProgress = nil
            switch r {
            case .success(let report) where report.cancelled: break
            case .success(let report): exported = report
            case .failure(let e): problem = "Couldn’t export the library: \(e.readable)"
            }
        }
    }

    func cancelExport() { exportProgress?.cancel() }

    #if os(macOS)
    func chooseExportFolder() {
        let panel = NSOpenPanel()
        panel.title = "Export Library"
        panel.message = "Lunta makes a folder “Lunta Library” here with your PDFs by folder, library.bib and library.ris, your highlights and notes as Markdown, and a complete copy of the library."
        panel.prompt = "Export Here"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        export(into: url)
    }

    func chooseRestoreFolder() {
        let panel = NSOpenPanel()
        panel.title = "Restore from a Folder"
        panel.message = "Choose a folder made by Export Library…, or a Lunta library folder."
        panel.prompt = "Choose"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        askRestore(url, name: url.lastPathComponent)
    }
    #endif

    nonisolated static func when(_ s: LibrarySnapshot) -> String {
        Date(timeIntervalSince1970: Double(s.created) / 1000).formatted(date: .abbreviated, time: .shortened)
    }

    nonisolated static func contents(_ s: LibrarySnapshot) -> String {
        let papers = s.papers == 1 ? "1 paper" : "\(s.papers) papers"
        let highlights = s.highlights == 1 ? "1 highlight or note" : "\(s.highlights) highlights and notes"
        return "\(papers), \(highlights)"
    }

    /// What a restore did (or would do), in a sentence.
    nonisolated static func summary(_ p: RestorePreview) -> String {
        var parts: [String] = []
        let n = p.papers.count
        if n > 0 { parts.append(n == 1 ? "1 paper" : "\(n) papers") }
        if p.highlights > 0 { parts.append(p.highlights == 1 ? "1 highlight or note" : "\(p.highlights) highlights and notes") }
        if !p.folders.isEmpty { parts.append(p.folders.count == 1 ? "1 folder" : "\(p.folders.count) folders") }
        if !p.tags.isEmpty { parts.append(p.tags.count == 1 ? "1 tag" : "\(p.tags.count) tags") }
        if p.files > 0 { parts.append(p.files == 1 ? "1 file" : "\(p.files) files") }
        return ListFormatter.localizedString(byJoining: parts)
    }
}

extension RestorePreview {
    var isEmpty: Bool { papers.isEmpty && highlights == 0 && folders.isEmpty && tags.isEmpty && files == 0 }
}

/// Back Up & Restore: the snapshots, Restore, Export Library. The Mac's window, the iPhone's and
/// iPad's sheet.
struct BackupView: View {
    @ObservedObject private var backup = LibraryBackup.shared
    @State private var showAll = false

    var body: some View {
        Form {
            Section {
                if backup.snapshots.isEmpty {
                    Text("No snapshot yet: the first is made a minute after the library opens.").foregroundStyle(.secondary)
                }
                ForEach(showAll ? backup.snapshots : Array(backup.snapshots.prefix(5)), id: \.id) { s in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(LibraryBackup.when(s))
                            Text(LibraryBackup.contents(s)).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Restore…") { backup.askRestore(URL(fileURLWithPath: s.path), name: "the snapshot of \(LibraryBackup.when(s))") }
                            .disabled(backup.working != nil)
                    }
                    #if os(iOS)
                    .buttonStyle(.borderless)
                    #endif
                }
                if backup.snapshots.count > 5 {
                    Button(showAll ? "Show Fewer" : "Show All \(backup.snapshots.count)") { showAll.toggle() }
                }
                HStack {
                    Button("Make Snapshot Now") { backup.snapshotNow() }
                    #if os(macOS)
                    Button("Show in Finder") {
                        try? FileManager.default.createDirectory(at: LibraryBackup.folder, withIntermediateDirectories: true)
                        NSWorkspace.shared.activateFileViewerSelecting([LibraryBackup.folder])
                    }
                    #endif
                }
                #if os(iOS)
                .buttonStyle(.borderless)
                #endif
                .disabled(backup.working != nil)
            } header: {
                Text("Daily Snapshots")
            } footer: {
                Text(LibraryBackup.explanation)
            }

            if let done = backup.lastRestore {
                Section {
                    Text(done.report.preview.isEmpty ? "Nothing to restore from \(done.source): your library has everything it has."
                         : "Restored \(LibraryBackup.summary(done.report.preview)) from \(done.source).")
                    if !done.report.preview.isEmpty {
                        Button("Undo Restore") { backup.undoRestore() }.disabled(backup.working != nil)
                        #if os(iOS)
                        .buttonStyle(.borderless)
                        #endif
                    }
                } footer: {
                    if !done.report.preview.isEmpty {
                        Text("Undo moves the papers it brought back to Recently Deleted and takes out the highlights, folders and tags it added.")
                    }
                }
            }

            Section {
                if let e = backup.exporting {
                    VStack(alignment: .leading, spacing: 6) {
                        ProgressView(value: Double(e.done), total: Double(max(e.total, 1)))
                        HStack {
                            Text(e.step).font(.caption).foregroundStyle(.secondary)
                            Spacer()
                            Button("Cancel") { backup.cancelExport() }
                            #if os(iOS)
                            .buttonStyle(.borderless)
                            #endif
                        }
                    }
                } else {
                    #if os(macOS)
                    Button("Export Library…") { backup.chooseExportFolder() }
                    #else
                    Button("Export Library…") { backup.picking = .export }
                    #endif
                }
                if let r = backup.exported {
                    Text(exportedText(r)).font(.callout)
                    #if os(macOS)
                    Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: r.folder)]) }
                    #endif
                }
            } header: {
                Text("Export")
            } footer: {
                Text("A folder with your PDFs in their folders, library.bib and library.ris, a Markdown file of highlights and notes for each paper, and a complete copy of the library, to keep somewhere safe or bring back with Restore from a Folder….")
            }

            Section {
                #if os(macOS)
                Button("Restore from a Folder…") { backup.chooseRestoreFolder() }.disabled(backup.working != nil)
                #else
                Button("Restore from a Folder…") { backup.picking = .restore }.disabled(backup.working != nil)
                #endif
            } footer: {
                Text("A folder made by Export Library…, or a Lunta library folder: what your library no longer has comes back, as from a snapshot.")
            }

            if let w = backup.working {
                HStack(spacing: 8) { ProgressView().controlSize(.small); Text(w).foregroundStyle(.secondary) }
            }
            if let p = backup.problem {
                Text(p).foregroundStyle(.red).font(.callout)
            }
        }
        .formStyle(.grouped)
        .onAppear { backup.reloadList() }
        .sheet(item: $backup.pending) { p in RestoreConfirmView(pending: p) }
        #if os(iOS)
        .fileImporter(isPresented: Binding(get: { backup.picking != nil }, set: { if !$0 { backup.picking = nil } }),
                      allowedContentTypes: [.folder]) { result in
            let pick = backup.pickedFor
            backup.picking = nil
            guard case .success(let url) = result else { return }
            if pick == .export { backup.export(into: url) } else { backup.askRestore(url, name: url.lastPathComponent) }
        }
        #endif
    }

    private func exportedText(_ r: LibraryExportReport) -> String {
        var t = "Exported \(r.papers == 1 ? "1 paper" : "\(r.papers) papers") to “\(URL(fileURLWithPath: r.folder).lastPathComponent)”."
        if !r.notHere.isEmpty {
            t += " \(r.notHere.count == 1 ? "1 file is" : "\(r.notHere.count) files are") only in Google Drive and not in it: Download All in Library Storage first to include them."
        }
        if !r.failed.isEmpty { t += " \(r.failed.count) couldn’t be written." }
        return t
    }
}

/// What a restore brings back, asked about before anything is written.
struct RestoreConfirmView: View {
    @Environment(\.dismiss) private var dismiss
    let pending: PendingRestore

    var body: some View {
        let p = pending.preview
        NavigationStack {
            Form {
                if p.isEmpty {
                    Section {
                        Text("Your library has everything \(pending.name) has: there is nothing to restore.")
                    }
                } else {
                    Section {
                        Text("Restore brings back \(LibraryBackup.summary(p)) that your library no longer has. Nothing in your library is changed or removed: newer edits stay as they are.")
                    }
                    if !p.papers.isEmpty {
                        Section("Papers") {
                            ForEach(Array(p.papers.enumerated()), id: \.offset) { _, info in
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(info.title.isEmpty ? "Untitled" : info.title).lineLimit(2)
                                    Text(reason(info)).font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                    if !p.folders.isEmpty || !p.tags.isEmpty {
                        Section("Folders and Tags") {
                            if !p.folders.isEmpty { LabeledContent("Folders", value: p.folders.joined(separator: ", ")) }
                            if !p.tags.isEmpty { LabeledContent("Tags", value: p.tags.joined(separator: ", ")) }
                        }
                    }
                    Section {
                        EmptyView()
                    } footer: {
                        Text("A paper deleted for good comes back as a restored copy, with its highlights, notes, tags and folders; its PDF is in the copy only if it is in the snapshot or export (snapshots keep no PDFs: Find PDF gets it again). You can undo the restore afterwards.")
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Restore")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(p.isEmpty ? "OK" : "Cancel") { dismiss() } }
                if !p.isEmpty {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Restore") { LibraryBackup.shared.restore(pending) }
                    }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 440, minHeight: 360)
        #endif
    }

    private func reason(_ info: RestorePaperInfo) -> String {
        let h = info.highlights == 0 ? "" : info.highlights == 1 ? ", with 1 highlight or note" : ", with \(info.highlights) highlights and notes"
        switch info.reason {
        case .deletedForGood: return "Deleted for good: comes back as a restored copy" + h
        case .recentlyDeleted: return "In Recently Deleted: put back" + h
        case .missing: return "Missing from the library’s change logs: added again" + h
        }
    }
}

#if os(macOS)
/// Settings: the newest snapshot, and the way to Back Up & Restore.
struct BackupSettingRow: View {
    @Environment(\.openWindow) private var openWindow
    @ObservedObject private var backup = LibraryBackup.shared
    var body: some View {
        LabeledContent("Back up") {
            HStack {
                Text(backup.snapshots.first.map { "Last snapshot \(LibraryBackup.when($0))" } ?? "No snapshot yet")
                    .foregroundStyle(.secondary)
                Spacer()
                Button("Back Up & Restore…") { openWindow(id: "backup") }
            }
        }
    }
}
#else
/// iPhone and iPad: Back Up & Restore, from the library's list.
struct BackupSheet: View {
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            BackupView()
                .navigationTitle("Back Up & Export")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}
#endif
