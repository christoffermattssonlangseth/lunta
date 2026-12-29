import SwiftUI
import AppKit
import LuntaCore

// File › Import from Zotero…: Zotero's own library read straight from its data folder (a copy of
// zotero.sqlite), with its collections, tags, notes, PDFs and the highlights made in Zotero's
// reader. The work is the core's (`Library.importZotero`, core/src/zotero.rs); this is the sheet:
// the folder found (`zoteroLocate`), two options, progress, and the report. Importing again adds
// only what is new, so the report then shows the papers as already in the library.

/// The sheet: choose (or confirm) the Zotero folder, import, see what came across.
struct ZoteroImportSheet: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss

    @State private var dataDir: String?
    @State private var baseDir: String?
    @State private var includeGroups = false
    @State private var automaticTags = false
    @State private var folderMessage: String?
    @State private var importing = false
    @StateObject private var progress = ZoteroImportProgress()
    @State private var report: ZoteroImportReport?
    @State private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 12) {
                Image(systemName: "books.vertical").font(.system(size: 30)).foregroundStyle(Color.luntaTeal)
                VStack(alignment: .leading, spacing: 3) {
                    Text(report == nil ? "Import your Zotero library" : "Imported from Zotero").font(.title2.weight(.semibold))
                    Text("Papers, collections, tags, notes, PDFs and the highlights you made in Zotero's reader.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            if let report {
                ZoteroImportReportView(report: report)
            } else if importing {
                VStack(alignment: .leading, spacing: 8) {
                    ProgressView().progressViewStyle(.linear)
                    Text(progress.message).font(.callout).foregroundStyle(.secondary).lineLimit(2)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                options
            }
            if let failure { Text(failure).font(.callout).foregroundStyle(Color.luntaCopper).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                if report != nil {
                    Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
                } else {
                    Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction).disabled(importing)
                    Button("Import") { start() }.keyboardShortcut(.defaultAction).disabled(importing || dataDir == nil)
                }
            }
        }
        .padding(22)
        .frame(width: 540)
        .interactiveDismissDisabled(importing)
        .task {
            // Zotero's settings name its data folder; the Mac app isn't sandboxed, so HOME is the person's own
            let loc = await Task.detached { zoteroLocate(home: nil) }.value
            if dataDir == nil { dataDir = loc.dataDir }
            baseDir = loc.baseAttachmentDir
            if loc.dataDir == nil { folderMessage = "No Zotero library was found in its usual place. Choose the folder with zotero.sqlite in it (Zotero shows it under Settings › Advanced › Files and Folders)." }
        }
    }

    private var options: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Zotero folder").font(.callout.weight(.medium))
                HStack(spacing: 8) {
                    Image(systemName: "folder").foregroundStyle(.secondary)
                    Text(dataDir.map { ($0 as NSString).abbreviatingWithTildeInPath } ?? "None found")
                        .font(.callout).foregroundStyle(dataDir == nil ? Color.secondary : Color.primary)
                        .lineLimit(1).truncationMode(.middle)
                    Spacer()
                    Button("Choose Another Folder…") { chooseFolder() }
                }
                .padding(10)
                .background(.background.secondary, in: RoundedRectangle(cornerRadius: 8))
                if let folderMessage {
                    Text(folderMessage).font(.caption).foregroundStyle(Color.luntaCopper).fixedSize(horizontal: false, vertical: true)
                }
            }
            Toggle("Include group libraries", isOn: $includeGroups)
            Text("Each group's papers go into a folder named after the group.").font(.caption).foregroundStyle(.secondary).padding(.leading, 20)
            Toggle("Include automatic tags", isOn: $automaticTags)
            Text("The keywords Zotero took from the publisher; otherwise only your own tags.").font(.caption).foregroundStyle(.secondary).padding(.leading, 20)
            Text("Lunta reads a copy of your Zotero database. Nothing in Zotero is changed.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func chooseFolder() {
        let p = NSOpenPanel()
        p.title = "Choose your Zotero folder (the one with zotero.sqlite)"
        p.canChooseDirectories = true
        p.canChooseFiles = false
        if let dataDir { p.directoryURL = URL(fileURLWithPath: dataDir) }
        guard p.runModal() == .OK, let url = p.url else { return }
        if zoteroIsDataDir(path: url.path) {
            dataDir = url.path
            folderMessage = nil
        } else {
            folderMessage = "“\(url.lastPathComponent)” isn't a Zotero folder: it has no zotero.sqlite. Zotero shows its folder under Settings › Advanced › Files and Folders (Data Directory Location)."
        }
    }

    private func start() {
        guard let dir = dataDir else { return }
        let lib = model.lib
        // nil: the base folder of linked files from Zotero's settings (the core reads them)
        let options = ZoteroImportOptions(includeGroups: includeGroups, automaticTags: automaticTags, baseAttachmentDir: nil)
        let state = progress
        let listener = BibImportProgress { [weak state] m in Task { @MainActor in state?.message = m } }
        importing = true
        failure = nil
        Task {
            do {
                let r = try await Task.detached { try lib.importZotero(dataDir: dir, options: options, progress: listener) }.value
                model.reload()
                importing = false
                report = r
                model.status = "Imported from Zotero: \(r.added) papers added, \(r.matched) already in the library."
                // reading views for the papers that came across, in the background (as after a BibTeX / RIS import)
                if !r.paperIds.isEmpty { Task { await model.makeReadingViews() } }
            } catch {
                importing = false
                failure = "Couldn't import from Zotero: \(error.readable)"
            }
        }
    }
}

