import SwiftUI
import LuntaCore

// Organize with AI: a folder's (or the library's) papers grouped by what they are about, to add
// as tags or subfolders, and an agent's proposal to do the same (lunta-mcp's propose_categories),
// both reviewed in one sheet: the groups, each paper ticked, Apply or Cancel/Reject. The core
// (core/src/categorize.rs) groups the papers on this device without a model; Apple's on-device
// model only names the groups (their shared words and a few titles; never Private Cloud Compute),
// so nothing leaves the device. Papers kept away from AI are in no group and never changed. Only
// adds: no tag or folder is removed or renamed, and a name the library has already is reused.
// Applied groups can be undone here; an agent's, applied, are the agent's changes (Agent Changes,
// Undo). Also Suggested Tags: the user's tags on papers like this one, for a paper just added.

struct CategorizeRequest: Identifiable {
    enum Kind {
        case folder(id: String, name: String)
        case library
        case proposal(String)
    }
    let kind: Kind
    let id = UUID()
}

@MainActor
final class CategorizeUI: ObservableObject {
    static let shared = CategorizeUI()
    @Published var request: CategorizeRequest? {
        didSet { if request == nil, let lib { refresh(lib) } }
    }
    /// Agents' proposals waiting for the user (`refresh`).
    @Published private(set) var waiting: [CategoryProposal] = []
    private var lib: Library?

    /// Reads the proposals waiting again (on a library change, the app coming to the front).
    func refresh(_ lib: Library) {
        self.lib = lib
        let now = lib.categoryProposals()
        if now != waiting { waiting = now }
    }

    func open(folder id: String, name: String) { request = CategorizeRequest(kind: .folder(id: id, name: name)) }
    func openLibrary() { request = CategorizeRequest(kind: .library) }
    func openProposal(_ id: String) { request = CategorizeRequest(kind: .proposal(id)) }
}

/// A group as the sheet shows it: a name that can be changed (not an agent's), its papers, which are ticked.
struct ReviewGroup: Identifiable {
    let id: String
    var name: String
    var asFolder: Bool
    var isNew: Bool
    var detail: String
    var papers: [ReviewPaper]
    var on: Bool = true
}

struct ReviewPaper: Identifiable {
    let id: String          // the paper's id (own) or the change's index (an agent's)
    let paperID: String
    let title: String
    let problem: String
    var on: Bool
    var index: UInt32 = 0
}

struct CategorizeSheet: View {
    let request: CategorizeRequest
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @StateObject private var engine = AskEngine(scope: .paper("__organize__"))
    @State private var groups: [ReviewGroup] = []
    @State private var loading = true
    @State private var naming = false
    @State private var namedByModel = false
    @State private var asFolders = false
    @State private var kept: UInt32 = 0
    @State private var reason = ""
    @State private var done: String?
    @State private var undo: TidyUndo?
    @State private var agentUndo: (agent: String, since: Int64)?
    @State private var expanded: Set<String> = []

    private var folderID: String? { if case .folder(let id, _) = request.kind { id } else { nil } }
    private var proposalID: String? { if case .proposal(let id) = request.kind { id } else { nil } }
    private var title: String {
        switch request.kind {
        case .folder(_, let name): "Organize “\(name)”"
        case .library: "Organize Library"
        case .proposal: "Proposal from an Agent"
        }
    }
    private var picked: Int { groups.filter(\.on).reduce(0) { $0 + $1.papers.filter { $0.on && $0.problem.isEmpty }.count } }

