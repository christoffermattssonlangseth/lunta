import SwiftUI
import LuntaCore

// Recently Deleted: a deleted paper leaves the library on every device but keeps its PDF, reading
// view, highlights and notes for 30 days (the core's trashed_papers), so it can be put back as it
// was. Delete Now (or Empty Recently Deleted) deletes it for good, asked first; after 30 days the
// core deletes it (purge_trash, run after a refresh: purgeTrashIfDue).
//
// The Mac lists it in the library window's middle column, the actions for the papers selected in
// the detail column beside it (TrashDetail); the iPhone and iPad list it with checkmarks, the
// actions in the bar under the list (RecentlyDeletedScreen).

extension TrashedPaper: Identifiable {
    public var id: String { paper.id }
}

extension LibraryModel {
    /// Puts papers back from Recently Deleted, as they were.
    func putBack(_ ids: [String]) {
        var problem: String?
        for id in ids {
            do { _ = try lib.restorePaper(id: id) } catch { problem = error.readable }
        }
        reload()
        if let problem { errorMessage = "Couldn't put it back: \(problem)" }
    }

    /// Deletes papers for good, their files too, on every device (asked first: TrashDeleteConfirm).
    func deleteNow(_ ids: [String]) {
        var problem: String?
        for id in ids {
            do { try lib.deletePaperNow(id: id) } catch { problem = error.readable }
        }
        reload()
        if let problem { errorMessage = "Couldn't delete it: \(problem)" }
    }

    /// Deletes for good the papers in Recently Deleted for 30 days, off the main thread, at most
    /// once an hour (it reads every device's log). Called after a refresh.
    func purgeTrashIfDue() {
        if let last = lastPurge, Date().timeIntervalSince(last) < 3600 { return }
        lastPurge = Date()
        let lib = self.lib
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        Task { [weak self] in
            let gone = await Task.detached { (try? lib.purgeTrash(now: now)) ?? [] }.value
            if !gone.isEmpty { self?.reload() }
        }
    }

    /// "12 days left", from when the paper is deleted for good.
    nonisolated static func daysLeft(_ t: TrashedPaper) -> String {
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        let days = max(0, Int((Double(t.purgeAt - now) / 86_400_000).rounded(.up)))
        switch days {
        case 0: return "Deleted for good today"
        case 1: return "1 day left"
        default: return "\(days) days left"
        }
    }
}

/// Papers to delete for good, asked about first: some (Delete Now) or all (Empty Recently Deleted).
struct TrashDeletion: Identifiable {
    let ids: [String]
    var all = false
    var id: String { (all ? "all:" : "") + ids.joined(separator: ",") }
}

/// Asks before deleting papers in Recently Deleted for good.
struct TrashDeleteConfirm: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @Binding var pending: TrashDeletion?
    var after: ([String]) -> Void = { _ in }

    func body(content: Content) -> some View {
        let n = pending?.ids.count ?? 0
        let one: TrashedPaper? = n == 1 ? model.trashed.first(where: { $0.id == pending?.ids.first }) : nil
        let name: String = one.map { $0.paper.meta.title.isEmpty ? "Untitled" : $0.paper.meta.title } ?? ""
        let title: String = pending?.all == true ? "Empty Recently Deleted?"
            : one != nil ? "Delete “\(name)” permanently?" : "Delete \(n) Papers Permanently?"
        content.confirmationDialog(title,
                                   isPresented: Binding(get: { pending != nil }, set: { if !$0 { pending = nil } }),
                                   titleVisibility: .visible) {
            Button(n == 1 ? "Delete Permanently" : "Delete \(n) Papers", role: .destructive) {
                if let d = pending { model.deleteNow(d.ids); pending = nil; after(d.ids) }
            }
            Button("Cancel", role: .cancel) { pending = nil }
        } message: {
            Text(n == 1 ? "Its PDF, reading view, highlights and notes are removed from all your devices. This can’t be undone."
                        : "Their PDFs, reading views, highlights and notes are removed from all your devices. This can’t be undone.")
        }
    }
}

/// A paper in Recently Deleted: its title, authors and how long it has left.
struct TrashedRow: View {
    let item: TrashedPaper

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(item.paper.meta.title.isEmpty ? "Untitled" : item.paper.meta.title)
                .lineLimit(2)
            let line = [item.paper.meta.authorLine, item.paper.meta.year].filter { !$0.isEmpty }.joined(separator: " · ")
            if !line.isEmpty {
                Text(line).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Text(LibraryModel.daysLeft(item)).font(.caption).foregroundStyle(Color.luntaCopper)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }
}

/// The list of Recently Deleted, newest first, with its selection (several papers at once).
struct RecentlyDeletedList: View {
    @EnvironmentObject var model: LibraryModel
    @Binding var selection: Set<String>
    @State private var deleting: TrashDeletion?