/// The core's "Importing 3 of 120: …", for the sheet (a main-actor object, so the listener can hold it).
@MainActor
final class ZoteroImportProgress: ObservableObject {
    @Published var message = "Reading Zotero's database…"
}

/// What the import brought: the main counts, then what was skipped or missing, and the problems.
struct ZoteroImportReportView: View {
    let report: ZoteroImportReport
    @State private var problemsShown = false
    @State private var otherShown = false
    @State private var deferredShown = false

    private var r: ZoteroImportReport { report }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                line(r.added, "paper added", "papers added")
                line(r.matched, "already in your library", "already in your library")
                line(r.collections, "collection", "collections")
                line(r.notes + r.pageNotes, "note", "notes")
                line(r.highlights, "highlight", "highlights")
                line(r.filesAttached, "PDF attached", "PDFs attached")
            }
            .font(.body)
            VStack(alignment: .leading, spacing: 3) {
                if r.filesMissing > 0 { small("\(r.filesMissing) PDFs Zotero lists aren't on this Mac (not synced from Zotero, or moved)") }
                if r.annotationsSkipped > 0 { small("\(r.annotationsSkipped) drawings, image annotations and annotations in EPUBs or web snapshots skipped") }
                if r.skippedDeleted > 0 { small("\(r.skippedDeleted) items in Zotero's trash skipped") }
                if r.skippedNotPapers > 0 { small("\(r.skippedNotPapers) standalone notes and files, or items without a title, skipped") }
                if r.skippedProtected > 0 { small("\(r.skippedProtected) already in your library, kept away from AI or without online lookups: not added again") }
                if r.skippedRemovedInLunta > 0 { small("\(r.skippedRemovedInLunta) imported before and since deleted in Lunta: not added again") }
                if r.groupItemsSkipped > 0 { small("\(r.groupItemsSkipped) items in group libraries skipped (Include group libraries to bring them)") }
            }
            if r.annotationsDeferred > 0 {
                DisclosureGroup(isExpanded: $deferredShown) {
                    list(r.deferredPapers)
                } label: {
                    Text(Self.deferredLine(r.annotationsDeferred, papers: r.deferredPapers.count))
                        .fixedSize(horizontal: false, vertical: true)
                }
                .font(.callout)
            }
            if !r.otherPdfs.isEmpty {
                DisclosureGroup("\(r.otherPdfs.count) further PDFs not attached (the paper has one)", isExpanded: $otherShown) {
                    list(r.otherPdfs)
                }
                .font(.callout)
            }
            if !r.problems.isEmpty {
                DisclosureGroup("\(r.problems.count) problems", isExpanded: $problemsShown) {
                    list(r.problems)
                }
                .font(.callout)
                .foregroundStyle(Color.luntaCopper)
            }
            if !r.paperIds.isEmpty {
                Text("Reading views are made in the background. Importing again later adds only what is new.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Highlights left for later: made in a Zotero PDF that isn't the paper's PDF in Lunta.
    static func deferredLine(_ n: UInt32, papers: Int) -> String {
        let what = n == 1 ? "1 highlight was" : "\(n) highlights were"
        let whose = papers == 1 ? "the paper's PDF" : "their papers' PDFs"
        return "\(what) made in a Zotero PDF that isn't \(whose) in Lunta, so they were left for later. Replace the PDF with Zotero's and import again to bring them."
    }

    private func line(_ n: UInt32, _ one: String, _ many: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text("\(n)").monospacedDigit().fontWeight(.semibold).frame(minWidth: 44, alignment: .trailing)
            Text(n == 1 ? one : many)
        }
    }

    private func small(_ s: String) -> some View {
        Text(s).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
    }

    private func list(_ items: [String]) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, s in
                    Text(s).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .padding(.top, 4)
        }
        .frame(maxHeight: 160)
    }
}