    var body: some View {
        NavigationStack {
            List {
                if let done {
                    Section {
                        Label(done, systemImage: "checkmark.circle").foregroundStyle(Color.luntaTeal)
                        if undo != nil || agentUndo != nil {
                            Button("Undo") { undoApplied() }
                        }
                    }
                } else if loading {
                    HStack(spacing: 8) { ProgressView().controlSize(.small); Text(naming ? "Naming the groups on this device…" : "Grouping the papers…").foregroundStyle(.secondary) }
                } else {
                    header
                    if groups.isEmpty {
                        Text(proposalID == nil ? "No groups found: too few papers share what they are about." : "Nothing in this proposal can be applied.").foregroundStyle(.secondary)
                    }
                    ForEach($groups) { $g in groupSection($g) }
                }
            }
            #if os(macOS)
            .listStyle(.inset(alternatesRowBackgrounds: false))
            #endif
            .navigationTitle(title)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                if done == nil {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(proposalID == nil ? "Cancel" : "Reject") { reject() }
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Apply\(picked > 0 ? " (\(picked))" : "")") { apply() }.disabled(picked == 0 || loading)
                    }
                } else {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 560, minHeight: 560)
        #endif
        .task { await load() }
    }

    @ViewBuilder private var header: some View {
        Section {
            if proposalID == nil {
                Picker("Add as", selection: $asFolders) {
                    Text("Tags").tag(false)
                    Text(folderID == nil ? "Folders" : "Subfolders").tag(true)
                }
                .pickerStyle(.segmented)
                .onChange(of: asFolders) { _, _ in Task { await load() } }
            } else if !reason.isEmpty {
                Text(reason)
            }
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                if proposalID != nil {
                    Text("An AI agent proposes these. Nothing has changed yet: untick what you don't want, then Apply. Applied changes are listed in Agent Changes, where Undo takes them back.")
                } else {
                    Text("Grouped on this device from the papers' titles, keywords, abstracts, your highlights and notes, tags and folders. " +
                         (namedByModel ? "Named by the on-device model; it can be wrong. " : "Named from the words they share. ") +
                         "Your own tags and folders are used where they fit. Untick what you don't want; names can be changed. Nothing is removed.")
                }
                if kept > 0 {
                    Text(kept == 1 ? "1 paper kept away from AI was left out." : "\(kept) papers kept away from AI were left out.")
                }
            }
        }
    }

    private func groupSection(_ g: Binding<ReviewGroup>) -> some View {
        let v = g.wrappedValue
        return Section {
            if expanded.contains(v.id) || v.papers.count <= 6 {
                ForEach(g.papers) { $p in
                    Toggle(isOn: $p.on) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(p.title).lineLimit(2)
                            if !p.problem.isEmpty { Text(p.problem).font(.caption).foregroundStyle(.secondary) }
                        }
                    }
                    #if os(macOS)
                    .toggleStyle(.checkbox)
                    #endif
                    .disabled(!v.on || !p.problem.isEmpty)
                    .font(.callout)
                }
            } else {
                Button("Show \(v.papers.count) Papers") { expanded.insert(v.id) }.font(.callout)
            }
        } header: {
            VStack(alignment: .leading, spacing: 4) {
                HStack {
                    Toggle(isOn: g.on) { EmptyView() }
                        #if os(macOS)
                        .toggleStyle(.checkbox)
                        #endif
                        .labelsHidden()
                    if proposalID == nil {
                        TextField("Name", text: g.name).textFieldStyle(.roundedBorder).font(.headline)
                    } else {
                        Text(v.name).font(.headline)
                    }
                    Spacer()
                    Pill(text: kindLabel(v), icon: v.asFolder ? "folder" : "tag", color: .luntaTeal, truncates: false)
                }
                if !v.detail.isEmpty { Text(v.detail).font(.caption).foregroundStyle(.secondary).textCase(nil) }
            }
            .textCase(nil)
        }
    }

    private func kindLabel(_ g: ReviewGroup) -> String {
        switch (g.asFolder, g.isNew) {
        case (false, true): "New Tag"
        case (false, false): "Your Tag"
        case (true, true): "New Folder"
        case (true, false): "Your Folder"
        }
    }

    // MARK: loading

    private func load() async {
        loading = true
        defer { loading = false }
        let lib = model.lib
        if let pid = proposalID {
            guard let p = try? lib.categoryProposal(id: pid) else {
                model.errorMessage = "The proposal isn't there any more."
                dismiss()
                return
            }
            if p.status != "waiting" { done = p.status == "applied" ? "This proposal was applied already." : "This proposal was rejected." }
            reason = p.reason
            groups = p.groups.enumerated().map { i, g in
                ReviewGroup(id: "p\(i)", name: g.name, asFolder: g.asFolder, isNew: g.isNew,
                            detail: g.parentPath.isEmpty ? "" : "In \(g.parentPath)",
                            papers: g.papers.map { ReviewPaper(id: "\($0.index)", paperID: $0.paperId, title: $0.title, problem: $0.problem, on: $0.problem.isEmpty, index: $0.index) })
            }
            return
        }
        let fid = folderID, folders = asFolders
        let s = await Task.detached {
            lib.suggestCategories(scope: fid.map { CategorizeScope.folder(id: $0) } ?? .library, mode: folders ? (fid == nil ? CategorizeMode.folders : .subfolders) : .tags)
        }.value
        kept = s.keptFromAi
        var named = s.groups
        namedByModel = false
        // the on-device model names the groups that have no name of the user's (never the cloud)
        let unnamed = named.filter { !$0.existing }
        if !unnamed.isEmpty, engine.onDeviceReady {
            naming = true
            let p = lib.categorizePrompt(groups: unnamed)
            if let answer = await engine.plainAnswer(p.prompt, instructions: p.instructions, onDeviceOnly: true) {
                let better = lib.categorizeNamesFromAnswer(prompt: p, answer: answer, groups: unnamed)
                let byKey = Dictionary(uniqueKeysWithValues: better.map { ($0.key, $0) })
                named = named.map { byKey[$0.key] ?? $0 }
                namedByModel = true
            }
            naming = false
        }
        groups = named.map { g in
            ReviewGroup(id: g.key, name: g.name, asFolder: asFolders, isNew: !g.existing,
                        detail: ([g.topTerms.prefix(4).joined(separator: ", ")] + (g.existing ? [] : fitsLine(g))).filter { !$0.isEmpty }.joined(separator: " · "),
                        papers: g.paperIds.map { ReviewPaper(id: $0, paperID: $0, title: title(of: $0), problem: "", on: true) })
        }
    }

    private func fitsLine(_ g: CategoryGroup) -> [String] {
        let names = asFolders ? g.folders.map(\.path) : g.tags
        return names.isEmpty ? [] : ["Like your " + (asFolders ? "folder " : "tag ") + names.prefix(2).joined(separator: ", ")]
    }

    private func title(of id: String) -> String {
        let t = model.paper(id)?.meta.title ?? ""
        return t.isEmpty ? "Untitled" : t
    }

    // MARK: apply, reject, undo

    private func apply() {
        if let pid = proposalID {
            let only = groups.filter(\.on).flatMap { $0.papers.filter { $0.on && $0.problem.isEmpty }.map(\.index) }
            let start = Int64(Date().timeIntervalSince1970 * 1000) - 1
            let agent = (try? model.lib.categoryProposal(id: pid))?.agent ?? ""
            do {
                let out = try model.lib.applyCategoryProposal(id: pid, only: only)
                model.reload()
                done = out.summary + (out.skipped.isEmpty ? "" : " \(out.skipped.count) left as they were.")
                agentUndo = out.applied > 0 ? (agent, start) : nil
            } catch {
                model.errorMessage = "Couldn't apply it: \(error.readable)"
            }
            return
        }
        let parent = asFolders ? folderID : nil
        let adds = groups.filter(\.on).compactMap { g -> CategoryAdd? in
            let ids = g.papers.filter(\.on).map(\.paperID)
            let name = g.name.trimmingCharacters(in: .whitespacesAndNewlines)
            return ids.isEmpty || name.isEmpty ? nil : CategoryAdd(name: name, asFolder: asFolders, parent: parent, paperIds: ids)
        }
        guard let u = model.applyTidy({ try $0.applyCategories(adds: adds) }) else { return }
        undo = u
        done = u.summary
    }

    private func reject() {
        if let pid = proposalID {
            do { try model.lib.rejectCategoryProposal(id: pid) } catch { model.errorMessage = "Couldn't reject it: \(error.readable)" }
        }
        dismiss()
    }

    private func undoApplied() {
        if let u = undo {
            model.undoTidy(u)
        } else if let a = agentUndo {
            // exactly the changes this Apply wrote (the agent's, since then)
            let ids = ((try? model.lib.agentChanges(maxRuns: 20)) ?? []).flatMap(\.changes).filter { $0.agent == a.agent && $0.at >= a.since && $0.state == .canUndo }.map(\.id)
            do { _ = try model.lib.undoAgentChanges(ids: ids) } catch { model.errorMessage = "Couldn't undo: \(error.readable)" }
            model.reload()
        }
        undo = nil
        agentUndo = nil
        done = "Undone."
    }
}

