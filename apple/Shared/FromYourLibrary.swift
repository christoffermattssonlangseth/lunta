import SwiftUI
import LuntaCore

// "From your library" in New for You: once a week, papers your library is built on but that you
// don't have, whatever their age (the ones several of your papers cite, or that cite several of
// them). The core does the work (core/src/foryou/fromlib.rs, `FromYourLibrary`: OpenAlex's
// references and citations of your papers, ranked by how many of yours they share and by your
// interests) and keeps the week's list in the library's from-your-library.json, shared with every
// device. Here: when to look, and the views. Off until turned on: it sends your papers' DOIs to
// OpenAlex.

@MainActor
final class FromLibraryCenter: ObservableObject {
    static let shared = FromLibraryCenter()
    @Published private(set) var view: FromLibraryView?
    @Published private(set) var running = false
    private var core: FromYourLibrary?
    private var coreFor: URL?
    private weak var model: LibraryModel?
    private var timer: Timer?

    private static var tz: Int32 { Int32(TimeZone.current.secondsFromGMT() / 60) }
    private static var nowMs: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

    func start(_ model: LibraryModel) {
        self.model = model
        reload()
        if LibraryModel.uiTesting { return }   // UI tests: the fixture's papers, no runs
        Task { await runIfDue() }
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 30 * 60, repeats: true) { _ in
            Task { @MainActor in await FromLibraryCenter.shared.runIfDue() }
        }
    }

    /// The core's handle on the open library (made again when another library opens).
    private func handle() -> FromYourLibrary? {
        guard let model else { return nil }
        if core == nil || coreFor != model.libraryURL {
            let local = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("Margins/ForYou", isDirectory: true)
            try? FileManager.default.createDirectory(at: local, withIntermediateDirectories: true)
            CloudLibrary.startDownload(model.libraryURL.appendingPathComponent("from-your-library.json"))
            core = FromYourLibrary(library: model.lib, libraryDir: model.libraryURL.path, localDir: local.path)
            coreFor = model.libraryURL
        }
        return core
    }

    func reload() {
        guard let h = handle() else { return }
        view = h.view(nowMs: Self.nowMs, tzMin: Self.tz)
    }

    /// At start and every half hour: the week's papers when they are due (a phone leaves the first
    /// two hours to a computer).
    func runIfDue() async {
        guard let h = handle() else { return }
        #if os(iOS)
        let phone = true
        #else
        let phone = false
        #endif
        if h.isDue(nowMs: Self.nowMs, phone: phone) { await run() } else { reload() }
    }

    /// Looks for the week's papers now (some OpenAlex requests, seconds).
    func run() async {
        guard let h = handle(), !running else { return }
        running = true
        let now = Self.nowMs
        _ = try? await Task.detached { try h.run(nowMs: now) }.value
        running = false
        reload()
    }

    func setOn(_ on: Bool) {
        guard let h = handle() else { return }
        try? h.setOn(on: on)
        reload()
        if on { Task { await run() } }
    }

    func dismiss(_ p: FromLibraryPaper) {
        try? handle()?.dismiss(key: p.key)
        reload()
    }

    /// A paper (from here or its detail) was added to the library.
    func added(key: String, id: String) {
        guard view?.papers.contains(where: { $0.key == key }) == true else { return }
        try? handle()?.added(key: key, id: id)
        reload()
    }

    func paper(_ key: String) -> FromLibraryPaper? { view?.papers.first { $0.key == key } }
}

extension FromLibraryPaper: Identifiable {
    public var id: String { "fl:" + key }

    /// As a search result, for the paper's detail and for adding it.
    var hit: DiscoverHit {
        DiscoverHit(meta: PaperMeta(title: title, authors: authors, date: date, journal: journal, volume: "", issue: "",
                                    pages: "", publisher: "", doi: doi, pmid: "", pmcid: "", arxiv: "", url: link,
                                    abstractText: abstractText, keywords: [], license: ""),
                    citedBy: 0, openAccess: false, inLibrary: inLibrary)
    }
}

