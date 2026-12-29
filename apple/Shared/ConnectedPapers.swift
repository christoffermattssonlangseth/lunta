// Citations & Similar Papers: a paper's citations followed both ways, and papers like it, from
// OpenAlex (core: paper_connections, connected.rs). Each row says whether the paper is in the
// library (Read) or adds it with one tap, as in Discover. Nothing is asked of OpenAlex until the
// sheet is opened; the core keeps the answer for a few hours, so opening it again is instant.
//
// Find Missing Papers… (a folder's menu): the works its papers cite, or that cite them, that it
// doesn't have (core: collection_missing), added to the folder with one tap.

import SwiftUI
import LuntaCore

/// The lists of the sheet.
enum ConnectedList: String, CaseIterable, Identifiable {
    case citedBy = "Cited By", references = "References", similar = "Similar"
    var id: String { rawValue }
}

/// Whether OpenAlex can be asked about the paper (the core looks it up by DOI, PubMed ID or arXiv id).
func canConnect(_ p: Paper) -> Bool {
    !p.meta.doi.isEmpty || !p.meta.pmid.isEmpty || !p.meta.arxiv.isEmpty
}

/// Paper details: Cited By, References, Similar (each opens the sheet on that list).
struct ConnectedCard: View {
    @EnvironmentObject var model: LibraryModel
    let paper: Paper
    @State private var shown: ConnectedList?
    @State private var mapping = false

    var body: some View {
        if canConnect(paper) {
            Card(title: "Citations & Similar Papers") {
                WrapLayout(spacing: 8) {
                    ForEach(ConnectedList.allCases) { l in
                        Button { shown = l } label: { Label(l.rawValue, systemImage: Self.icon(l)) }
                            .buttonStyle(.bordered).tint(.luntaTeal)
                    }
                    // the same connections drawn as a map, grown by exploring (CitationMapViews.swift)
                    Button { mapping = true } label: { Label("Show Map", systemImage: "point.3.connected.trianglepath.dotted") }
                        .buttonStyle(.bordered).tint(.luntaTeal)
                        .disabled(paper.noLookups)
                        .help(paper.noLookups ? "This paper is kept from online lookups" : "Its references and the works citing it, as a map")
                        .accessibilityHint(paper.noLookups ? "This paper is kept from online lookups" : "")
                }
                Text("From OpenAlex, the open catalogue of scholarly papers.").font(.caption).foregroundStyle(.secondary)
            }
            .sheet(item: $shown) { l in ConnectedSheet(paperID: paper.id, initial: l).environmentObject(model) }
            #if os(macOS)
            .sheet(isPresented: $mapping) { CitationMapSheet(paperID: paper.id).environmentObject(model) }
            #else
            .citationMap(isPresented: $mapping, paperID: paper.id)   // full screen on a phone (iOS/CitationMap.swift)
            #endif
        }
    }

    static func icon(_ l: ConnectedList) -> String {
        switch l {
        case .citedBy: return "arrow.up.forward.circle"
        case .references: return "text.book.closed"
        case .similar: return "square.stack.3d.up"
        }
    }
}

struct ConnectedSheet: View {
    let paperID: String
    var initial: ConnectedList = .citedBy
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var watches = WatchCenter.shared
    @Environment(\.dismiss) private var dismiss

    @State private var list: ConnectedList = .citedBy
    @State private var found: PaperConnections?
    @State private var looking = false
    @State private var failed: String?
    @State private var addingAll = false
    @State private var confirmingAll = false