/// The Organize sheet, on the library window (Mac) and the library (iPhone, iPad).
struct CategorizePresenter: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var ui = CategorizeUI.shared
    #if os(iOS)
    @Environment(\.luntaScene) private var scene
    #endif

    func body(content: Content) -> some View {
        #if os(iOS)
        content.sheet(item: $ui.request.inScene("categorize", scene, id: { AnyHashable($0.id) })) { r in CategorizeSheet(request: r).environmentObject(model) }
            .task(id: model.counts.all) { ui.refresh(model.lib) }
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in ui.refresh(model.lib) }
        #else
        content.sheet(item: $ui.request) { r in CategorizeSheet(request: r).environmentObject(model) }
            .task(id: model.counts.all) { ui.refresh(model.lib) }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in ui.refresh(model.lib) }
        #endif
    }
}

extension View {
    func categorizeSheet() -> some View { modifier(CategorizePresenter()) }
}

/// Agents' proposals waiting for the user: a row that opens the newest (none while there are none).
/// The list is kept by `CategorizeUI.refresh`, which the library calls (`.categorizeRefresh()`).
struct AgentProposalsButton: View {
    @ObservedObject private var ui = CategorizeUI.shared

    var body: some View {
        if let p = ui.waiting.first {
            Button { CategorizeUI.shared.openProposal(p.id) } label: {
                Label(ui.waiting.count == 1 ? "Review Agent Proposal…" : "Review Agent Proposals (\(ui.waiting.count))…", systemImage: "sparkles")
            }
            .help(p.reason)
        }
    }
}

