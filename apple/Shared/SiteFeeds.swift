import SwiftUI
import LuntaCore

// "From the sites you follow" in New for You: news and blog posts from sites you choose (a lab's
// blog, a journal's news), by their RSS or Atom feeds, fetched straight from each site. The core
// does the work (core/src/foryou/feeds.rs, `SiteFeeds`: finding a site's feed, reading it, the last
// week's posts) and keeps it in the library's site-feeds.json, shared with every device. Here: when
// to look, adding a post (by its DOI when it has one, else as a web page), and the views.

@MainActor
final class SiteFeedsCenter: ObservableObject {
    static let shared = SiteFeedsCenter()
    @Published private(set) var view: SiteFeedsView?
    @Published private(set) var running = false
    private var core: SiteFeeds?
    private var coreFor: URL?
    private weak var model: LibraryModel?
    private var timer: Timer?

    private static var tz: Int32 { Int32(TimeZone.current.secondsFromGMT() / 60) }
    private static var nowMs: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

    func start(_ model: LibraryModel) {
        self.model = model
        reload()
        if LibraryModel.uiTesting { return }   // UI tests: the fixture's posts, no runs
        Task { await runIfDue() }
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 10 * 60, repeats: true) { _ in
            Task { @MainActor in await SiteFeedsCenter.shared.runIfDue() }
        }
    }

    /// The core's handle on the open library (made again when another library opens).
    private func handle() -> SiteFeeds? {
        guard let model else { return nil }
        if core == nil || coreFor != model.libraryURL {
            let local = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("Margins/ForYou", isDirectory: true)
            try? FileManager.default.createDirectory(at: local, withIntermediateDirectories: true)
            CloudLibrary.startDownload(model.libraryURL.appendingPathComponent("site-feeds.json"))
            core = SiteFeeds(library: model.lib, libraryDir: model.libraryURL.path, localDir: local.path)
            coreFor = model.libraryURL
        }
        return core
    }

    func reload() {
        guard let h = handle() else { return }
        view = h.view(nowMs: Self.nowMs, tzMin: Self.tz)
    }

    /// At start and every ten minutes: the sites' latest posts when they are due (a phone leaves
    /// the first two hours to a computer).
    func runIfDue() async {
        guard let h = handle() else { return }
        #if os(iOS)
        let phone = true
        #else
        let phone = false
        #endif
        if h.isDue(nowMs: Self.nowMs, tzMin: Self.tz, phone: phone) { await run() } else { reload() }
    }

    /// Looks at every site now (seconds: one request to each).
    func run() async {
        guard let h = handle(), !running else { return }
        running = true
        let now = Self.nowMs
        _ = try? await Task.detached { try h.run(nowMs: now) }.value
        running = false
        reload()
    }

    // MARK: choosing sites

    /// The feed at a site's or a feed's address, to show before following it.
    func find(_ address: String) async -> Result<FeedPreview, Error> {
        guard let h = handle() else { return .failure(CoreError.Invalid(message: "No library is open.")) }
        do {
            return .success(try await Task.detached { try h.findFeed(address: address) }.value)
        } catch {
            return .failure(error)
        }
    }

    /// Follows the feed at this address; its latest posts are in the list at once. The problem to
    /// show, if any.
    func follow(_ address: String) async -> String? {
        guard let h = handle() else { return nil }
        let now = Self.nowMs
        do {
            _ = try await Task.detached { try h.followFeed(address: address, nowMs: now) }.value
        } catch {
            return error.readable
        }
        reload()
        return nil
    }

    func unfollow(_ id: String) {
        try? handle()?.unfollowFeed(id: id)
        reload()
    }

    // MARK: feedback

    func dismiss(_ item: SiteItemView) {
        try? handle()?.dismiss(key: item.key)
        reload()
    }

    /// A post (from here or its detail) was added to the library.
    func added(key: String, id: String) {
        guard view?.items.contains(where: { $0.key == key }) == true else { return }
        try? handle()?.added(key: key, id: id)
        reload()
    }

    func item(_ key: String) -> SiteItemView? { view?.items.first { $0.key == key } }
}

extension SiteItemView: Identifiable {
    public var id: String { "sf:" + key }

    /// A post with a DOI is a paper: as a search result, for its detail and for adding it.
    var isPaper: Bool { !doi.isEmpty }

    var hit: DiscoverHit {
        DiscoverHit(meta: PaperMeta(title: title, authors: authors, date: date, journal: site, volume: "", issue: "",
                                    pages: "", publisher: "", doi: doi, pmid: "", pmcid: "", arxiv: "", url: link,
                                    abstractText: summary, keywords: [], license: ""),
                    citedBy: 0, openAccess: false, inLibrary: inLibrary)
    }
}