    private var paper: Paper? { model.paper(paperID) }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Picker("List", selection: $list) {
                        ForEach(ConnectedList.allCases) { l in Text(title(l)).tag(l) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .accessibilityIdentifier("connected.list")
                }
                Section {
                    if looking && found == nil {
                        HStack(spacing: 8) { ProgressView().controlSize(.small); Text("Asking OpenAlex…").foregroundStyle(.secondary) }
                    } else if let failed {
                        Label(failed, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary)
                        Button("Try Again") { Task { await lookUp(refresh: true) } }
                    } else if let f = found {
                        if f.openalex.isEmpty {
                            Text("OpenAlex doesn't have this paper yet.").foregroundStyle(.secondary)
                        } else if hits(f).isEmpty {
                            Text(empty).foregroundStyle(.secondary)
                        } else {
                            if list == .references { addAllRow(f) }
                            ForEach(Array(hits(f).enumerated()), id: \.offset) { DiscoverRow(hit: $0.element) }
                        }
                    }
                } footer: { footer }
            }
            .navigationTitle("Citations & Similar Papers")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .primaryAction) { followButton }
                ToolbarItem(placement: .automatic) {
                    Button { Task { await lookUp(refresh: true) } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                        .disabled(looking)
                        .help("Ask OpenAlex again")
                }
            }
            .confirmationDialog(addAllTitle, isPresented: $confirmingAll, titleVisibility: .visible) {
                Button("Add \(missingReferences.count) Papers") { addAll() }
            } message: { Text("Their details come from OpenAlex; PDFs and reading views are looked for as for any paper you add.") }
        }
        #if os(iOS)
        .presentationDetents([.medium, .large])
        #else
        .frame(minWidth: 520, minHeight: 520)
        #endif
        .accessibilityIdentifier("connected-sheet")
        .task {
            list = initial
            await lookUp(refresh: false)
        }
    }

    private func hits(_ f: PaperConnections) -> [DiscoverHit] {
        switch list {
        case .citedBy: return f.citedBy
        case .references: return f.references
        case .similar: return f.similar
        }
    }

    private func title(_ l: ConnectedList) -> String {
        guard let f = found, !f.openalex.isEmpty else { return l.rawValue }
        let n: UInt32
        switch l {
        case .citedBy: n = f.citedByCount
        case .references: n = max(f.referencesCount, UInt32(f.references.count))
        case .similar: n = UInt32(f.similar.count)
        }
        return n > 0 ? "\(l.rawValue) \(n)" : l.rawValue
    }

    private var empty: String {
        switch list {
        case .citedBy: return "OpenAlex knows of no papers citing this one yet."
        case .references: return "OpenAlex has no references for this paper."
        case .similar: return "OpenAlex lists no similar papers for this one."
        }
    }

    @ViewBuilder private var footer: some View {
        if let f = found, !f.openalex.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                if list == .citedBy && Int(f.citedByCount) > f.citedBy.count {
                    Text("The \(f.citedBy.count) most cited of \(f.citedByCount) papers citing it.")
                }
                if list == .references && Int(f.referencesCount) > f.references.count {
                    Text("The \(f.references.count) of its \(f.referencesCount) references that OpenAlex has details for.")
                }
                if let p = f.problem { Text(p).foregroundStyle(.orange) }
                if let u = URL(string: "https://openalex.org/works/\(f.openalex)") { Link("See it on OpenAlex", destination: u) }
            }
        } else if found == nil {
            Text("Sends this paper's DOI (or PubMed or arXiv id) to OpenAlex, the open catalogue of scholarly papers.")
        }
    }

    // ---- Add All Missing References

    private var missingReferences: [DiscoverHit] {
        (found?.references ?? []).filter { model.libraryID(of: $0) == nil && !model.discoverAdding.contains(LibraryModel.hitKey($0)) }
    }

    private var addAllTitle: String { "Add \(missingReferences.count) references to your library?" }

    @ViewBuilder private func addAllRow(_ f: PaperConnections) -> some View {
        let have = f.references.count - f.references.filter { model.libraryID(of: $0) == nil }.count
        HStack {
            Text("\(have) of \(f.references.count) in your library").font(.callout).foregroundStyle(.secondary)
            Spacer()
            if addingAll {
                ProgressView().controlSize(.small)
            } else if !missingReferences.isEmpty {
                Button("Add All Missing") { if missingReferences.count > 5 { confirmingAll = true } else { addAll() } }
                    .buttonStyle(.borderless).foregroundStyle(Color.luntaTeal)
                    .accessibilityIdentifier("connected.addAll")
            }
        }
    }

    private func addAll() {
        let todo = missingReferences
        addingAll = true
        Task {
            for h in todo { await model.addDiscovered(h) }
            addingAll = false
        }
    }

    // ---- Follow: new papers citing it come to For You

    private var doi: String { paper?.meta.doi ?? "" }

    private var following: Bool {
        watches.watches.contains { $0.kind == .citing && $0.value.caseInsensitiveCompare(doi) == .orderedSame }
    }

    @ViewBuilder private var followButton: some View {
        if !doi.isEmpty {
            if following {
                Label("Following", systemImage: "checkmark").labelStyle(.titleAndIcon).foregroundStyle(.secondary)
            } else {
                Button {
                    watches.add(Watch(kind: .citing, value: doi, label: String((paper?.meta.title ?? doi).prefix(70))))
                } label: { Label("Follow", systemImage: "bell.badge") }
                .help("New papers citing it come to New for You")
            }
        }
    }

    private func lookUp(refresh: Bool) async {
        looking = true
        failed = nil
        let lib = model.lib
        let id = paperID
        do {
            found = try await Task.detached { try lib.paperConnections(id: id, refresh: refresh) }.value
        } catch {
            if found == nil { failed = "OpenAlex couldn't be reached: \(error.readable)" }
        }
        looking = false
    }
}

// MARK: - A folder's missing papers

struct MissingPapersRequest: Identifiable {
    let folderID: String
    let name: String
    var id: String { folderID }
}

@MainActor
final class MissingPapersUI: ObservableObject {
    static let shared = MissingPapersUI()
    @Published var request: MissingPapersRequest?