/// "From your library" in the New for You list.
struct FromLibrarySection: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var center = FromLibraryCenter.shared
    @Binding var selection: String?
    /// iPhone and iPad: push a paper's detail
    var push: (FromLibraryPaper) -> Void = { _ in }

    static let privacyNote = "This sends the DOIs of your papers to OpenAlex."

    var body: some View {
        if let v = center.view {
            if !v.on {
                Section { intro } header: { header(nil) }
            } else {
                Section {
                    if let p = v.problem {
                        VStack(alignment: .leading, spacing: 6) {
                            Label("Couldn’t get papers from your library", systemImage: "exclamationmark.triangle")
                                .font(.subheadline.weight(.semibold)).foregroundStyle(.orange)
                            Text(p).font(.callout).foregroundStyle(.secondary)
                            Button { Task { await center.run() } } label: { Label("Retry", systemImage: "arrow.clockwise") }
                                .buttonStyle(.bordered).tint(.luntaTeal)
                        }
                        .padding(.vertical, 4)
                    }
                    if v.papers.isEmpty, v.problem == nil {
                        Text(center.running || v.lastRun == nil ? "Looking through your library…" : "No new suggestions this week.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    ForEach(v.papers) { p in row(p).tag(p.id) }
                } header: { header(v) }
            }
        }
    }

    private func header(_ v: FromLibraryView?) -> some View {
        ForYouHeader(title: "From your library", systemImage: "books.vertical", subtitle: v?.subtitle.isEmpty == false ? v?.subtitle : nil) {
            if center.running { ProgressView().controlSize(.small) }
            else if v?.on == true {
                Button { Task { await center.run() } } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.borderless).help("Look through your library again")
            }
        }
    }

    private var intro: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Papers your library is built on but that you don’t have yet, old or new: the ones several of your papers cite, or that cite several of them. Updated once a week.")
                .font(.callout).foregroundStyle(.secondary)
            Button { center.setOn(true) } label: { Label("Show From Your Library", systemImage: "books.vertical") }
                .buttonStyle(.borderedProminent).tint(.luntaTealFill).disabled(center.running)
            Text(Self.privacyNote).font(.caption).foregroundStyle(.secondary)
        }
        .padding(.vertical, 4)
    }

    @ViewBuilder private func row(_ p: FromLibraryPaper) -> some View {
        #if os(iOS)
        NavigationLink { DiscoverDetail(hit: p.hit) } label: { FromLibraryRow(paper: p) }
            .swipeActions { Button("Not for Me", systemImage: "hand.thumbsdown") { center.dismiss(p) }.tint(.gray) }
            // (a secondary click or a long press: the same, with Read or Add and Share)
            .contextMenu { FeedPaperMenu(hit: p.hit, added: { center.added(key: p.key, id: $0) }, dismiss: { center.dismiss(p) }) }
        #else
        FromLibraryRow(paper: p)
            .contextMenu { Button("Not for Me", systemImage: "hand.thumbsdown") { center.dismiss(p) } }
        #endif
    }
}

/// One paper: title, authors · journal · year, why it's here, one line from the abstract, Add /
/// Not for Me.
struct FromLibraryRow: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var center = FromLibraryCenter.shared
    let paper: FromLibraryPaper
    @State private var adding = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(paper.title).font(.headline).lineLimit(3)
            Text(paper.byline).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            if !paper.reason.isEmpty {
                Label(paper.reason, systemImage: "link").font(.caption).foregroundStyle(Color.luntaTeal).lineLimit(2)
            }
            if !paper.line.isEmpty { Text(paper.line).font(.subheadline).lineLimit(3) }
            HStack(spacing: 4) {
                if let id = paper.inLibrary ?? model.libraryID(of: paper.hit) {
                    OpenAddedPaper(id: id, compact: true).tint(.luntaTeal).fixedSize()
                } else {
                    Button { add() } label: {
                        HStack(spacing: 4) {
                            if adding { ProgressView().controlSize(.mini).tint(.white) } else { Image(systemName: "plus") }
                            Text(adding ? "Adding…" : "Add")
                        }
                        .font(.subheadline.weight(.semibold)).foregroundStyle(.white)
                        .padding(.horizontal, 14).padding(.vertical, 6)
                        .background(Capsule().fill(Color.luntaTealFill))
                        .fixedSize()
                    }
                    .buttonStyle(.borderless).disabled(adding)
                }
                Spacer(minLength: 8)
                Button { center.dismiss(paper) } label: {
                    Image(systemName: "hand.thumbsdown").foregroundStyle(.secondary)
                        .frame(minWidth: 40, minHeight: 32).contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Not for Me")
                .help("Not for me: hides it, and papers like it come lower here")
            }
        }
        .padding(.vertical, 6)
    }

    private func add() {
        adding = true
        Task {
            if let id = await model.addDiscovered(paper.hit) { center.added(key: paper.key, id: id) }
            adding = false
        }
    }
}

/// The setting: on or off.
struct FromLibrarySettings: View {
    @ObservedObject private var center = FromLibraryCenter.shared

    var body: some View {
        Section {
            Toggle("Show From your library", isOn: Binding(get: { center.view?.on ?? false }, set: { center.setOn($0) }))
        } header: { Text("From your library") } footer: {
            Text("Once a week, papers that several of your papers cite, or that cite several of them, and that aren’t in your library. \(FromLibrarySection.privacyNote)")
        }
        .onAppear { center.reload() }
    }
}
