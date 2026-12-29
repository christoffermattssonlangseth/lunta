import SwiftUI
import LuntaCore

extension DiscoverHit: Identifiable {
    public var id: String { meta.doi.isEmpty ? meta.title : meta.doi }
}

/// Banner that makes it obvious the results come from outside the library.
struct BeyondBanner: View {
    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "globe.europe.africa.fill").font(.title2).foregroundStyle(Color.luntaTeal)
            VStack(alignment: .leading, spacing: 2) {
                Text("Beyond your library").font(.headline)
                Text("Searching 250 million papers on OpenAlex. Add any of them to Lunta.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color.luntaTeal.opacity(0.10)))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Color.luntaTeal.opacity(0.25), style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
    }
}

extension LibraryModel {
    /// The library id of a search result, including papers added since the search ran.
    func libraryID(of hit: DiscoverHit) -> String? {
        if let id = hit.inLibrary ?? discoverResults.first(where: { $0.id == hit.id })?.inLibrary { return id }
        let key = Self.hitKey(hit)
        if let id = addedHits[key] { return id }   // added from any list (an author's papers, too)
        return WatchCenter.shared.finds.first { $0.hit.inLibrary != nil && Self.hitKey($0.hit) == key }?.hit.inLibrary
            ?? HighlightsCenter.shared.paper(key)?.inLibrary
            ?? SiteFeedsCenter.shared.item(key)?.inLibrary
            ?? AcrossCenter.shared.paper(key)?.inLibrary
            ?? FromLibraryCenter.shared.paper(key)?.inLibrary
    }
}

/// Shows a library paper in the paper list (All Papers, selected). Set by the library window.
private struct ShowInLibraryKey: EnvironmentKey { static let defaultValue: ((String) -> Void)? = nil }
extension EnvironmentValues {
    var showInLibrary: ((String) -> Void)? {
        get { self[ShowInLibraryKey.self] }
        set { self[ShowInLibraryKey.self] = newValue }
    }
}

/// A paper being added: what is being done for it now ("Finding the details…", "Finding the
/// PDF…", "Making the reading view…"), or why its details couldn't be found, with Retry.
/// Also shows an agent's pending reading view request in the paper's details.
struct AddingStatus: View {
    @EnvironmentObject var model: LibraryModel
    let paperID: String

    var body: some View {
        if let problem = model.addProblems[paperID] {
            VStack(alignment: .leading, spacing: 8) {
                Label(problem, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.secondary)
                Button { model.retryAdd(paperID) } label: { Label("Retry", systemImage: "arrow.clockwise") }
                    .buttonStyle(.bordered).tint(.luntaTeal)
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("adding.problem")
        } else if let doing = model.preparing[paperID] {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(doing).font(.callout).foregroundStyle(.secondary)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("adding.progress")
        }
        if model.pendingRemakes[paperID] != nil {
            Label("An agent asked for this reading view to be remade", systemImage: "wand.and.stars")
                .font(.callout).foregroundStyle(.secondary)
        }
    }
}

/// Opens a paper from the search results: the reader window on the Mac, the reader on iPhone.
struct OpenAddedPaper: View {
    let id: String
    var compact = false
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif

    var body: some View {
        #if os(macOS)
        Button { openWindow(value: id) } label: { label }
            .buttonStyle(compact ? AnyButtonStyle(.borderless) : AnyButtonStyle(.borderedProminent))
            .tint(compact ? nil : .luntaTealFill)
            .help("Open this paper")
        #else
        // (the library's stack opens it: a link pushed nothing from a page New for You pushed by its item)
        Button { ReadPaper.post(id) } label: { label }
            .buttonStyle(compact ? AnyButtonStyle(.borderless) : AnyButtonStyle(.borderedProminent))
            .tint(compact ? nil : .luntaTealFill)
        #endif
    }

    private var label: some View {
        Label(compact ? "Read" : "Read Paper", systemImage: compact ? "checkmark.circle.fill" : "book")
            .font(compact ? .callout.weight(.medium) : .body)
    }
}

struct AnyButtonStyle: PrimitiveButtonStyle {
    private let make: (Configuration) -> AnyView
    init<S: PrimitiveButtonStyle>(_ s: S) { make = { AnyView(s.makeBody(configuration: $0)) } }
    func makeBody(configuration: Configuration) -> some View { make(configuration) }
}

struct DiscoverRow: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var watches = WatchCenter.shared   // redraw when a watch's find is added
    let hit: DiscoverHit
    @State private var adding = false

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Text(hit.meta.title).font(.body.weight(.medium)).lineLimit(3)
                Text([hit.meta.authorLine, hit.meta.journal, hit.meta.year].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                HStack(spacing: 4) {
                    if hit.openAccess { Pill(text: "Open access", icon: "lock.open", color: .green) }
                    if hit.citedBy > 0 { Pill(text: "Cited \(hit.citedBy)", color: .secondary) }
                }
            }
            Spacer(minLength: 6)
            if let id = model.libraryID(of: hit) {
                OpenAddedPaper(id: id, compact: true).tint(.luntaTeal)
            } else if adding || model.discoverAdding.contains(LibraryModel.hitKey(hit)) {
                ProgressView().controlSize(.small).help("Adding to your library (it carries on while you search)")
            } else {
                Button {
                    adding = true
                    Task { await model.addDiscovered(hit); adding = false }
                } label: { Label("Add", systemImage: "plus.circle.fill").labelStyle(.iconOnly).font(.title3) }
                .buttonStyle(.borderless).foregroundStyle(Color.luntaTeal)
                .help("Add to your library")
            }
        }
        .padding(.vertical, 4)
    }
}