/// Suggested Tags: the user's tags on papers like this one (or named in its title), for a paper
/// without many tags yet; a tap adds one. Found on this device, without a model.
struct SuggestedTags: View {
    @EnvironmentObject var model: LibraryModel
    let paperID: String
    @State private var found: [TagSuggestion] = []

    var body: some View {
        let shown = found.filter { model.paper(paperID)?.tags.contains($0.tag) != true }
        // always there (empty: no height), so its task runs
        VStack(alignment: .leading, spacing: 0) {
            if !shown.isEmpty {
                WrapLayout(spacing: 6) {
                    Text("Suggested:").font(.caption).foregroundStyle(.secondary)
                    ForEach(shown, id: \.tag) { s in
                        Button { model.setTag([paperID], s.tag, true) } label: {
                            Label(s.tag, systemImage: "plus").font(.caption)
                                .padding(.horizontal, 8).padding(.vertical, 3)
                                .background(Capsule().strokeBorder(Color.luntaTeal.opacity(0.5)))
                        }
                        .buttonStyle(.plain)
                        .help(s.because.capitalizedFirst)
                    }
                }
            }
        }
        .task(id: paperID) {
            let lib = model.lib, id = paperID
            guard let p = model.paper(id), !p.keepFromAi, p.tags.count < 2 else { found = []; return }
            found = await Task.detached { lib.suggestTags(paperId: id) }.value
        }
    }
}