extension FollowedSiteView: Identifiable {}

/// "From the sites you follow" in the New for You list.
struct SiteFeedsSection: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var center = SiteFeedsCenter.shared
    @Binding var selection: String?
    var openSettings: () -> Void = {}
    @State private var showAll = false

    var body: some View {
        if let v = center.view {
            if !v.on {
                Section { intro } header: { header(nil) }
            } else {
                Section {
                    if let p = v.problem {
                        VStack(alignment: .leading, spacing: 6) {
                            Label("Couldn’t get the sites’ posts", systemImage: "exclamationmark.triangle")
                                .font(.subheadline.weight(.semibold)).foregroundStyle(.orange)
                            Text(p).font(.callout).foregroundStyle(.secondary)
                            Button { Task { await center.run() } } label: { Label("Retry", systemImage: "arrow.clockwise") }
                                .buttonStyle(.bordered).tint(.luntaTeal)
                        }
                        .padding(.vertical, 4)
                    }
                    if v.items.isEmpty, v.problem == nil {
                        Text(center.running || v.lastRun == nil ? "Looking for the latest posts…" : "No new posts in the last week.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    ForEach(showAll ? v.items : Array(v.items.prefix(10))) { item in row(item) }
                    if v.items.count > 10 {
                        Button(showAll ? "Fewer" : "All \(v.items.count) Posts") { withAnimation { showAll.toggle() } }
                            .buttonStyle(.borderless).tint(.luntaTeal)
                    }
                } header: { header(v) }
            }
        }
    }

    private func header(_ v: SiteFeedsView?) -> some View {
        ForYouHeader(title: "From the sites you follow", systemImage: "dot.radiowaves.up.forward", subtitle: v?.subtitle) {
            if center.running { ProgressView().controlSize(.small) }
            else if v?.on == true {
                Button { Task { await center.run() } } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.borderless).help("Look for the latest posts now")
            }
        }
    }

    private var intro: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("News and blog posts from sites you choose, such as a lab’s blog or a journal’s news, fetched straight from each site.")
                .font(.callout).foregroundStyle(.secondary)
            Button(action: openSettings) { Label("Follow a Site…", systemImage: "plus") }
                .buttonStyle(.borderless).tint(.luntaTeal)
        }
        .padding(.vertical, 4)
    }

    // a post with a DOI is a paper: its detail, as for the journals; any other opens in the browser
    @ViewBuilder private func row(_ item: SiteItemView) -> some View {
        #if os(iOS)
        if item.isPaper {
            NavigationLink { DiscoverDetail(hit: item.hit) } label: { SiteItemRow(item: item) }
                .swipeActions { Button("Not for Me", systemImage: "hand.thumbsdown") { center.dismiss(item) }.tint(.gray) }
                .contextMenu { SiteItemMenu(item: item) }
        } else {
            SiteItemRow(item: item)
                .swipeActions { Button("Not for Me", systemImage: "hand.thumbsdown") { center.dismiss(item) }.tint(.gray) }
                .contextMenu { SiteItemMenu(item: item) }
        }
        #else
        if item.isPaper {
            SiteItemRow(item: item).tag(item.id)
                .contextMenu { SiteItemMenu(item: item) }
        } else {
            SiteItemRow(item: item)
                .contextMenu { SiteItemMenu(item: item) }
        }
        #endif
    }
}

/// A post's secondary click or long press: Open in Browser, Not for Me, Share.
struct SiteItemMenu: View {
    @ObservedObject private var center = SiteFeedsCenter.shared
    @Environment(\.openURL) private var openURL
    let item: SiteItemView

    var body: some View {
        if let url = URL(string: item.link) {
            Button("Open in Browser", systemImage: "safari") { openURL(url) }
        }
        Button("Not for Me", systemImage: "hand.thumbsdown") { center.dismiss(item) }
        if let url = URL(string: item.link) {
            Divider()
            ShareLink(item: url, subject: Text(item.title)) { Label("Share…", systemImage: "square.and.arrow.up") }
        }
    }
}