struct DiscoverDetail: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.showInLibrary) private var showInLibrary
    @ObservedObject private var watches = WatchCenter.shared   // redraw when a watch's find is added
    let hit: DiscoverHit
    @State private var adding = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 6) {
                    if model.libraryID(of: hit) == nil {
                        Pill(text: "Not in your library", icon: "globe", color: .luntaTeal)
                    }
                    if hit.openAccess { Pill(text: "Open access", icon: "lock.open", color: .green) }
                }
                Text(hit.meta.title).font(.title2.weight(.bold)).textSelection(.enabled)
                if !hit.meta.authors.isEmpty {
                    Text(hit.meta.authors.prefix(12).joined(separator: ", ") + (hit.meta.authors.count > 12 ? " et al." : ""))
                        .font(.callout).foregroundStyle(.secondary)
                }
                Text([hit.meta.journal, WatchCenter.publishedDate(hit.meta.date) == nil ? hit.meta.year : "",
                      hit.citedBy > 0 ? "cited \(hit.citedBy)×" : ""].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary)
                if let pub = WatchCenter.publishedLabel(hit.meta.date), WatchCenter.publishedDate(hit.meta.date) != nil {
                    Label(pub, systemImage: "calendar").font(.caption).foregroundStyle(.secondary)
                }
                if let id = model.libraryID(of: hit) {
                    HStack(spacing: 10) {
                        OpenAddedPaper(id: id).tint(.luntaTeal)
                        if let showInLibrary {
                            Button { showInLibrary(id) } label: { Label("Show in Library", systemImage: "books.vertical") }
                                .buttonStyle(.bordered).tint(.luntaTeal)
                        }
                    }
                    Label("In your library", systemImage: "checkmark.circle.fill")
                        .font(.footnote).foregroundStyle(Color.luntaTeal)
                } else {
                    HStack(spacing: 10) {
                        let busy = adding || model.discoverAdding.contains(LibraryModel.hitKey(hit))
                        Button { add(mustRead: false) } label: { Label(busy ? "Adding…" : "Add to Library", systemImage: "plus") }
                            .buttonStyle(.borderedProminent).tint(.luntaTealFill).disabled(busy)
                        Button { add(mustRead: true) } label: { Label("Add as Must Read", systemImage: "bookmark") }
                            .buttonStyle(.bordered).tint(.luntaTeal).disabled(busy)
                            .help("Add it and put it on your Must Read list")
                    }
                }
                ShareLink(item: hit.shareText, subject: Text(hit.meta.title)) {
                    Label("Share", systemImage: "square.and.arrow.up")
                }
                .buttonStyle(.bordered).tint(.luntaTeal)
                if !hit.meta.abstractText.isEmpty {
                    Card(title: "Abstract") { Text(hit.meta.abstractText).lineSpacing(3).textSelection(.enabled) }
                }
                if !hit.meta.doi.isEmpty, let u = URL(string: "https://doi.org/\(hit.meta.doi)") {
                    Link("doi:\(hit.meta.doi)", destination: u).font(.callout).tint(.luntaTeal)
                }
            }
            .padding(22)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func add(mustRead: Bool) {
        adding = true
        Task {
            if let id = await model.addDiscovered(hit) {
                if mustRead { model.setMustRead([id], true) }
                HighlightsCenter.shared.added(key: LibraryModel.hitKey(hit), id: id)
                SiteFeedsCenter.shared.added(key: LibraryModel.hitKey(hit), id: id)
                AcrossCenter.shared.added(key: LibraryModel.hitKey(hit), id: id)
                FromLibraryCenter.shared.added(key: LibraryModel.hitKey(hit), id: id)
            }
            adding = false
        }
    }
}

extension DiscoverHit {
    /// Where the paper lives online: its DOI, else the link it was found at.
    var shareLink: String {
        !meta.doi.isEmpty ? "https://doi.org/\(meta.doi)" : meta.url
    }

    /// The paper as text to send someone: title, authors and journal, and its link.
    var shareText: String {
        let who = meta.authors.first.map { meta.authors.count > 1 ? "\($0) et al." : $0 } ?? ""
        let line = [who, meta.journal, meta.year].filter { !$0.isEmpty }.joined(separator: " · ")
        return [meta.title, line, shareLink].filter { !$0.isEmpty }.joined(separator: "\n")
    }
}