    var body: some View {
        List(selection: $selection) {
            if !model.trashed.isEmpty {
                Section {
                    ForEach(model.trashed) { t in
                        TrashedRow(item: t).tag(t.id)
                    }
                } footer: {
                    Text("Deleted papers stay here for 30 days, then they are deleted for good.")
                }
            }
        }
        .contextMenu(forSelectionType: String.self) { ids in
            if !ids.isEmpty {
                let picked = model.trashed.map(\.id).filter(ids.contains)
                Button("Put Back", systemImage: "arrow.uturn.backward") { model.putBack(picked); selection.subtract(picked) }
                Button("Delete Now…", systemImage: "trash", role: .destructive) { deleting = TrashDeletion(ids: picked) }
            }
        }
        .modifier(TrashDeleteConfirm(pending: $deleting) { gone in selection.subtract(gone) })
        .onChange(of: model.trashed.map(\.id)) { _, ids in
            // put back or deleted elsewhere: out of the selection
            let gone = selection.subtracting(ids)
            if !gone.isEmpty { selection.subtract(gone) }
        }
        .overlay {
            if model.trashed.isEmpty {
                ContentUnavailableView("No Recently Deleted Papers", systemImage: "trash",
                                       description: Text("Papers you delete stay here for 30 days, so you can put them back."))
            }
        }
        .navigationTitle("Recently Deleted")
    }
}

#if os(iOS)
/// iPhone and iPad: Recently Deleted with checkmarks, Put Back and Delete Now for the papers
/// ticked (or Empty Recently Deleted with none) in the bar under it.
struct RecentlyDeletedScreen: View {
    @EnvironmentObject var model: LibraryModel
    @State private var selection = Set<String>()
    @State private var deleting: TrashDeletion?

    var body: some View {
        let ids = model.trashed.map(\.id).filter(selection.contains)
        RecentlyDeletedList(selection: $selection)
            .environment(\.editMode, .constant(model.trashed.isEmpty ? .inactive : .active))
            .toolbar {
                if !model.trashed.isEmpty {
                    ToolbarItemGroup(placement: .bottomBar) {
                        if ids.isEmpty {
                            Spacer()
                            Button("Empty Recently Deleted", role: .destructive) {
                                deleting = TrashDeletion(ids: model.trashed.map(\.id), all: true)
                            }
                            .tint(.red)
                            .accessibilityIdentifier("trash.empty")
                            Spacer()
                        } else {
                            Button(ids.count == 1 ? "Put Back" : "Put Back \(ids.count)", systemImage: "arrow.uturn.backward") {
                                model.putBack(ids); selection = []
                            }
                            .labelStyle(.titleOnly)
                            .accessibilityIdentifier("trash.putBack")
                            Spacer()
                            Button(ids.count == 1 ? "Delete Now" : "Delete \(ids.count) Now", systemImage: "trash", role: .destructive) {
                                deleting = TrashDeletion(ids: ids)
                            }
                            .labelStyle(.titleOnly)
                            .tint(.red)
                            .accessibilityIdentifier("trash.deleteNow")
                        }
                    }
                }
            }
            .modifier(TrashDeleteConfirm(pending: $deleting) { gone in selection.subtract(gone) })
    }
}
#endif

#if os(macOS)
/// The Mac's detail column for Recently Deleted: the papers selected, Put Back and Delete Now.
struct TrashDetail: View {
    @EnvironmentObject var model: LibraryModel
    @Binding var selection: Set<String>
    @State private var deleting: TrashDeletion?

    var body: some View {
        let picked = model.trashed.filter { selection.contains($0.id) }
        Group {
            if picked.isEmpty {
                ContentUnavailableView {
                    Label("Recently Deleted", systemImage: "trash")
                } description: {
                    Text(model.trashed.isEmpty ? "Papers you delete stay here for 30 days, so you can put them back."
                                               : "Select a paper to put it back or delete it now.")
                } actions: {
                    if !model.trashed.isEmpty {
                        Button("Empty Recently Deleted…", role: .destructive) {
                            deleting = TrashDeletion(ids: model.trashed.map(\.id), all: true)
                        }
                    }
                }
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        if picked.count == 1, let t = picked.first {
                            Text(t.paper.meta.title.isEmpty ? "Untitled" : t.paper.meta.title)
                                .font(.title2.weight(.semibold)).textSelection(.enabled)
                            if !t.paper.meta.authors.isEmpty {
                                Text(t.paper.meta.authors.joined(separator: ", ")).foregroundStyle(.secondary).lineLimit(3)
                            }
                            Text([t.paper.meta.journal, t.paper.meta.year].filter { !$0.isEmpty }.joined(separator: " · "))
                                .font(.callout).foregroundStyle(.secondary)
                            Text(LibraryModel.daysLeft(t)).font(.callout).foregroundStyle(Color.luntaCopper)
                        } else {
                            Text("\(picked.count) Papers").font(.title2.weight(.semibold))
                        }
                        HStack {
                            Button(picked.count == 1 ? "Put Back" : "Put Back \(picked.count) Papers") {
                                let ids = picked.map(\.id)
                                model.putBack(ids)
                                selection.subtract(ids)
                            }
                            .buttonStyle(.borderedProminent).tint(.luntaTealFill)
                            Button(picked.count == 1 ? "Delete Now…" : "Delete \(picked.count) Now…", role: .destructive) {
                                deleting = TrashDeletion(ids: picked.map(\.id))
                            }
                            .buttonStyle(.bordered)
                        }
                        Text("Put Back returns it to your library with its PDF, reading view, highlights and notes, on all your devices.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    .padding(22)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .modifier(TrashDeleteConfirm(pending: $deleting) { gone in selection.subtract(gone) })
    }
}
#endif