    func open(folder id: String, name: String) {
        request = MissingPapersRequest(folderID: id, name: name)
    }
}

struct MissingPapersSheet: View {
    let request: MissingPapersRequest
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @State private var found: CollectionMissing?
    @State private var looking = false
    @State private var failed: String?
    @State private var adding: Set<String> = []
    @State private var put: Set<String> = []

    var body: some View {
        NavigationStack {
            List {
                Section {
                    if looking {
                        HStack(spacing: 8) { ProgressView().controlSize(.small); Text("Asking OpenAlex about the folder's papers…").foregroundStyle(.secondary) }
                    } else if let failed {
                        Label(failed, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary)
                        Button("Try Again") { Task { await lookUp() } }
                    } else if let f = found {
                        if f.papers == 0 {
                            Text("None of the folder's papers have a DOI OpenAlex knows.").foregroundStyle(.secondary)
                        } else if f.missing.isEmpty {
                            Text("Nothing its papers share is missing from it.").foregroundStyle(.secondary)
                        }
                        ForEach(Array(f.missing.enumerated()), id: \.offset) { row($0.element) }
                    }
                } footer: {
                    if let f = found, f.papers > 0 {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Papers that \(f.papers == 1 ? "its paper" : "several of its \(f.papers) papers") cite or that cite them, ranked by how many they share and how close they are to the folder.")
                            if let p = f.problem { Text(p).foregroundStyle(.orange) }
                        }
                    } else if found == nil {
                        Text("Sends the DOIs of the folder's papers to OpenAlex, the open catalogue of scholarly papers.")
                    }
                }
            }
            .navigationTitle("Missing from “\(request.name)”")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        #if os(iOS)
        .presentationDetents([.large])
        #else
        .frame(minWidth: 540, minHeight: 540)
        #endif
        .accessibilityIdentifier("missing-papers-sheet")
        .task { await lookUp() }
    }

    @ViewBuilder private func row(_ m: MissingPaper) -> some View {
        let key = LibraryModel.hitKey(m.hit)
        let id = model.libraryID(of: m.hit)
        let inFolder = id.map { put.contains($0) || model.paper($0)?.collections.contains(request.folderID) == true } ?? false
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Text(m.hit.meta.title).font(.body.weight(.medium)).lineLimit(3)
                Text([m.hit.meta.authorLine, m.hit.meta.journal, m.hit.meta.year].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                Text(shares(m)).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
            Spacer(minLength: 6)
            if inFolder {
                Label("In Folder", systemImage: "checkmark.circle.fill").labelStyle(.iconOnly).font(.title3).foregroundStyle(Color.luntaTeal)
                    .help("In this folder")
            } else if adding.contains(key) {
                ProgressView().controlSize(.small)
            } else {
                Button {
                    adding.insert(key)
                    Task {
                        if let id = await model.addDiscovered(m.hit) {
                            model.setMembership([id], collection: request.folderID, true)
                            put.insert(id)
                        }
                        adding.remove(key)
                    }
                } label: { Label(id == nil ? "Add to Folder" : "Put in Folder", systemImage: "folder.badge.plus").labelStyle(.iconOnly).font(.title3) }
                .buttonStyle(.borderless).foregroundStyle(Color.luntaTeal)
                .help(id == nil ? "Add to your library, in this folder" : "In your library: put it in this folder")
            }
        }
        .padding(.vertical, 4)
    }

    private func shares(_ m: MissingPaper) -> String {
        var parts: [String] = []
        if m.citedByThese > 0 { parts.append("Cited by \(m.citedByThese) of its papers") }
        if m.citesThese > 0 { parts.append("cites \(m.citesThese)") }
        if model.libraryID(of: m.hit) != nil { parts.append("in your library") }
        let s = parts.joined(separator: ", ")
        return s.prefix(1).uppercased() + s.dropFirst()
    }

    private func lookUp() async {
        looking = true
        failed = nil
        let lib = model.lib
        let id = request.folderID
        do {
            found = try await Task.detached { try lib.collectionMissing(collection: id) }.value
        } catch {
            failed = "OpenAlex couldn't be reached: \(error.readable)"
        }
        looking = false
    }
}

/// The Find Missing Papers sheet, on the library window (Mac) and the library (iPhone, iPad).
struct MissingPapersPresenter: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var ui = MissingPapersUI.shared
    #if os(iOS)
    @Environment(\.luntaScene) private var scene
    #endif

    func body(content: Content) -> some View {
        #if os(iOS)
        content.sheet(item: $ui.request.inScene("missingPapers", scene, id: { AnyHashable($0.id) })) { r in MissingPapersSheet(request: r).environmentObject(model) }
        #else
        content.sheet(item: $ui.request) { r in MissingPapersSheet(request: r).environmentObject(model) }
        #endif
    }
}

extension View {
    func missingPapersSheet() -> some View { modifier(MissingPapersPresenter()) }
}