/// One post: title, who and where, when, its first lines, Add / Open / Not for Me.
struct SiteItemRow: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var center = SiteFeedsCenter.shared
    @Environment(\.openURL) private var openURL
    let item: SiteItemView
    @State private var adding = false
    @State private var addedID: String?
    @State private var problem: String?

    /// In the library already: by its DOI for a paper, else by its address.
    private var libraryID: String? {
        if let id = item.inLibrary ?? addedID { return id }
        if item.isPaper { return model.libraryID(of: item.hit) }
        return item.link.isEmpty ? nil : model.lib.findByUrl(url: item.link)?.id
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(item.title).font(.headline).lineLimit(3)
            if !item.byline.isEmpty { Text(item.byline).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
            if let p = item.published { Text(p).font(.caption).foregroundStyle(.secondary) }
            if !item.summary.isEmpty { Text(item.summary).font(.subheadline).lineLimit(3) }
            if let problem { Text(problem).font(.caption).foregroundStyle(.orange) }
            HStack(spacing: 4) {
                if let id = libraryID {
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
                if let url = URL(string: item.link) {
                    Button { openURL(url) } label: {
                        Image(systemName: "safari").foregroundStyle(Color.luntaTeal)
                            .frame(minWidth: 40, minHeight: 32).contentShape(Rectangle())
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Open in Browser")
                    .help("Open the post in your browser")
                }
                Spacer(minLength: 8)
                Button { center.dismiss(item) } label: {
                    Image(systemName: "hand.thumbsdown").foregroundStyle(.secondary)
                        .frame(minWidth: 40, minHeight: 32).contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Not for Me")
                .help("Not for me: hides it")
            }
        }
        .padding(.vertical, 6)
    }

    /// A paper by its DOI, as for the journals; any other post as a web page, with its reading view.
    private func add() {
        adding = true
        problem = nil
        Task {
            if item.isPaper {
                if let id = await model.addDiscovered(item.hit) { addedID = id; center.added(key: item.key, id: id) }
            } else {
                switch await model.addWebPage(item.link) {
                case .success(let id): addedID = id; center.added(key: item.key, id: id)
                case .failure(let e): problem = e.readable
                }
            }
            adding = false
        }
    }
}

/// The settings: find a site's feed by its address, follow it, and the sites you follow.
struct SiteFeedsSettings: View {
    @ObservedObject private var center = SiteFeedsCenter.shared
    @State private var address = ""
    @State private var finding = false
    @State private var following = false
    @State private var found: FeedPreview?
    @State private var problem: String?

    var body: some View {
        Section {
            HStack {
                TextField("Site or feed address", text: $address)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .keyboardType(.URL)
                    #endif
                    .onSubmit(find)
                if finding {
                    ProgressView().controlSize(.small)
                } else {
                    Button("Find", action: find)
                        .buttonStyle(.borderless).tint(.luntaTeal)
                        .disabled(address.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            if let f = found {
                VStack(alignment: .leading, spacing: 4) {
                    Text(f.title.isEmpty ? f.feedUrl : f.title).font(.headline)
                    Text(URL(string: f.siteUrl)?.host ?? f.feedUrl).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    if !f.latest.isEmpty {
                        Text("Latest: \(f.latest)").font(.callout).foregroundStyle(.secondary).lineLimit(2)
                    }
                    if f.followed {
                        Text("Already following.").font(.callout).foregroundStyle(.secondary)
                    } else {
                        HStack {
                            Button { follow(f) } label: {
                                if following { ProgressView().controlSize(.small) } else { Text("Follow") }
                            }
                            .buttonStyle(.borderedProminent).tint(.luntaTealFill).disabled(following)
                            Button("Cancel") { found = nil }.buttonStyle(.borderless).tint(.luntaTeal)
                        }
                    }
                }
                .padding(.vertical, 2)
            }
            if let problem { Text(problem).font(.caption).foregroundStyle(.orange) }
            ForEach(center.view?.sites ?? []) { s in
                HStack {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(s.title.isEmpty ? s.host : s.title)
                        Text(s.host).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Unfollow") { center.unfollow(s.id) }.buttonStyle(.borderless).tint(.luntaTeal)
                }
                .swipeActions { Button("Unfollow", role: .destructive) { center.unfollow(s.id) } }
                .contextMenu { Button("Unfollow", role: .destructive) { center.unfollow(s.id) } }
            }
        } header: { Text("Sites you follow") } footer: {
            Text("Posts come straight from each site; Lunta asks no other service.")
        }
        .onAppear { center.reload() }
    }

    private func find() {
        let a = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !a.isEmpty, !finding else { return }
        finding = true
        problem = nil
        found = nil
        Task {
            switch await center.find(a) {
            case .success(let f): found = f
            case .failure(let e): problem = e.readable
            }
            finding = false
        }
    }

    private func follow(_ f: FeedPreview) {
        guard !following else { return }
        following = true
        problem = nil
        Task {
            problem = await center.follow(f.feedUrl)
            following = false
            if problem == nil { found = nil; address = "" }
        }
    }
}
