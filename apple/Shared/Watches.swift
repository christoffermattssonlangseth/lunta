import SwiftUI
import NaturalLanguage
import UserNotifications
import LuntaCore

// New for You: a daily, ranked feed of new papers for your research.
//
//  1. You describe your interests in a paragraph (Lunta can draft it from your library).
//  2. A wide net: OpenAlex searches written from that paragraph, papers citing recent papers in
//     your library, new work by authors you follow, and the last days of bioRxiv and medRxiv.
//  3. Ranking on the device: sentence embeddings score each candidate against your paragraph,
//     your library, and what you added or turned down before.
//  4. The language model reads the best ~20 abstracts, keeps the ones that really fit and says why.
//
// With your ORCID iD (optional; looked up on OpenAlex, no sign-in) Lunta also knows your own
// papers: papers citing them always show up, they count with your library in the ranking, the
// paragraph can be drafted from them, and they are never offered as new.
//
// Shared state lives in the library folder, so it syncs: watches.json (authors / papers / topics
// you follow) and foryou.json (the paragraph, the feed, and your feedback). Whichever device runs
// first each day makes the feed; usually the Mac.

struct Watch: Codable, Identifiable, Hashable {
    enum Kind: String, Codable, CaseIterable { case topic, author, citing, journal }
    var id = UUID().uuidString
    var kind: Kind
    var value: String          // words, an author's name, a DOI, or a journal's name
    var label: String          // shown in the app
    var created = Date()
    var lastChecked: Date?
    var seen: [String] = []    // (older versions) keys already shown

    var icon: String {
        switch kind {
        case .topic: return "text.magnifyingglass"
        case .author: return "person"
        case .citing: return "quote.bubble"
        case .journal: return "newspaper"
        }
    }

    var coreKind: WatchKind {
        switch kind {
        case .topic: return .topic
        case .author: return .author
        case .citing: return .citing
        case .journal: return .journal
        }
    }

    var describe: String {
        switch kind {
        case .topic: return "Papers on “\(label)”"
        case .author: return "Papers by \(label)"
        case .citing: return "Papers citing “\(label)”"
        case .journal: return "New in \(label)"
        }
    }
}

/// A paper in the feed, as stored in foryou.json.
struct FeedRecord: Codable, Hashable {
    var key: String
    var title: String
    var authors: [String]
    var date: String
    var journal: String
    var doi: String
    var url: String
    var abstract: String
    var openAccess: Bool
    var citedBy: Int
    var reason: String
    var source: String
    var score: Double
    var found: Date
    var inLibrary: String?
    var boosted: Bool?              // thumbs up: more like this
    var summary: String?            // one sentence: what the paper does and finds

    init(_ h: DiscoverHit, reason: String, score: Double, source: String) {
        key = LibraryModel.hitKey(h)
        title = h.meta.title; authors = h.meta.authors; date = h.meta.date; journal = h.meta.journal
        doi = h.meta.doi; url = h.meta.url; abstract = String(h.meta.abstractText.prefix(3000))
        openAccess = h.openAccess; citedBy = Int(h.citedBy)
        self.reason = reason; self.source = source; self.score = score
        found = Date(); inLibrary = h.inLibrary
    }

    /// The journal, a preprint server by its own name ("bioRxiv", in feeds kept from before the core
    /// dropped OpenAlex's "(Cold Spring Harbor Laboratory)").
    var venue: String { preprintServerName(name: journal) }

    var hit: DiscoverHit {
        DiscoverHit(meta: PaperMeta(title: title, authors: authors, date: date, journal: venue, volume: "", issue: "",
                                    pages: "", publisher: "", doi: doi, pmid: "", pmcid: "", arxiv: "", url: url,
                                    abstractText: abstract, keywords: [], license: ""),
                    citedBy: UInt32(max(0, citedBy)), openAccess: openAccess, inLibrary: inLibrary)
    }
}

/// A short piece of a paper you added or turned down (to rank similar papers up or down).
struct FeedbackSnip: Codable, Hashable {
    var key: String
    var text: String
}

/// One of your own papers (from your ORCID iD), kept short.
struct OwnPaper: Codable, Hashable, Sendable {
    var title: String
    var authors: [String]
    var date: String
    var journal: String
    var doi: String
    var abstract: String
    var citedBy: Int

    init(_ h: DiscoverHit) {
        title = h.meta.title; authors = Array(h.meta.authors.prefix(12)); date = h.meta.date; journal = h.meta.journal
        doi = h.meta.doi; abstract = String(h.meta.abstractText.prefix(700)); citedBy = Int(h.citedBy)
    }

    var key: String { doi.isEmpty ? LibraryModel.titleKey(title) : LibraryModel.doiKey(doi) }
    var meta: PaperMeta {
        PaperMeta(title: title, authors: authors, date: date, journal: journal, volume: "", issue: "", pages: "", publisher: "",
                  doi: doi, pmid: "", pmcid: "", arxiv: "", url: "", abstractText: abstract, keywords: [], license: "")
    }
}

/// Someone you publish with (from your ORCID iD).
struct CoauthorRecord: Codable, Hashable {
    var name: String
    var author: String          // OpenAlex author id ("A…")
    var orcid: String           // "" when OpenAlex has none
    var shared: Int
    /// What an author watch follows: the ORCID iD, else the OpenAlex id (exact, unlike a name).
    var watchValue: String { orcid.isEmpty ? author : orcid }
}

/// You, by your ORCID iD (found on OpenAlex).
struct OrcidLink: Codable, Hashable {
    var orcid: String
    var name: String
    var author: String          // OpenAlex author id
    var works: Int
    var papers: [OwnPaper]      // the latest, then the most cited
    var coauthors: [CoauthorRecord]
    var updated: Date

    init(_ p: OrcidProfile) {
        orcid = p.orcid; name = p.name; author = p.openalexId; works = Int(p.worksCount)
        var list = p.works.map(OwnPaper.init)
        for h in p.mostCited where !list.contains(where: { $0.key == OwnPaper(h).key }) { list.append(OwnPaper(h)) }
        papers = list
        coauthors = p.coauthors.map { CoauthorRecord(name: $0.name, author: $0.openalexId, orcid: $0.orcid, shared: Int($0.shared)) }
        updated = Date()
    }

    /// The papers to watch for citations: the most cited and the latest (with DOIs), up to `n`.
    func citable(_ n: Int = 15) -> [OwnPaper] {
        let withDOI = papers.filter { !$0.doi.isEmpty }
        var out = Array(withDOI.sorted { $0.citedBy > $1.citedBy }.prefix(n / 2))
        for p in withDOI where out.count < n && !out.contains(where: { $0.key == p.key }) { out.append(p) }
        return out
    }

    /// Whether you are one of these authors (by name, as OpenAlex writes it).
    func isMine(_ authors: [String]) -> Bool {
        let me = Self.plain(name)
        return !me.isEmpty && authors.contains { Self.plain($0) == me }
    }

    static func plain(_ s: String) -> String {
        s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil).filter(\.isLetter)
    }
}

struct ForYouState: Codable {
    var interests = ""
    var queries: [String] = []
    var keywords: [String] = []
    var queriesFor = ""            // the paragraph the queries were written for
    var perDay = 8
    var items: [FeedRecord] = []
    var shown: [String] = []       // keys already offered (never offered twice)
    var liked: [FeedbackSnip] = []
    var disliked: [FeedbackSnip] = []
    var boosted: [FeedbackSnip] = []   // thumbs up: counts more than an add
    var lastRun: Date?
    var digest = ""                // a few sentences on the latest papers
    var digestFor: String?         // the feed (its paper keys) the digest describes
    var morning = 7 * 60           // minutes after midnight: when the day's papers are picked
    var preprints = Preprints.any
    var orcid: OrcidLink?          // you, by your ORCID iD (optional)
    var openalexKey: String?       // your OpenAlex API key (optional): Lunta's own daily allowance on OpenAlex

    /// How many of the day's papers may be preprints (bioRxiv, medRxiv, arXiv, …).
    enum Preprints: String, Codable, CaseIterable {
        case any, few, none
        var label: String {
            switch self {
            case .any: return "Journals and preprints"
            case .few: return "Mostly journals"
            case .none: return "Journals only"
            }
        }
        func cap(_ perDay: Int) -> Int {
            switch self {
            case .any: return perDay
            case .few: return max(1, perDay / 4)
            case .none: return 0
            }
        }
    }

    init() {}
    init(from d: Decoder) throws {
        let c = try d.container(keyedBy: CodingKeys.self)
        interests = try c.decodeIfPresent(String.self, forKey: .interests) ?? ""
        queries = try c.decodeIfPresent([String].self, forKey: .queries) ?? []
        keywords = try c.decodeIfPresent([String].self, forKey: .keywords) ?? []
        queriesFor = try c.decodeIfPresent(String.self, forKey: .queriesFor) ?? ""
        perDay = try c.decodeIfPresent(Int.self, forKey: .perDay) ?? 8
        items = try c.decodeIfPresent([FeedRecord].self, forKey: .items) ?? []
        shown = try c.decodeIfPresent([String].self, forKey: .shown) ?? []
        liked = try c.decodeIfPresent([FeedbackSnip].self, forKey: .liked) ?? []
        disliked = try c.decodeIfPresent([FeedbackSnip].self, forKey: .disliked) ?? []
        boosted = try c.decodeIfPresent([FeedbackSnip].self, forKey: .boosted) ?? []
        lastRun = try c.decodeIfPresent(Date.self, forKey: .lastRun)
        digest = try c.decodeIfPresent(String.self, forKey: .digest) ?? ""
        digestFor = try? c.decodeIfPresent(String.self, forKey: .digestFor)
        morning = (try? c.decodeIfPresent(Int.self, forKey: .morning)) ?? 7 * 60
        preprints = (try? c.decodeIfPresent(Preprints.self, forKey: .preprints)) ?? .any
        orcid = (try? c.decodeIfPresent(OrcidLink.self, forKey: .orcid)) ?? nil
        openalexKey = try? c.decodeIfPresent(String.self, forKey: .openalexKey)
    }

    /// The latest time the day's papers were due (this morning, or yesterday's before then).
    func lastMorning(before now: Date = Date()) -> Date {
        let cal = Calendar.current
        let today = cal.date(bySettingHour: morning / 60, minute: morning % 60, second: 0, of: now) ?? now
        return today <= now ? today : cal.date(byAdding: .day, value: -1, to: today) ?? today
    }

    func nextMorning(after now: Date = Date()) -> Date {
        Calendar.current.date(byAdding: .day, value: 1, to: lastMorning(before: now)) ?? now
    }
}

/// A paper in the feed, ready for the views.
struct WatchFind: Identifiable {
    var record: FeedRecord
    var hit: DiscoverHit
    var id: String { record.key }
    init(_ r: FeedRecord) { record = r; hit = r.hit }
}

@MainActor
final class WatchCenter: ObservableObject {
    static let shared = WatchCenter()
    @Published var watches: [Watch] = []
    @Published private(set) var state = ForYouState()
    @Published var finds: [WatchFind] = []
    @Published var checking = false
    @Published var stage: String? { didSet { if folderOverride != nil, let stage { NSLog("FORYOU %@", stage) } } }
    @Published var lastOpened: Date = (UserDefaults.standard.object(forKey: "forYouOpened") as? Date) ?? .distantPast
    weak var model: LibraryModel?
    private var timer: Timer?
    private var summaryTimer: Timer?
    private var libraryVectors: [String: [Double]] = [:]
    private var ownVectors: [String: [Double]] = [:]     // your own papers (ORCID), by key

    /// What went wrong in this device's latest run: nothing could be fetched (`failed`, no feed was
    /// made and the run is still due), or some sources failed. Not synced: another device may well
    /// reach them.
    struct RunProblem: Equatable {
        var text: String
        var failed: Bool
        var at: Date
        /// OpenAlex's daily allowance was used up: said quietly, no Retry (it can't help before it
        /// renews at midnight UTC); the run is tried again by itself after that (`retryAt`)
        var allowance = false
    }
    /// When the run is tried again by itself: five minutes after OpenAlex's allowance renews
    /// (midnight UTC), the papers it then finds added to the day's (core: run::retry_after_reset).
    private(set) var retryAt: Date? {
        get { UserDefaults.standard.object(forKey: "forYouRetryAt") as? Date }
        set { UserDefaults.standard.set(newValue, forKey: "forYouRetryAt") }
    }
    static func retryAfterReset(_ now: Date = Date()) -> Date {
        let day = (now.timeIntervalSince1970 / 86400).rounded(.down)
        return Date(timeIntervalSince1970: (day + 1) * 86400 + 5 * 60)
    }
    @Published private(set) var problem: RunProblem?
    /// The problem to show with the feed, unless a run since (here or on another device) made it.
    var shownProblem: RunProblem? {
        guard let problem, problem.at >= (state.lastRun ?? .distantPast) else { return nil }
        return problem
    }
    private var appliedKey: String?

    /// Testing: keep the files somewhere else than the library.
    var folderOverride: URL?
    /// What the last run did (for the test report).
    private(set) var lastStats = ""
    private var folder: URL? { folderOverride ?? model?.libraryURL }
    private var watchesURL: URL? { folder?.appendingPathComponent("watches.json") }
    private var stateURL: URL? { folder?.appendingPathComponent("foryou.json") }

    /// Testing: sets the paragraph without starting a run.
    func setInterestsQuietly(_ text: String) { change { $0.interests = text } }

    func start(_ model: LibraryModel) {
        self.model = model
        load()
        HighlightsCenter.shared.start(model)
        SiteFeedsCenter.shared.start(model)
        AcrossCenter.shared.start(model)
        FromLibraryCenter.shared.start(model)
        #if DEBUG
        // UI tests: the fixture's feeds as they are (no runs, timers or notification prompt)
        if LibraryModel.uiTesting {
            if let i = ProcessInfo.processInfo.arguments.firstIndex(of: "-uiTestForYouProblem"), i + 1 < ProcessInfo.processInfo.arguments.count {
                problem = RunProblem(text: ProcessInfo.processInfo.arguments[i + 1], failed: true, at: Date())
            }
            // OpenAlex's allowance used up, with the fixture's papers (or none: an empty fixture)
            if ProcessInfo.processInfo.arguments.contains("-uiTestForYouAllowance") {
                problem = RunProblem(text: "OpenAlex's free daily allowance for your network is used up (it renews at midnight UTC).",
                                     failed: finds.isEmpty, at: Date(), allowance: true)
            }
            return
        }
        #endif
        // the morning notification (asked once; a no-op after the first answer)
        if !state.interests.isEmpty || !watches.isEmpty { requestNotifications() }
        Task { await runIfDue() }
        timer?.invalidate()
        // checked often (it only reads two small files) so the papers are there soon after the morning time
        timer = Timer.scheduledTimer(withTimeInterval: 10 * 60, repeats: true) { _ in
            Task { @MainActor in await WatchCenter.shared.runIfDue() }
        }
        #if os(macOS)
        // the Mac writes the summaries: it picks up papers turned down or added on the phone
        summaryTimer?.invalidate()
        summaryTimer = Timer.scheduledTimer(withTimeInterval: 10 * 60, repeats: true) { _ in
            Task { @MainActor in
                WatchCenter.shared.load()
                WatchCenter.shared.summarizeSoon()
            }
        }
        #endif
    }

    // MARK: files

    func load() {
        if let url = watchesURL {
            CloudLibrary.startDownload(url)
            if let d = try? Data(contentsOf: url), let list = try? JSONDecoder.iso.decode([Watch].self, from: d), list != watches {
                watches = list
            }
        }
        if let url = stateURL {
            CloudLibrary.startDownload(url)
            if let d = try? Data(contentsOf: url), let s = try? JSONDecoder.iso.decode(ForYouState.self, from: d) {
                state = s
                rebuild()
            }
            // every request to OpenAlex (New for You and the rest of the app) carries your key
            let key = state.openalexKey ?? ""
            if appliedKey != key { appliedKey = key; LuntaCore.setOpenalexKey(key: key) }
        }
    }

    private func saveWatches() {
        guard let url = watchesURL, let d = try? JSONEncoder.iso.encode(watches) else { return }
        try? d.write(to: url, options: .atomic)
    }

    private func saveState() {
        guard let url = stateURL, let d = try? JSONEncoder.iso.encode(state) else { return }
        try? d.write(to: url, options: .atomic)
    }

    /// Re-reads the file, changes the state and writes it back (another device may have written since).
    private func change(_ f: (inout ForYouState) -> Void) {
        load()
        f(&state)
        saveState()
        rebuild()
    }

    private func rebuild() {
        finds = state.items.map(WatchFind.init)
    }

    // MARK: settings

    var interests: String { state.interests }
    var perDay: Int { state.perDay }

    /// Your OpenAlex API key ("" for none), kept with New for You's settings so every device has it.
    func setOpenalexKey(_ key: String) {
        let k = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard k != (state.openalexKey ?? "") else { return }
        change { $0.openalexKey = k.isEmpty ? nil : k }
        appliedKey = k
        LuntaCore.setOpenalexKey(key: k)
        // the day's run failed for want of an allowance: try again with the key (when the settings close)
        if !k.isEmpty, shownProblem?.failed == true { pendingRun = true }
    }

    func setInterests(_ text: String, perDay: Int, morning: Int, preprints: ForYouState.Preprints) {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let changed = t != state.interests
        change { $0.interests = t; $0.perDay = perDay; $0.morning = morning; $0.preprints = preprints }
        requestNotifications()
        if changed, !t.isEmpty { Task { await run() } }
    }

    func add(_ w: Watch) {
        load()
        guard !watches.contains(where: { $0.kind == w.kind && $0.value.caseInsensitiveCompare(w.value) == .orderedSame }) else { return }
        watches.append(w)
        saveWatches()
        requestNotifications()
        Task { await run() }
    }

    func remove(_ id: String) {
        load()
        watches.removeAll { $0.id == id }
        saveWatches()
    }

    /// Whether you already follow this person (by ORCID iD, OpenAlex id or name).
    func follows(_ c: CoauthorRecord) -> Bool {
        watches.contains { w in
            w.kind == .author && [c.orcid, c.author, c.name].contains { !$0.isEmpty && w.value.caseInsensitiveCompare($0) == .orderedSame }
        }
    }

    func follow(_ c: CoauthorRecord) {
        guard !follows(c) else { return }
        add(Watch(kind: .author, value: c.watchValue, label: c.name))
    }

    // MARK: your ORCID iD

    /// A run after the settings close (your ORCID iD was connected or changed there).
    private var pendingRun = false

    /// Looks you up on OpenAlex by your ORCID iD and remembers it (synced). Returns a problem to show, or nil.
    func connectOrcid(_ input: String) async -> String? {
        let orcid = normalizeOrcid(input: input)
        guard !orcid.isEmpty else { return "That isn’t an ORCID iD. It looks like 0000-0002-1825-0097." }
        guard let lib = model?.lib else { return nil }
        do {
            let p = try await Task.detached { try lib.orcidProfile(orcid: orcid) }.value
            change { $0.orcid = OrcidLink(p) }
            pendingRun = true
            return nil
        } catch {
            return error.readable
        }
    }

    func disconnectOrcid() {
        change { $0.orcid = nil }
        ownVectors = [:]
    }

    /// Starts a run if something changed in the settings that needs one.
    func runIfPending() {
        guard pendingRun else { return }
        pendingRun = false
        Task { await run() }
    }

    /// Your papers as OpenAlex has them today (once a day, in the run; kept as they were on failure).
    private func refreshOrcid() async {
        // once a week (three OpenAlex requests; a new paper of yours shows within the week)
        guard let link = state.orcid, link.updated < Date().addingTimeInterval(-(7 * 24 - 4) * 3600), let lib = model?.lib else { return }
        let orcid = link.orcid
        guard let p = try? await Task.detached(operation: { try lib.orcidProfile(orcid: orcid) }).value else { return }
        change { if $0.orcid?.orcid == orcid { $0.orcid = OrcidLink(p) } }
    }

    @Published private(set) var addingMine: (done: Int, total: Int)?
    @Published var addedMine: String?
    private var addMineTask: Task<Void, Never>?

    /// "Add My Papers to Lunta": your papers (with DOIs) not yet in the library, a few at a time,
    /// all of them in the collection My Papers.
    func addMyPapers() {
        guard let model, let link = state.orcid, addMineTask == nil else { return }
        addedMine = nil
        addMineTask = Task { [weak self] in
            await self?.addMine(model, link)
            self?.addMineTask = nil
            self?.addingMine = nil
        }
    }

    func cancelAddMine() { addMineTask?.cancel() }

    private func addMine(_ model: LibraryModel, _ link: OrcidLink) async {
        let lib = model.lib
        var ids: [String] = []
        var todo: [OwnPaper] = []
        var seen = Set<String>()
        for p in link.papers where !p.doi.isEmpty && seen.insert(p.key).inserted {
            if let e = lib.findByDoi(doi: p.doi) { ids.append(e.id) } else { todo.append(p) }
        }
        addingMine = (0, todo.count)
        var done = 0, added = 0
        await withTaskGroup(of: String?.self) { group in
            var it = todo.makeIterator()
            for _ in 0..<3 { if let p = it.next() { group.addTask { await model.add(p.doi, known: p.meta) } } }
            for await id in group {
                done += 1
                if let id { ids.append(id); added += 1 }
                addingMine = (done, todo.count)
                if !Task.isCancelled, let p = it.next() { group.addTask { await model.add(p.doi, known: p.meta) } }
            }
        }
        let name = "My Papers"
        let folder = lib.collections().first { $0.name == name && $0.parent == nil }?.id
            ?? (try? lib.createCollection(name: name, parent: nil))?.id
        if let folder { for id in ids { try? lib.setMembership(collection: folder, paper: id, present: true) } }
        model.reload()
        let cancelled = Task.isCancelled
        addedMine = (added == 0 && todo.isEmpty ? "Your papers were already in Lunta" : "Added \(added) paper\(added == 1 ? "" : "s")")
            + (cancelled ? " before you stopped" : "") + "; \(ids.count) in \(name)."
    }

    // MARK: feedback

    /// "Not for me": removes it here and on the other devices, and ranks similar papers lower.
    func dismiss(_ f: WatchFind) {
        change { s in
            s.items.removeAll { $0.key == f.id }
            s.disliked.append(FeedbackSnip(key: f.id, text: Self.snip(f.record.title, f.record.abstract)))
            s.disliked = Array(s.disliked.suffix(150))
        }
    }

    /// Thumbs up ("more like this"): ranks similar papers higher and shows the model what you want.
    /// Tapping again takes it back.
    func boost(_ f: WatchFind) {
        change { s in
            guard let i = s.items.firstIndex(where: { $0.key == f.id }) else { return }
            let on = !(s.items[i].boosted ?? false)
            s.items[i].boosted = on
            s.boosted.removeAll { $0.key == f.id }
            if on {
                s.boosted.append(FeedbackSnip(key: f.id, text: Self.snip(f.record.title, f.record.abstract)))
                s.boosted = Array(s.boosted.suffix(100))
            }
        }
    }

    /// Called when a paper from the feed was added to the library: remembered as a paper you wanted.
    func added(key: String, id: String) {
        guard let r = state.items.first(where: { $0.key == key }) else { return }
        change { s in
            if let i = s.items.firstIndex(where: { $0.key == key }) { s.items[i].inLibrary = id }
            if !s.liked.contains(where: { $0.key == key }) {
                s.liked.append(FeedbackSnip(key: key, text: Self.snip(r.title, r.abstract)))
                s.liked = Array(s.liked.suffix(150))
            }
        }
    }

    func markOpened() {
        lastOpened = Date()
        UserDefaults.standard.set(lastOpened, forKey: "forYouOpened")
    }

    var newCount: Int {
        state.items.filter { $0.inLibrary == nil && $0.found > lastOpened }.count
    }

    /// A paper's publication date ("2026-11-06"); nil when only the month or year is known.
    nonisolated static func publishedDate(_ s: String) -> Date? {
        guard s.count >= 10 else { return nil }
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd"
        f.locale = Locale(identifier: "en_US_POSIX")
        return f.date(from: String(s.prefix(10)))
    }

    /// "Published 6 Nov (7 days ago)", or the date as given when it isn't a full one.
    nonisolated static func publishedLabel(_ s: String) -> String? {
        guard let d = publishedDate(s) else { return s.isEmpty ? nil : "Published \(s)" }
        let days = Calendar.current.dateComponents([.day], from: Calendar.current.startOfDay(for: d),
                                                   to: Calendar.current.startOfDay(for: Date())).day ?? 0
        let ago = days <= 0 ? "today" : days == 1 ? "yesterday" : "\(days) days ago"
        return "Published \(d.formatted(.dateTime.day().month(.abbreviated))) (\(ago))"
    }

    nonisolated static func snip(_ title: String, _ abstract: String) -> String {
        title + ". " + String(abstract.prefix(400))
    }

    // MARK: making the feed

    func runIfDue() async {
        load()
        guard !state.interests.isEmpty || !watches.isEmpty || state.orcid != nil else { return }
        // OpenAlex's allowance was used up: not asked again before it renews (each run would only be
        // refused), and then once more, for what was missed
        if let r = retryAt {
            if Date() >= r { await run() }
            return
        }
        // every morning at the chosen time (or as soon as Lunta runs after it). The Mac usually makes
        // the day's feed; the iPhone steps in when no Mac has two hours after the morning time.
        let morning = state.lastMorning()
        guard (state.lastRun ?? .distantPast) < morning else { return }
        #if os(iOS)
        if state.lastRun != nil, Date() < morning.addingTimeInterval(2 * 3600) { return }
        #endif
        await run()
    }

    /// Finds, ranks and screens new papers, and puts the best at the top of the feed.
    func run() async {
        guard let model, !checking else { return }
        load()
        let interests = state.interests
        guard !interests.isEmpty || !watches.isEmpty || state.orcid != nil else { return }
        checking = true
        defer { checking = false; stage = nil }
        await refreshOrcid()
        let me = state.orcid
        let lib = model.lib
        let fmt = DateFormatter()
        fmt.dateFormat = "yyyy-MM-dd"
        fmt.timeZone = TimeZone(identifier: "UTC")
        let first = state.lastRun == nil
        let since = fmt.string(from: Date().addingTimeInterval((first ? -30 : -9) * 86400))

        // 1. searches written from the paragraph
        if !interests.isEmpty, state.queriesFor != interests || state.queries.isEmpty {
            stage = "Reading your interests…"
            let (q, k) = await Self.searches(for: interests)
            change { $0.queries = q; $0.keywords = k; $0.queriesFor = interests }
        }

        // 2. the wide net
        stage = "Looking for new papers…"
        struct Job: Sendable {
            let kind: WatchKind; let value: String; let source: String; let explicit: Bool; let limit: UInt32
            var notBy: String? = nil    // citing your paper: leave out your own (OpenAlex author id)
        }
        var jobs: [Job] = []
        for q in state.queries { jobs.append(Job(kind: .topic, value: q, source: "search “\(q)”", explicit: false, limit: 40)) }
        for w in watches {
            switch w.kind {
            case .topic: jobs.append(Job(kind: .topic, value: w.value, source: "your topic “\(w.label)”", explicit: false, limit: 25))
            case .author: jobs.append(Job(kind: .author, value: w.value, source: "New paper by \(w.label), whom you follow.", explicit: true, limit: 15))
            // (your own papers are left out anyway: asked in one request with those citing yours)
            case .citing: jobs.append(Job(kind: .citing, value: w.value, source: "Cites “\(w.label)”, which you watch.", explicit: true, limit: 15, notBy: me?.author))
            case .journal: jobs.append(Job(kind: .journal, value: w.value, source: Self.journalSource(w.label), explicit: false, limit: 30))
            }
        }
        // papers citing your own (as if you followed them), without your own citing them
        if let me {
            for p in me.citable() {
                jobs.append(Job(kind: .citing, value: p.doi, source: Self.citesYourPaper(p.title), explicit: true, limit: 10, notBy: me.author))
            }
        }
        let ownKeys = Set(me?.papers.map(\.key) ?? [])
        let every = lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
        for p in every.filter({ !$0.meta.doi.isEmpty && !ownKeys.contains(LibraryModel.doiKey($0.meta.doi)) }).prefix(8) {
            jobs.append(Job(kind: .citing, value: p.meta.doi, source: "Cites “\(p.meta.title.prefix(80))” in your library.", explicit: false, limit: 10, notBy: me?.author))
        }
        let keywords = state.keywords
        var pool: [(hit: DiscoverHit, source: String, explicit: Bool)] = []
        // a source that can't be reached is said, not taken for a day without new papers
        var openAlexErrors: [String] = []
        var otherErrors: [String] = []
        // OpenAlex in a few requests (the core's gather: searches together, one list each for
        // authors, journals and papers cited; nothing more asked once it refuses), bioRxiv and
        // medRxiv at the same time
        let asked = jobs.map { GatherJob(kind: $0.kind, value: $0.value, limit: $0.limit, notBy: $0.notBy ?? "") }
        async let gathered = Task.detached(priority: .utility) { lib.foryouGather(jobs: asked, since: since) }.value
        if !keywords.isEmpty, state.preprints != .none {
            let from = fmt.string(from: Date().addingTimeInterval((first ? -4 : -2) * 86400))
            let to = fmt.string(from: Date())
            await withTaskGroup(of: (hits: [(DiscoverHit, String, Bool)], error: String?).self) { group in
                for server in ["biorxiv", "medrxiv"] {
                    group.addTask {
                        let label = server == "biorxiv" ? "bioRxiv" : "medRxiv"
                        let (hits, error) = await Self.preprints(server, from: from, to: to, keywords: keywords)
                        return (hits.map { ($0, label, false) }, error.map { "Couldn't reach \(label): \($0)" })
                    }
                }
                for await r in group {
                    pool.append(contentsOf: r.hits.map { (hit: $0.0, source: $0.1, explicit: $0.2) })
                    if let e = r.error { otherErrors.append(e) }
                }
            }
        }
        let got = await gathered
        for (j, r) in zip(jobs, got.jobs) {
            if r.error.isEmpty { pool.append(contentsOf: r.hits.map { (hit: $0, source: j.source, explicit: j.explicit) }) }
            else { openAlexErrors.append(r.error) }
        }
        // jobs first, in the order asked, then the preprints (as before)
        pool = pool.filter { $0.source != "bioRxiv" && $0.source != "medRxiv" } + pool.filter { $0.source == "bioRxiv" || $0.source == "medRxiv" }
        let allowance = openAlexErrors.first { $0.contains("OpenAlex's free daily allowance") }
        retryAt = allowance == nil ? nil : Self.retryAfterReset()
        if !jobs.isEmpty, openAlexErrors.count == jobs.count {
            // nothing from OpenAlex: no feed today yet, and the feed says why (calmly when it is
            // only the allowance: the run is tried again after it renews)
            problem = RunProblem(text: allowance ?? openAlexErrors[0], failed: true, at: Date(), allowance: allowance != nil)
            lastStats = "OpenAlex failed for all \(jobs.count) jobs (\(got.requests) requests): \(openAlexErrors[0])"
            return
        }
        // OpenAlex's allowance used up: said quietly with the feed; a few requests of many not
        // answered (a search that timed out) is no problem to show: the feed is made from the rest,
        // and tomorrow's run looks back over these days too
        let manyFailed = openAlexErrors.count * 2 >= jobs.count
        let openAlexProblem = allowance ?? (manyFailed ? openAlexErrors.first.map { "\(openAlexErrors.count) of \(jobs.count) OpenAlex requests failed: \($0)" } : nil)
        let problems = (openAlexProblem.map { [$0] } ?? []) + otherErrors
        problem = problems.isEmpty ? nil : RunProblem(text: problems.joined(separator: " "), failed: false, at: Date(), allowance: allowance != nil)

        // 3. new to you: not in the library, never offered before, not your own
        let offered = Set(state.shown).union(state.items.map(\.key))
        var seenKeys = Set<String>()
        var candidates: [(hit: DiscoverHit, source: String, explicit: Bool)] = []
        // a paper found twice keeps its strongest reason (citing your paper, then other follows)
        pool = pool.filter { Self.citesYours($0.source) } + pool.filter { $0.explicit && !Self.citesYours($0.source) } + pool.filter { !$0.explicit }
        for c in pool {
            let key = LibraryModel.hitKey(c.hit)
            guard !key.isEmpty, c.hit.inLibrary == nil, !offered.contains(key), !seenKeys.contains(key),
                  c.hit.meta.title.count > 10 else { continue }
            if ownKeys.contains(key) || me?.isMine(c.hit.meta.authors) == true { continue }
            if !c.hit.meta.doi.isEmpty, lib.findByDoi(doi: c.hit.meta.doi) != nil { continue }
            // papers only: no data or code deposits, theses servers or book series, and an abstract to judge by
            let venue = c.hit.meta.journal.lowercased()
            if ["zenodo", "figshare", "dryad", "osf", "repository", "publikationsserver", "book series", "dissertation", "thesis"]
                .contains(where: venue.contains) { continue }
            if !c.explicit, c.hit.meta.abstractText.count < 300 { continue }
            seenKeys.insert(key)
            candidates.append(c)
        }
        guard !candidates.isEmpty else { change { $0.lastRun = Date() }; return }

        // 4. ranking on the device
        stage = "Ranking \(candidates.count) papers…"
        await refreshLibraryVectors(every, lib: lib)
        await refreshOwnVectors(me?.papers ?? [])
        // your own papers count like papers in your library
        let libVecs = Array(libraryVectors.values) + Array(ownVectors.values)
        let liked = state.liked.map(\.text), disliked = state.disliked.map(\.text), boosted = state.boosted.map(\.text)
        let texts = candidates.map { Self.snip($0.hit.meta.title, $0.hit.meta.abstractText) }
        let scores = await Task.detached(priority: .utility) {
            Self.score(texts, interests: interests, library: libVecs, liked: liked, disliked: disliked, boosted: boosted)
        }.value
        lastStats = "pool \(pool.count), new candidates \(candidates.count) (" +
            Dictionary(grouping: candidates, by: { $0.source.hasPrefix("search") ? "searches" : Self.citesYours($0.source) ? "citing your papers"
                                       : $0.source.hasPrefix("Cites") ? "citing library" : $0.source })
                .map { "\($0.key): \($0.value.count)" }.sorted().joined(separator: ", ") + ")"
        // newer first among papers about as close: up to +0.04 for one published today, none at 9 days
        // (closeness scores of the day's candidates differ by a few hundredths)
        let now = Date()
        func recency(_ h: DiscoverHit) -> Double {
            guard let d = Self.publishedDate(h.meta.date) else { return 0 }
            return 0.04 * max(0, 1 - now.timeIntervalSince(d) / (9 * 86400))
        }
        // closeness, a little more for a paper in a top journal or already cited (the core's impact
        // prior, core/src/foryou/impact.rs, so feeds made here and on the other apps rank alike)
        let ranked = zip(candidates, scores)
            .map { (c: $0.0, s: foryouWeigh(closeness: $0.1, journal: $0.0.hit.meta.journal, citedBy: $0.0.hit.citedBy) + ($0.0.explicit ? 0.15 : 0) + (Self.fromJournal($0.0.source) ? 0.06 : 0) + recency($0.0.hit)) }
            .sorted { $0.s > $1.s }

        // 5. the language model reads the best abstracts
        var picked: [FeedRecord] = []
        var turnedDown: [String] = []
        let explicit = ranked.filter(\.c.explicit)
        for e in (explicit.filter { Self.citesYours($0.c.source) } + explicit.filter { !Self.citesYours($0.c.source) }).prefix(12) {
            picked.append(FeedRecord(e.c.hit, reason: e.c.source, score: e.s, source: e.c.source))
        }
        // the best papers from journals you follow come first (and pass at a lower bar), then the rest
        let journalOpen = ranked.filter { !$0.c.explicit && Self.fromJournal($0.c.source) }.prefix(12)
        let open = Array(journalOpen) + ranked.filter { !$0.c.explicit && !Self.fromJournal($0.c.source) }.prefix(40 - journalOpen.count)
        let preprintCap = state.preprints.cap(state.perDay)
        var preprintsKept = 0
        var nearMisses: [(FeedRecord, Double)] = []      // scored 6: used on a quiet day
        let judge = interests.isEmpty ? nil : AskEngine(scope: .paper("__for-you__"))
        let examples = state.items.filter { $0.boosted == true }.map(\.title).suffix(8)
        var kept = 0
        for (i, r) in open.enumerated() where kept < state.perDay {
            let preprint = Self.isPreprint(r.c.hit, source: r.c.source)
            if preprint, preprintsKept >= preprintCap { continue }
            stage = "Reading abstracts (\(i + 1) of \(open.count))…"
            if let judge, judge.unavailableReason == nil {
                guard let verdict = await Self.screen(r.c.hit, interests: interests, liked: Array(examples), with: judge) else { continue }
                if verdict.score >= (Self.fromJournal(r.c.source) ? 5 : 7) {
                    picked.append(FeedRecord(r.c.hit, reason: verdict.why, score: r.s, source: r.c.source)); kept += 1
                    if preprint { preprintsKept += 1 }
                } else {
                    if verdict.score >= 6 { nearMisses.append((FeedRecord(r.c.hit, reason: verdict.why, score: r.s, source: r.c.source), r.s)) }
                    turnedDown.append(LibraryModel.hitKey(r.c.hit))
                }
            } else {
                // no language model here: trust the ranking
                let why = r.c.source.hasPrefix("search") || r.c.source.hasPrefix("your topic") || r.c.source.hasSuffix("Rxiv")
                    ? "Close to your interests (from \(r.c.source))." : r.c.source
                picked.append(FeedRecord(r.c.hit, reason: why, score: r.s, source: r.c.source)); kept += 1
                if preprint { preprintsKept += 1 }
            }
        }

        // a quiet day: the best near misses, up to three papers in all
        for (rec, _) in nearMisses.sorted(by: { $0.1 > $1.1 })
            .filter({ !Self.isPreprint($0.0.hit, source: $0.0.source) || preprintsKept < preprintCap }).prefix(max(0, 3 - kept)) {
            picked.append(rec); turnedDown.removeAll { $0 == rec.key }
        }
        lastStats += "\nscreened \(open.count): kept \(kept), near misses \(nearMisses.count), turned down \(turnedDown.count)"
        // 6. the feed: the new picks on top, best first
        let fresh = picked.sorted { $0.score > $1.score }
        change { s in
            s.items = fresh + s.items.filter { old in !fresh.contains { $0.key == old.key } }
            s.items = Array(s.items.prefix(80))
            s.shown = Array((s.shown + fresh.map(\.key) + turnedDown).suffix(3000))
            s.lastRun = Date()
        }
        await summarize()
        if !fresh.isEmpty { notifyFeed() }
    }

    nonisolated static func citesYourPaper(_ title: String) -> String {
        let short = title.components(separatedBy: ": ").first.map { $0.count >= 12 ? $0 : title } ?? title
        return "Cites your paper “\(short.count > 70 ? String(short.prefix(68)) + "…" : short)”."
    }
    nonisolated static func citesYours(_ source: String) -> Bool { source.hasPrefix("Cites your paper “") }
    nonisolated static func journalSource(_ name: String) -> String { "New in \(name), a journal you follow." }
    nonisolated static func fromJournal(_ source: String) -> Bool { source.hasPrefix("New in ") && source.hasSuffix("a journal you follow.") }

    /// bioRxiv, medRxiv, arXiv and other preprint servers.
    nonisolated static func isPreprint(_ h: DiscoverHit, source: String) -> Bool {
        let venue = h.meta.journal.lowercased()
        return source.hasSuffix("Rxiv") || venue.contains("rxiv") || venue.contains("preprint")
            || venue.contains("research square") || venue.contains("ssrn") || venue.contains("qeios")
            || h.meta.doi.hasPrefix("10.1101/") || h.meta.doi.hasPrefix("10.64898/") || h.meta.doi.hasPrefix("10.48550/") || h.meta.doi.hasPrefix("10.21203/")
    }

    @Published var summarizing = false

    /// The start of the day of the latest run. Papers found that day are the feed; papers from
    /// earlier days go under "Earlier", so a paper is never presented as new two days running
    /// (also on a day whose run found nothing).
    var feedDay: Date? { state.lastRun.map { Calendar.current.startOfDay(for: $0) } }
    var latestFinds: [WatchFind] { guard let d = feedDay else { return finds }; return finds.filter { $0.record.found >= d } }
    var earlierFinds: [WatchFind] { guard let d = feedDay else { return [] }; return finds.filter { $0.record.found < d } }

    /// The papers the digest covers: the day's papers (best first, at most 15).
    var digestBatch: [FeedRecord] { Array(latestFinds.prefix(15).map(\.record)) }
    var digestKey: String { "v2|" + digestBatch.map(\.key).joined(separator: "|") }

    /// The link a digest uses for a paper in the feed.
    nonisolated static func feedLink(_ key: String) -> String {
        "foryou://paper?key=" + (key.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? key)
    }
    nonisolated static func feedKey(from url: URL) -> String? {
        guard url.scheme == "foryou" else { return nil }
        return URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "key" }?.value
    }

    /// Turns the model's "[short title](3)" references into links to the papers, and links the short
    /// names of papers it mentioned without a link (e.g. "HistoTx" for "HistoTx: Early fusion…").
    nonisolated static func linkDigest(_ text: String, batch: [FeedRecord]) -> String {
        var out = text
        // numbered citations, "cell-type inference [1](1)": a small ↗ link after the phrase (as a link
        // named "1" the number was later taken for a stray reference and removed, leaving the bare URL)
        out = out.replacingOccurrences(of: #"\s?\[(?:paper\s)?(\d{1,2})\]\((\d{1,2})\)"#, with: " [↗]($2)",
                                       options: [.regularExpression, .caseInsensitive])
        // [name](n) → [name](foryou://…)
        if let re = try? NSRegularExpression(pattern: #"\[([^\]]+)\]\((\d+)\)"#) {
            for m in re.matches(in: out, range: NSRange(out.startIndex..., in: out)).reversed() {
                guard let whole = Range(m.range, in: out), let nameR = Range(m.range(at: 1), in: out),
                      let numR = Range(m.range(at: 2), in: out), let n = Int(out[numR]) else { continue }
                let name = String(out[nameR])
                out.replaceSubrange(whole, with: n >= 1 && n <= batch.count ? "[\(name)](\(feedLink(batch[n - 1].key)))"
                                                : name == "↗" ? "" : name)
            }
        }
        // stray "(3)" or "[3]" references
        out = out.replacingOccurrences(of: #"\s?[\(\[](paper\s)?\d{1,2}[\)\]]"#, with: "", options: [.regularExpression, .caseInsensitive])
        // unlinked short names
        for r in batch where !out.contains(feedLink(r.key)) {
            let short = r.title.components(separatedBy: ":").first?.trimmingCharacters(in: .whitespaces) ?? ""
            guard r.title.contains(":"), short.count >= 3, short.count <= 30,
                  let range = out.range(of: short), !isInsideLink(out, range) else { continue }
            out.replaceSubrange(range, with: "[\(short)](\(feedLink(r.key)))")
        }
        return linkBracketed(repairDigest(out), batch: batch)
    }

    /// "[Title]" with no link after it (the model sometimes writes titles that way): a link to the
    /// paper when it names one in the batch, otherwise just the text without brackets.
    nonisolated static func linkBracketed(_ text: String, batch: [FeedRecord]) -> String {
        guard let re = try? NSRegularExpression(pattern: #"\[([^\[\]]+)\](?!\()"#) else { return text }
        var out = text
        func norm(_ s: String) -> String { s.lowercased().filter { $0.isLetter || $0.isNumber } }
        for m in re.matches(in: out, range: NSRange(out.startIndex..., in: out)).reversed() {
            guard let whole = Range(m.range, in: out), let nameR = Range(m.range(at: 1), in: out) else { continue }
            let name = String(out[nameR]), n = norm(name)
            let hit = n.count >= 3 ? batch.first { r in
                let t = norm(r.title)
                return t == n || t.hasPrefix(n) || norm(r.title.components(separatedBy: ":").first ?? "") == n
            } : nil
            out.replaceSubrange(whole, with: hit.map { "[\(name)](\(feedLink($0.key)))" } ?? name)
        }
        return out
    }

    /// The digest as plain text to send someone, followed by its papers with their links.
    nonisolated static func shareText(digest: String, papers: [FeedRecord]) -> String {
        // the papers' numbers in the list after it ("(1, 3)"), or none without a list
        var text = numberCites(linkBracketed(repairDigest(digest), batch: papers), papers: papers)
            .replacingOccurrences(of: #"\s?\[↗\]\([^)]*\)"#, with: "", options: .regularExpression)
            .replacingOccurrences(of: #"\[([^\]]+)\]\([^)]*\)"#, with: "$1", options: .regularExpression)
        let list = papers.enumerated().map { i, r in
            let link = !r.doi.isEmpty ? "https://doi.org/\(r.doi)" : r.url
            return "\(i + 1). \(r.title)" + (link.isEmpty ? "" : "\n   \(link)")
        }
        if !list.isEmpty { text += "\n\nPapers:\n" + list.joined(separator: "\n") }
        return "New for You (Lunta)\n\n" + text
    }

    /// The digest's ↗ links as the papers' numbers in the list below it, in brackets as the journals'
    /// digest cites (the core's number_cites): "organoids ( [↗](a))" → "organoids ([1](a))",
    /// "analysis [↗](c), [↗](d)" → "analysis ([3](c), [4](d))". `papers` is the list as shown (a
    /// paper's number is its place there); a link to a paper no longer in it goes.
    nonisolated static func numberCites(_ text: String, papers: [FeedRecord]) -> String {
        guard let re = try? NSRegularExpression(pattern: #"\[↗\]\((foryou://[^)\s]+)\)"#) else { return text }
        let ns = text as NSString
        let links = re.matches(in: text, range: NSRange(location: 0, length: ns.length))
        guard !links.isEmpty else { return text }
        // links with only spaces, commas, semicolons or "and" between them cite together
        func joins(_ s: String) -> Bool {
            s.split(whereSeparator: { $0.isWhitespace || $0 == "," || $0 == ";" }).allSatisfy { $0 == "and" || $0 == "&" }
        }
        func trimEnd(_ s: String) -> String { var s = s; while s.last?.isWhitespace == true { s.removeLast() }; return s }
        var out = "", last = 0, i = 0
        while i < links.count {
            var j = i
            while j + 1 < links.count,
                  joins(ns.substring(with: NSRange(location: NSMaxRange(links[j].range), length: links[j + 1].range.location - NSMaxRange(links[j].range)))) {
                j += 1
            }
            let start = links[i].range.location, end = NSMaxRange(links[j].range)
            var cites: [(n: Int, url: String)] = []
            for m in links[i...j] {
                let url = ns.substring(with: m.range(at: 1))
                guard let key = URL(string: url).flatMap(feedKey(from:)), let n = papers.firstIndex(where: { $0.key == key }),
                      !cites.contains(where: { $0.n == n + 1 }) else { continue }
                cites.append((n + 1, url))
            }
            let list = cites.sorted { $0.n < $1.n }.map { "[\($0.n)](\($0.url))" }.joined(separator: ", ")
            let before = trimEnd(ns.substring(with: NSRange(location: last, length: start - last)))
            let after = ns.substring(from: end)
            let afterTrimmed = after.drop(while: \.isWhitespace)
            if before.hasSuffix("("), afterTrimmed.hasPrefix(")") {
                // already in brackets: "( ↗)" → "(1)"
                let open = String(before.dropLast())
                out += list.isEmpty ? trimEnd(open) : "\(open)(\(list))"
                last = end + ((after as NSString).length - (String(afterTrimmed) as NSString).length) + 1
            } else {
                out += before + (list.isEmpty ? "" : " (\(list))")
                last = end
            }
            i = j + 1
        }
        return out + ns.substring(from: last)
    }

    /// Bare "(foryou://…)" left in a digest without its link text (digests made before linkDigest
    /// handled numbered citations): shown as a ↗ link instead of the URL.
    nonisolated static func repairDigest(_ text: String) -> String {
        text.replacingOccurrences(of: #"(?<!\])\s?\((foryou://[^)\s]+)\)"#, with: " [↗]($1)", options: .regularExpression)
    }

    nonisolated private static func isInsideLink(_ s: String, _ r: Range<String.Index>) -> Bool {
        let before = s[..<r.lowerBound]
        return before.filter { $0 == "[" }.count > before.filter { $0 == "]" }.count
            || (before.hasSuffix("(") && before.dropLast().hasSuffix("]"))
    }

    private var summaryJob: Task<Void, Never>?

    /// Starts summarize() unless it's running (not tied to a view, which would cancel it on redraw).
    func summarizeSoon() {
        guard summaryJob == nil, !checking else { return }
        #if os(iOS)
        // the Mac summarizes (after its daily run, and every 10 minutes); the phone only steps in
        // when no Mac has made the feed for a day and a half
        guard (state.lastRun ?? .distantPast) < Date().addingTimeInterval(-36 * 3600)
                || ProcessInfo.processInfo.arguments.contains("-summarizeHere") else { return }
        #endif
        summaryJob = Task { [weak self] in
            await self?.summarize()
            self?.summaryJob = nil
        }
    }

    /// One sentence for each paper without one, then a few sentences on the whole feed. Made by
    /// whichever device gets there first; both sync with the feed.
    func summarize() async {
        guard !summarizing, !state.items.isEmpty else { return }
        let engine = AskEngine(scope: .paper("__for-you__"))
        guard engine.unavailableReason == nil else { return }
        summarizing = true
        defer { summarizing = false }
        for r in state.items.prefix(30) where r.summary == nil && !r.abstract.isEmpty {
            let prompt = """
                Title: \(r.title)
                Abstract: \(String(r.abstract.prefix(1500)))

                In one plain sentence of at most 25 words, say what this paper does and what it finds. \
                Start with the method or finding itself (not "This paper" or "The authors"). No preamble.
                """
            guard let a = await engine.plainAnswer(prompt, instructions: "You summarize scientific papers in one accurate sentence, using only what the abstract says.")?
                .trimmingCharacters(in: .whitespacesAndNewlines.union(CharacterSet(charactersIn: "\"*"))), a.count > 15 else { continue }
            let line = a.components(separatedBy: .newlines).first { !$0.trimmingCharacters(in: .whitespaces).isEmpty } ?? a
            change { s in
                if let i = s.items.firstIndex(where: { $0.key == r.key }) { s.items[i].summary = line }
            }
        }
        // the whole feed in a few sentences
        let batch = digestBatch, key = digestKey
        guard state.digestFor != key, !batch.isEmpty else { return }
        let list = batch.enumerated().map { i, r in
            "\(i + 1). \(r.title)\n   \(r.summary ?? String(r.abstract.prefix(300)))"
        }.joined(separator: "\n")
        let prompt = """
            The researcher's interests:
            \(state.interests)

            The papers in their feed:
            \(list)

            Summarize this feed for the researcher in ONE short paragraph of two or three sentences, \
            at most 70 words: the main themes across the papers, then the one or two most worth their time \
            and why. Each time you mention a paper, write it as a link: a short form of its title in square \
            brackets followed by its number in parentheses, e.g. [scPolyA](2). No list, no heading, no preamble.
            """
        guard let a = await engine.plainAnswer(prompt, instructions: "You write short, concrete research digests. You never invent findings that aren't in the summaries.")?
            .trimmingCharacters(in: .whitespacesAndNewlines), a.count > 20 else { return }
        change { s in
            s.digest = Self.linkDigest(a.replacingOccurrences(of: "**", with: "")
                .components(separatedBy: .newlines).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
                .joined(separator: " "), batch: batch)
            s.digestFor = key
        }
    }

    private func refreshLibraryVectors(_ every: [Paper], lib: Library) async {
        let new = every.prefix(400).filter { libraryVectors[$0.id] == nil }
        // the list (`every`) leaves abstracts out: theirs, in one call
        let abstracts = new.isEmpty ? [:] : lib.abstracts(ids: new.map(\.id))
        let todo = new.map { ($0.id, Self.snip($0.meta.title, abstracts[$0.id] ?? "")) }
        guard !todo.isEmpty else { return }
        let made = await Task.detached(priority: .utility) { () -> [(String, [Double])] in
            guard let e = NLEmbedding.sentenceEmbedding(for: .english) else { return [] }
            return todo.compactMap { id, t in e.vector(for: t).map { (id, $0) } }
        }.value
        for (id, v) in made { libraryVectors[id] = v }
    }

    private func refreshOwnVectors(_ papers: [OwnPaper]) async {
        let keys = Set(papers.map(\.key))
        ownVectors = ownVectors.filter { keys.contains($0.key) }
        let todo = papers.filter { ownVectors[$0.key] == nil }.map { ($0.key, Self.snip($0.title, $0.abstract)) }
        guard !todo.isEmpty else { return }
        let made = await Task.detached(priority: .utility) { () -> [(String, [Double])] in
            guard let e = NLEmbedding.sentenceEmbedding(for: .english) else { return [] }
            return todo.compactMap { k, t in e.vector(for: t).map { (k, $0) } }
        }.value
        for (k, v) in made { ownVectors[k] = v }
    }

    nonisolated static func score(_ texts: [String], interests: String, library: [[Double]],
                                  liked: [String], disliked: [String], boosted: [String] = []) -> [Double] {
        guard let e = NLEmbedding.sentenceEmbedding(for: .english) else { return texts.map { _ in 0 } }
        let p = interests.isEmpty ? nil : e.vector(for: interests)
        let likedV = liked.compactMap { e.vector(for: $0) }
        let dislikedV = disliked.compactMap { e.vector(for: $0) }
        let boostedV = boosted.compactMap { e.vector(for: $0) }
        return texts.map { t in
            guard let v = e.vector(for: t) else { return 0 }
            let toInterests = p.map { cos($0, v) } ?? 0
            let near = library.map { cos($0, v) }.sorted(by: >).prefix(3)
            let toLibrary = near.isEmpty ? 0 : near.reduce(0, +) / Double(near.count)
            let up = likedV.map { cos($0, v) }.max() ?? 0
            let down = dislikedV.map { cos($0, v) }.max() ?? 0
            let base = p == nil ? toLibrary : 0.55 * toInterests + 0.35 * toLibrary
            let boost = boostedV.map { cos($0, v) }.max() ?? 0
            return base + 0.25 * (up - down) + 0.3 * boost
        }
    }

    nonisolated static func cos(_ a: [Double], _ b: [Double]) -> Double {
        var d = 0.0, na = 0.0, nb = 0.0
        for i in 0..<min(a.count, b.count) { d += a[i] * b[i]; na += a[i] * a[i]; nb += b[i] * b[i] }
        return na > 0 && nb > 0 ? d / (na.squareRoot() * nb.squareRoot()) : 0
    }

    // MARK: the language model

    /// Search queries and keywords from the paragraph (falls back to its phrases without a model).
    static func searches(for interests: String) async -> ([String], [String]) {
        let engine = AskEngine(scope: .paper("__for-you__"))
        let prompt = """
            A researcher describes their interests:

            \(interests)

            Write 6 queries for a scholarly search engine that together cover these interests, each 3 to 6 words, \
            one per line, each line starting with "Q: ". Each query covers a different part of the interests (together \
            they cover all of it, including the diseases and systems studied). Every query must name the researcher's field or kind of \
            data (for example "spatial transcriptomics cell segmentation", not "cell segmentation"), so that it finds \
            papers from their field rather than general ones. Then one line starting with "K: " with 12 to 20 \
            specific technical terms from their field (methods, data types, tools), separated by commas; no generic \
            words like "analysis", "data" or "AI".
            """
        if let text = await engine.plainAnswer(prompt, instructions: "You help a researcher find new papers. Answer only in the requested format.") {
            let lines = text.components(separatedBy: .newlines).map { $0.trimmingCharacters(in: .whitespaces) }
            let q = lines.filter { $0.uppercased().hasPrefix("Q:") }.map { clean(String($0.dropFirst(2))) }.filter { $0.count > 3 }
            let k = lines.first { $0.uppercased().hasPrefix("K:") }.map {
                String($0.dropFirst(2)).split(separator: ",").map { clean(String($0)).lowercased() }.filter { $0.count > 3 }
            } ?? []
            // drop near-repeats ("x y" when "x y z" is there, or the other way round)
            var distinct: [String] = []
            for query in q {
                let words = Set(query.lowercased().split(separator: " "))
                if distinct.contains(where: { let o = Set($0.lowercased().split(separator: " ")); return o.isSubset(of: words) || words.isSubset(of: o) }) { continue }
                distinct.append(query)
            }
            if distinct.count >= 2 { return (Array(distinct.prefix(8)), Array(k.prefix(24))) }
        }
        // no model: the paragraph's own phrases
        let phrases = interests.components(separatedBy: CharacterSet(charactersIn: ".,;:\n()"))
            .map { clean($0) }.filter { (2...6).contains($0.split(separator: " ").count) }
        let words = Set(interests.lowercased().split { !$0.isLetter && $0 != "-" }.map(String.init).filter { $0.count > 6 })
        return (Array(phrases.prefix(6)), Array(words.prefix(20)))
    }

    private static func clean(_ s: String) -> String {
        s.trimmingCharacters(in: CharacterSet(charactersIn: " \t\"'“”-*•0123456789."))
    }

    /// Does the paper really fit, and why (one sentence)? nil when the model didn't answer.
    static func screen(_ h: DiscoverHit, interests: String, liked: [String] = [],
                       with engine: AskEngine) async -> (score: Double, why: String)? {
        let abstract = h.meta.abstractText.isEmpty ? "(no abstract)" : String(h.meta.abstractText.prefix(1100))
        let examples = liked.isEmpty ? "" : "\n\nRecent papers they marked as exactly what they want:\n" +
            liked.map { "- \($0)" }.joined(separator: "\n")
        let prompt = """
            The researcher's interests:
            \(interests)\(examples)

            New paper:
            Title: \(h.meta.title)
            Abstract: \(abstract)

            Rate from 0 to 10 how well this paper matches the researcher's interests:
            10 = squarely in their field and directly useful to their work;
            5 = the same broad area but a different topic, organism, disease or question;
            0 = unrelated.
            Sharing only general words (such as "multi-omics", "AI", "tissue" or "integration") is worth at most 4.

            Reply with a single line: SCORE: <number> — <one sentence of at most 20 words on what specifically \
            connects this paper to their work, addressed to them as "you"; \
            do not start with "This paper" — start with the specific point, e.g. "A segmentation method for Xenium data, …">
            """
        guard let a = await engine.plainAnswer(prompt, instructions: "You screen new scientific papers for one researcher. You are strict: most papers score below 7.")?
            .trimmingCharacters(in: .whitespacesAndNewlines), !a.isEmpty else { return nil }
        // "SCORE: 8 — …" (tolerating "Score 8/10 - …")
        let digits = a.drop { !$0.isNumber }.prefix { $0.isNumber || $0 == "." }
        guard let score = Double(digits) else { return nil }
        var why = a
        for sep in ["—", " – ", " - "] {
            if let r = a.range(of: sep) { why = String(a[r.upperBound...]); break }
        }
        why = why.trimmingCharacters(in: .whitespacesAndNewlines.union(CharacterSet(charactersIn: "\"*")))
        if why.uppercased().hasPrefix("SCORE") || why.count < 8 { why = "Matches your interests." }
        return (score, why)
    }

    /// Drafts the interests paragraph from your own papers (with your ORCID iD) and the library
    /// (the most recent papers).
    func draftInterests() async -> String? {
        guard let model else { return nil }
        // (not the papers kept away from AI: no model is given their titles)
        let papers = model.lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
            .filter { !$0.keepFromAi }
        let own = state.orcid?.papers.prefix(25) ?? []
        guard !papers.isEmpty || !own.isEmpty else { return nil }
        var parts: [String] = []
        if !own.isEmpty {
            // the latest ones with their abstracts (the model's context is small), the rest by title
            let mine = own.enumerated().map { i, p in
                "- " + p.title + (i < 8 && !p.abstract.isEmpty ? "\n  " + String(p.abstract.prefix(350)) : "")
            }.joined(separator: "\n")
            parts.append("Papers the researcher wrote themselves (newest first; these matter most):\n\n" + mine)
        }
        if !papers.isEmpty {
            let list = papers.prefix(own.isEmpty ? 60 : 30).map { "- " + $0.meta.title }.joined(separator: "\n")
            parts.append("Papers the researcher saved recently:\n\n" + list)
        }
        let prompt = """
            \(parts.joined(separator: "\n\n"))

            Write their research interests as one paragraph of 3 to 5 sentences in the first person ("I work on…"). \
            Describe the field, the questions, the methods and the kinds of data in your own words, as a researcher \
            would describe their work. Be concrete: name the specific techniques (for example "spatial transcriptomics", \
            "cell segmentation"), tissues, organisms and diseases that recur in the papers; never use vague phrases \
            like "advanced techniques" or "complex biological data", never copy whole titles. Only the paragraph.
            """
        let engine = AskEngine(scope: .paper("__for-you__"))
        return await engine.plainAnswer(prompt, instructions: "You describe a researcher's interests precisely and briefly.")?
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    // MARK: preprints

    /// The last days of bioRxiv or medRxiv, keeping papers that use your keywords. The API serves
    /// 30 papers a request, so after the first page the rest are fetched six at a time.
    /// The last days of bioRxiv or medRxiv with your keywords; the error when the first page couldn't be fetched.
    nonisolated static func preprints(_ server: String, from: String, to: String, keywords: [String]) async -> ([DiscoverHit], String?) {
        let kws = keywords.map { $0.lowercased() }.filter { $0.count > 3 }
        guard !kws.isEmpty else { return ([], nil) }
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 60
        let session = URLSession(configuration: config)
        defer { session.finishTasksAndInvalidate() }

        func fetch(_ cursor: Int) async -> (items: [[String: Any]], total: Int, error: String?) {
            guard let url = URL(string: "https://api.biorxiv.org/details/\(server)/\(from)/\(to)/\(cursor)/json") else { return ([], 0, "bad address") }
            let data: Data, response: URLResponse
            do { (data, response) = try await session.data(from: url) } catch { return ([], 0, error.localizedDescription) }
            if let code = (response as? HTTPURLResponse)?.statusCode, code >= 400 { return ([], 0, "api.biorxiv.org answered HTTP \(code)") }
            guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return ([], 0, "api.biorxiv.org sent something unreadable") }
            let msg = (json["messages"] as? [[String: Any]])?.first
            let total = (msg?["total"] as? Int) ?? Int(msg?["total"] as? String ?? "") ?? 0
            return ((json["collection"] as? [[String: Any]]) ?? [], total, nil)
        }
        func page(_ cursor: Int) async -> (items: [[String: Any]], total: Int) {
            let r = await fetch(cursor)
            return (r.items, r.total)
        }

        let first = await fetch(0)
        if let e = first.error { return ([], e) }
        var all = first.items
        let size = max(first.items.count, 1)
        let cursors = Array(stride(from: size, to: min(first.total, 3000), by: size))
        for chunk in stride(from: 0, to: cursors.count, by: 6).map({ Array(cursors[$0..<min($0 + 6, cursors.count)]) }) {
            await withTaskGroup(of: [[String: Any]].self) { g in
                for c in chunk { g.addTask { await page(c).items } }
                for await items in g { all.append(contentsOf: items) }
            }
        }

        var out: [String: DiscoverHit] = [:]
        let name = server == "biorxiv" ? "bioRxiv" : "medRxiv"
        for it in all {
            let title = (it["title"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let abstract = it["abstract"] as? String ?? ""
            let doi = it["doi"] as? String ?? ""
            let t = title.lowercased(), a = abstract.lowercased()
            let inTitle = kws.contains { t.contains($0) }
            let inAbstract = kws.filter { a.contains($0) }.count
            guard inTitle || inAbstract >= 2, !doi.isEmpty else { continue }
            let authors = (it["authors"] as? String ?? "").split(separator: ";").map { part -> String in
                // "Smith, J. A." → "J. A. Smith"
                let bits = part.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
                return bits.count == 2 ? "\(bits[1]) \(bits[0])" : part.trimmingCharacters(in: .whitespaces)
            }.filter { !$0.isEmpty }
            out[doi] = DiscoverHit(meta: PaperMeta(title: title, authors: authors, date: it["date"] as? String ?? "", journal: name,
                                                   volume: "", issue: "", pages: "", publisher: "", doi: doi, pmid: "", pmcid: "",
                                                   arxiv: "", url: "https://www.\(server).org/content/\(doi)", abstractText: abstract,
                                                   keywords: [], license: ""),
                                   citedBy: 0, openAccess: true, inLibrary: nil)
        }
        return (Array(out.values), nil)
    }

    // MARK: notifications

    private func requestNotifications() {
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-noNotificationPrompt") { return }   // screenshots
        #endif
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .badge, .sound]) { _, _ in }
    }

    /// The morning notification for the latest feed (once per feed, on this device).
    func notifyFeed() {
        guard let n = Self.morningNotice(state) else { return }
        Self.post(n, feed: state.lastRun)
    }

    /// "New for You · 6 papers" and the summary's first sentence (or the top titles), for a feed
    /// made since the last morning and not yet seen or announced on this device.
    nonisolated static func morningNotice(_ s: ForYouState, now: Date = Date()) -> (title: String, body: String)? {
        guard let run = s.lastRun, run >= s.lastMorning(before: now).addingTimeInterval(-3 * 3600) else { return nil }
        let opened = UserDefaults.standard.object(forKey: "forYouOpened") as? Date ?? .distantPast
        let told = UserDefaults.standard.object(forKey: "forYouNotified") as? Date ?? .distantPast
        guard run > opened, run > told else { return nil }
        let day = Calendar.current.startOfDay(for: run)
        let today = s.items.filter { $0.found >= day && $0.inLibrary == nil }
        guard !today.isEmpty else { return nil }
        var body = ""
        if !s.digest.isEmpty {
            let plain = shareText(digest: s.digest, papers: []).replacingOccurrences(of: "New for You (Lunta)\n\n", with: "")
            body = plain.components(separatedBy: ". ").first.map { $0.hasSuffix(".") ? $0 : $0 + "." } ?? plain
        }
        if body.count < 20 { body = today.prefix(2).map(\.title).joined(separator: " · ") }
        return ("New for You · \(today.count) paper\(today.count == 1 ? "" : "s")", body)
    }

    nonisolated static func post(_ n: (title: String, body: String), feed: Date?) {
        let c = UNMutableNotificationContent()
        c.title = n.title
        c.body = n.body
        c.sound = .default
        c.userInfo = ["open": "foryou"]
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "foryou", content: c, trigger: nil))
        UserDefaults.standard.set(feed ?? Date(), forKey: "forYouNotified")
    }
}

extension JSONEncoder {
    static var iso: JSONEncoder { let e = JSONEncoder(); e.dateEncodingStrategy = .iso8601; e.outputFormatting = [.prettyPrinted]; return e }
}
extension JSONDecoder {
    static var iso: JSONDecoder { let d = JSONDecoder(); d.dateDecodingStrategy = .iso8601; return d }
}

extension LibraryModel {
    nonisolated static func hitKey(_ h: DiscoverHit) -> String {
        h.meta.doi.isEmpty ? titleKey(h.meta.title) : doiKey(h.meta.doi)
    }
}

// MARK: - Views

/// The header between New for You's sections (your papers, the journals you follow, across science): an icon
/// and a title in the body's colour and a larger size, a line under it, space above. The list's own section
/// headers (small grey capitals) were hard to see as the start of a new section.
struct ForYouHeader<Trailing: View>: View {
    let title: String
    let systemImage: String
    var subtitle: String? = nil
    @ViewBuilder var trailing: () -> Trailing
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // accessibility text sizes: the buttons under the title, which then has the row's width
        // (beside it, "From the journals you follow" broke after every word)
        let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
                                                  : AnyLayout(HStackLayout(alignment: .center, spacing: 8))
        layout {
            VStack(alignment: .leading, spacing: 2) {
                Label {
                    Text(title).foregroundStyle(.primary)
                } icon: {
                    Image(systemName: systemImage).foregroundStyle(Color.luntaTeal)
                }
                .font(.title3.weight(.semibold))
                if let subtitle, !subtitle.isEmpty {
                    Text(subtitle).font(.caption).foregroundStyle(.secondary)
                }
            }
            if !typeSize.isAccessibilitySize { Spacer() }
            trailing()
        }
        .textCase(nil)
        .padding(.top, 14)
        .padding(.bottom, 2)
    }
}

extension ForYouHeader where Trailing == EmptyView {
    init(title: String, systemImage: String, subtitle: String? = nil) {
        self.init(title: title, systemImage: systemImage, subtitle: subtitle, trailing: { EmptyView() })
    }
}

/// "New for You": the ranked feed.
struct WatchInbox: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject var center = WatchCenter.shared
    @Binding var selection: String?
    @State private var settings = false
    @State private var pushed: FeedKey?
    @State private var showEarlier = false
    struct FeedKey: Hashable, Identifiable { let id: String }

    var body: some View {
        List(selection: $selection) {
            if center.interests.isEmpty {
                Section { intro }
            } else {
                Section { status }
            }
            // never an alarm above papers: with papers (today's or earlier), a grey line; with none,
            // a calm word on OpenAlex's daily limit, or the orange box when nothing could be reached
            if let p = center.shownProblem, !center.checking {
                if !problemInPlaceOfFeed {
                    Section { note(p) }
                } else if p.allowance {
                    Section { limitReached }
                } else {
                    Section { problem(p) }
                }
            }
            let hasDigest = !center.interests.isEmpty && !center.latestFinds.isEmpty
                && (center.summarizing || !center.state.digest.isEmpty)
            if hasDigest {
                Section { digest } header: { ForYouHeader(title: "Your papers", systemImage: "sparkles") }
            }
            if !center.latestFinds.isEmpty {
                Section {
                    // numbered, as the digest cites them
                    ForEach(Array(center.latestFinds.enumerated()), id: \.element.id) { i, f in
                        row(f, number: i + 1).tag(f.id)
                    }
                } header: {
                    if !hasDigest { ForYouHeader(title: "Your papers", systemImage: "sparkles") }
                }
            } else if !center.interests.isEmpty && !center.checking && !problemInPlaceOfFeed {
                Text(center.finds.isEmpty ? "Nothing yet. New papers are picked once a day; refresh to look now."
                                          : "Nothing new today. New papers are picked once a day; refresh to look now.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            if !center.interests.isEmpty || !center.watches.isEmpty || center.state.orcid != nil {
                FromLibrarySection(selection: $selection, push: { pushed = FeedKey(id: $0.id) })
                JournalHighlightsSection(selection: $selection, push: { pushed = FeedKey(id: $0.id) }, openSettings: { settings = true })
                SiteFeedsSection(selection: $selection, openSettings: { settings = true })
                AcrossScienceSection(selection: $selection, push: { pushed = FeedKey(id: $0.id) })
            }
            if !center.earlierFinds.isEmpty {
                Section {
                    if showEarlier {
                        ForEach(center.earlierFinds) { f in
                            row(f).tag(f.id)
                        }
                    }
                } header: {
                    Button { withAnimation { showEarlier.toggle() } } label: {
                        HStack {
                            Text("Earlier (\(center.earlierFinds.count))")
                            Spacer()
                            Image(systemName: showEarlier ? "chevron.down" : "chevron.right")
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).pointerCue()
                }
            }
        }
        #if os(iOS)
        .navigationDestination(item: $pushed) { k in
            if let f = center.finds.first(where: { $0.id == k.id }) { DiscoverDetail(hit: f.hit) }
            else if k.id.hasPrefix("hl:"), let p = HighlightsCenter.shared.paper(String(k.id.dropFirst(3))) { DiscoverDetail(hit: p.hit) }
            else if k.id.hasPrefix("as:"), let p = AcrossCenter.shared.paper(String(k.id.dropFirst(3))) { DiscoverDetail(hit: p.hit) }
            else if k.id.hasPrefix("fl:"), let p = FromLibraryCenter.shared.paper(String(k.id.dropFirst(3))) { DiscoverDetail(hit: p.hit) }
        }
        #endif
        .onAppear { center.load(); center.markOpened(); HighlightsCenter.shared.reload(); SiteFeedsCenter.shared.reload(); AcrossCenter.shared.reload(); FromLibraryCenter.shared.reload() }
        #if os(macOS)
        // the detail pane always shows a paper: the first one, or the next after one is turned down
        .onChange(of: center.finds.map(\.id), initial: true) { _, ids in
            if selection == nil || (!ids.contains(selection!) && !selection!.hasPrefix("hl:") && !selection!.hasPrefix("as:") && !selection!.hasPrefix("sf:")) { selection = center.latestFinds.first?.id }
        }
        #endif
        .onDisappear { center.markOpened() }
        .task(id: center.digestKey) {
            // after a pause, so turning down a few papers in a row doesn't redo it each time
            try? await Task.sleep(for: .seconds(3))
            center.summarizeSoon()
        }
        .sheet(isPresented: $settings) { ForYouSettings().environmentObject(model) }
    }

    private var intro: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Papers picked for your research", systemImage: "sparkles").font(.headline).foregroundStyle(Color.luntaTeal)
            Text("Describe what you work on in a few sentences. Every day Lunta searches OpenAlex, bioRxiv and medRxiv, ranks what's new against your interests and your library, and has the on-device model read the best abstracts and say why each one fits you.")
                .font(.callout).foregroundStyle(.secondary)
            Button { settings = true } label: { Label("Describe Your Research…", systemImage: "pencil") }
                .buttonStyle(.borderedProminent).tint(.luntaTealFill)
        }
        .padding(.vertical, 6)
    }

    private var digest: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Label("In short", systemImage: "text.alignleft").font(.caption.weight(.semibold))
                    .foregroundStyle(Color.luntaTeal).textCase(.uppercase)
                Spacer()
                if !center.state.digest.isEmpty {
                    ShareLink(item: WatchCenter.shareText(digest: center.state.digest, papers: center.digestBatch),
                              subject: Text("New for You")) {
                        Image(systemName: "square.and.arrow.up")
                    }
                    .buttonStyle(.borderless).tint(.luntaTeal)
                    .help("Share the summary and its papers")
                }
            }
            if center.state.digest.isEmpty {
                HStack(spacing: 6) { ProgressView().controlSize(.small); Text("Summarizing the papers…").font(.callout).foregroundStyle(.secondary) }
            } else {
                // cited by the papers' numbers in the list below ("(1)", "(3, 4, 5, 6)"), as the journals' digest
                Text((try? AttributedString(markdown: WatchCenter.numberCites(WatchCenter.linkBracketed(WatchCenter.repairDigest(center.state.digest), batch: center.digestBatch),
                                                                              papers: center.latestFinds.map(\.record)),
                                            options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
                     ?? AttributedString(center.state.digest))
                    .font(.callout).tint(.luntaTeal)
                    .environment(\.openURL, OpenURLAction { url in
                        guard let key = WatchCenter.feedKey(from: url) else { return .systemAction }
                        #if os(iOS)
                        pushed = FeedKey(id: key)
                        #else
                        selection = key
                        #endif
                        return .handled
                    })
            }
        }
        .padding(.vertical, 4)
    }

    /// The limit's or the orange box stands in for the feed (nothing to show at all).
    private var problemInPlaceOfFeed: Bool {
        guard let p = center.shownProblem, !center.checking else { return false }
        return center.finds.isEmpty && (p.failed || p.allowance)
    }

    /// Some papers may be missing (OpenAlex's daily limit, a source down): a small grey line over
    /// the feed, with the API key offered for the limit (Retry can't help before it renews) and
    /// Retry otherwise.
    private func note(_ p: WatchCenter.RunProblem) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(p.allowance ? "Some papers may be missing today: OpenAlex’s daily limit was reached. Lunta tries again after midnight UTC."
                             : p.failed ? "Couldn’t look for new papers: \(p.text)" : "Some papers may be missing today: \(p.text)")
                .font(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if p.allowance {
                if (center.state.openalexKey ?? "").isEmpty {
                    Button("Use an API key…") { settings = true }
                        .font(.caption).buttonStyle(.borderless).tint(.luntaTeal)
                }
            } else {
                Button("Retry") { Task { await center.run() } }
                    .font(.caption).buttonStyle(.borderless).tint(.luntaTeal)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("foryou.note")
    }

    /// OpenAlex's daily limit reached and nothing to show: when Lunta looks again, calmly.
    private var limitReached: some View {
        let reset = (center.retryAt ?? WatchCenter.retryAfterReset()).addingTimeInterval(-5 * 60)
        let hasKey = !(center.state.openalexKey ?? "").isEmpty
        return VStack(alignment: .leading, spacing: 6) {
            Label("OpenAlex’s daily limit was reached", systemImage: "moon.zzz")
                .font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
            Text("Lunta looks for today’s papers again after \(reset.formatted(date: .omitted, time: .shortened)), when it renews. "
                 + (hasKey ? "Your API key’s allowance renews then too."
                           : "Without an API key, everyone on your network shares one small daily allowance. A free key gives Lunta its own."))
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if !hasKey {
                Button("Use an API Key…") { settings = true }.buttonStyle(.bordered).tint(.luntaTeal)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("foryou.limit")
    }

    /// Nothing could be fetched (offline, all sources down): said, with Retry, instead of "Nothing new today".
    private func problem(_ p: WatchCenter.RunProblem) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(p.failed ? "Couldn’t reach OpenAlex" : "Some sources couldn’t be reached", systemImage: "exclamationmark.triangle")
                .font(.subheadline.weight(.semibold)).foregroundStyle(.orange)
            Text(p.text).font(.callout).foregroundStyle(.secondary)
            HStack(spacing: 12) {
                Button { Task { await center.run() } } label: { Label("Retry", systemImage: "arrow.clockwise") }
                    .buttonStyle(.bordered).tint(.luntaTeal)
                if p.text.contains("API key"), (center.state.openalexKey ?? "").isEmpty {
                    Button("Add an API Key…") { settings = true }.buttonStyle(.borderless).tint(.luntaTeal)
                }
            }
        }
        .padding(.vertical, 4)
    }

    private var status: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                if let s = center.stage {
                    Text(s).font(.subheadline)
                } else if let last = center.state.lastRun {
                    Text("Picked \(last.formatted(.relative(presentation: .named))) · next \(center.state.nextMorning().formatted(date: .omitted, time: .shortened))").font(.subheadline)
                } else {
                    Text("Getting your first papers…").font(.subheadline)
                }
                Text(center.interests).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            if center.checking { ProgressView().controlSize(.small) }
            else {
                Button { Task { await center.run() } } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.borderless).help("Look for new papers now")
            }
            Button { settings = true } label: { Image(systemName: "slider.horizontal.3") }
                .buttonStyle(.borderless).help("Your interests and what you follow")
        }
    }

    @ViewBuilder private func row(_ f: WatchFind, number: Int? = nil) -> some View {
        #if os(iOS)
        NavigationLink { DiscoverDetail(hit: f.hit) } label: { FeedRow(find: f, number: number) }
            .swipeActions {
                Button("Not for Me", systemImage: "hand.thumbsdown") { center.dismiss(f) }.tint(.gray)
                Button("More Like This", systemImage: "hand.thumbsup") { center.boost(f) }.tint(.luntaTealFill)
            }
            .contextMenu {
                FeedPaperMenu(hit: f.hit, added: { center.added(key: f.id, id: $0) },
                              boosted: f.record.boosted == true, boost: { center.boost(f) }, dismiss: { center.dismiss(f) })
            }
        #else
        FeedRow(find: f, number: number)
            .contextMenu {
                Button(f.record.boosted == true ? "Undo More Like This" : "More Like This", systemImage: "hand.thumbsup") { center.boost(f) }
                Button("Not for Me", systemImage: "hand.thumbsdown") { center.dismiss(f) }
            }
        #endif
    }
}

#if os(iOS)
/// A New for You paper's actions on a secondary click (iPad with a pointer) or a long press, as
/// well as its swipe and its row's buttons: Read (or Add), More Like This, Not for Me, Share.
struct FeedPaperMenu: View {
    @EnvironmentObject var model: LibraryModel
    let hit: DiscoverHit
    /// Added to the library (the feed's own record of it).
    let added: (String) -> Void
    var boosted = false
    /// More Like This (nil: the feed has none).
    var boost: (() -> Void)? = nil
    let dismiss: () -> Void

    var body: some View {
        if let id = model.libraryID(of: hit) {
            Button("Read", systemImage: "book") { ReadPaper.post(id) }
            OpenInNewWindowButton(id: id)
        } else {
            Button("Add to Library", systemImage: "plus") { add(mustRead: false) }
            Button("Add as Must Read", systemImage: "bookmark") { add(mustRead: true) }
        }
        Divider()
        if let boost {
            Button(boosted ? "Undo More Like This" : "More Like This", systemImage: "hand.thumbsup") { boost() }
        }
        Button("Not for Me", systemImage: "hand.thumbsdown") { dismiss() }
        Divider()
        ShareLink(item: hit.shareText) { Label("Share…", systemImage: "square.and.arrow.up") }
    }

    private func add(mustRead: Bool) {
        Task {
            if let id = await model.addDiscovered(hit) {
                added(id)
                if mustRead { model.setMustRead([id], true) }
            }
        }
    }
}
#endif

/// One paper in the feed: what it is, why it was picked, the start of the abstract, and actions.
struct FeedRow: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var center = WatchCenter.shared
    let find: WatchFind
    /// its place in the day's papers (what the digest cites), none for earlier ones
    var number: Int? = nil
    @State private var adding = false

    var body: some View {
        let r = find.record
        VStack(alignment: .leading, spacing: 7) {
            Text(number.map { "\($0). \(r.title)" } ?? r.title).font(.headline).lineLimit(3)
            HStack(spacing: 5) {
                if r.openAccess { Image(systemName: "lock.open").foregroundStyle(.green).help("Open access") }
                Text(byline(r)).lineLimit(1)
            }
            .font(.caption).foregroundStyle(.secondary)
            if let pub = WatchCenter.publishedLabel(r.date) {
                Label(pub, systemImage: "calendar").font(.caption).foregroundStyle(.secondary)
            }
            if let sum = r.summary {
                Text(sum).font(.subheadline)
            } else if !r.abstract.isEmpty {
                Text(r.abstract).font(.footnote).foregroundStyle(.secondary).lineLimit(3)
            }
            (Text(Image(systemName: "sparkles")) + Text(" ") + Text(r.reason))
                .font(.footnote).foregroundStyle(Color.luntaTeal).lineLimit(3)
            HStack(spacing: 4) {
                if let id = model.libraryID(of: find.hit) {
                    OpenAddedPaper(id: id, compact: true).tint(.luntaTeal).fixedSize()
                } else {
                    Button { add(mustRead: false) } label: {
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
                    .contextMenu {
                        Button("Add as Must Read", systemImage: "bookmark") { add(mustRead: true) }
                    }
                }
                Spacer(minLength: 8)
                ShareLink(item: find.hit.shareText, subject: Text(r.title)) {
                    Image(systemName: "square.and.arrow.up").foregroundStyle(.secondary)
                        .frame(minWidth: 40, minHeight: 32).contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Share")
                .help("Share this paper")
                Button { center.boost(find) } label: {
                    Image(systemName: r.boosted == true ? "hand.thumbsup.fill" : "hand.thumbsup")
                        .foregroundStyle(r.boosted == true ? Color.luntaTeal : Color.secondary)
                        .frame(minWidth: 40, minHeight: 32).contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(r.boosted == true ? "Undo More Like This" : "More Like This")
                .help("More like this: papers like it rank higher")
                Button { center.dismiss(find) } label: {
                    Image(systemName: "hand.thumbsdown").foregroundStyle(.secondary)
                        .frame(minWidth: 40, minHeight: 32).contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Not for Me")
                .help("Not for me: hides it, and papers like it rank lower")
            }
            .font(.body)
        }
        .padding(.vertical, 6)
    }

    private func add(mustRead: Bool) {
        adding = true
        Task {
            if let id = await model.addDiscovered(find.hit) {
                center.added(key: find.id, id: id)
                if mustRead { model.setMustRead([id], true) }
            }
            adding = false
        }
    }

    private func byline(_ r: FeedRecord) -> String {
        let who = r.authors.first.map { r.authors.count > 1 ? "\($0) et al." : $0 } ?? ""
        return [who, r.venue].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// Your interests, how many papers a day, and the authors / papers / topics you follow.
struct ForYouSettings: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var center = WatchCenter.shared
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var perDay = 8
    @State private var morning = Date()
    @State private var preprints = ForYouState.Preprints.any
    @State private var drafting = false
    @State private var addingWatch = false
    @State private var orcidText = ""
    @State private var connecting = false
    @State private var orcidProblem: String?
    @State private var openalexKey = ""
    @State private var gettingKey = false
    @ObservedObject private var highlights = HighlightsCenter.shared

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextEditor(text: $text)
                        .frame(minHeight: 150)
                    Button {
                        drafting = true
                        Task { if let d = await center.draftInterests(), !d.isEmpty { text = d }; drafting = false }
                    } label: {
                        Label(drafting ? (center.state.orcid == nil ? "Reading your library…" : "Reading your papers…")
                                       : (center.state.orcid == nil ? "Draft from My Library" : "Draft from My Papers and Library"),
                              systemImage: "wand.and.stars")
                    }
                    .disabled(drafting)
                } header: { Text("Your research") } footer: {
                    Text("A few sentences on your topics, methods and systems. Lunta turns them into searches and uses them to rank and screen new papers.")
                }
                orcidSection
                if let me = center.state.orcid, !me.coauthors.isEmpty {
                    Section {
                        ForEach(me.coauthors, id: \.author) { c in
                            HStack {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(c.name)
                                    Text("\(c.shared) paper\(c.shared == 1 ? "" : "s") together").font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                if center.follows(c) {
                                    Text("Following").font(.callout).foregroundStyle(.secondary)
                                } else {
                                    Button("Follow") { center.follow(c) }.buttonStyle(.borderless).tint(.luntaTeal)
                                }
                            }
                        }
                    } header: { Text("People you publish with") } footer: {
                        Text("Follow someone to get their new papers.")
                    }
                }
                Section {
                    DatePicker("Every morning at", selection: $morning, displayedComponents: .hourAndMinute)
                    Stepper("Up to \(perDay) papers a day", value: $perDay, in: 3...20)
                    Picker("Papers from", selection: $preprints) {
                        ForEach(ForYouState.Preprints.allCases, id: \.self) { Text($0.label).tag($0) }
                    }
                } footer: {
                    Text("The day’s papers are picked at this time on your Mac (or as soon as Lunta opens after it), and your iPhone gets a notification with the summary. “Mostly journals” allows about one preprint in four.")
                }
                Section {
                    ForEach(center.watches) { w in
                        HStack {
                            Label(w.describe, systemImage: w.icon)
                            if w.kind == .journal {
                                Spacer()
                                // the journal's latest research papers in "From the journals you follow"
                                Toggle("Highlights", isOn: Binding(get: { highlights.isOn(w.label) },
                                                                   set: { on in Task { _ = await highlights.setJournal(w.label, on: on) } }))
                                    .toggleStyle(.switch).controlSize(.small).fixedSize()
                                    .help("Its latest research papers, whatever the topic, in From the journals you follow")
                            }
                        }
                        .swipeActions { Button("Remove", role: .destructive) { center.remove(w.id) } }
                        .contextMenu { Button("Remove", role: .destructive) { center.remove(w.id) } }
                    }
                    Button { addingWatch = true } label: { Label("Follow a Journal, Author, Paper or Topic…", systemImage: "plus") }
                } header: { Text("Also follow") } footer: {
                    Text("New papers by authors you follow, and papers citing ones you watch, always show up. Papers in journals you follow come first and pass at a lower bar, so the ones near your research make it in.")
                }
                FromLibrarySettings()
                JournalHighlightsSettings()
                SiteFeedsSettings()
                AcrossScienceSettings()
                Section {
                    TextField("API key (optional)", text: $openalexKey)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.asciiCapable)
                        #endif
                    if !openalexKey.isEmpty, openalexKey == (center.state.openalexKey ?? ""), LuntaCore.openalexKeyPending() {
                        Label("Waiting for you to confirm the key in your email", systemImage: "envelope.badge")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Button("Get a Free Key…") { gettingKey = true }.tint(.luntaTeal)
                    Link("Or sign up on openalex.org", destination: URL(string: "https://openalex.org/signup")!).font(.callout).tint(.luntaTeal)
                } header: { Text("OpenAlex") } footer: {
                    Text("New for You searches OpenAlex. Without a key, everyone on your network shares one small daily allowance, which a university or mobile network can use up by morning. A key is free (sign up at openalex.org) and gives Lunta its own. It is kept with your library, so your other devices use it too.")
                }
            }
            .formStyle(.grouped)
            .navigationTitle("New for You")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        let c = Calendar.current.dateComponents([.hour, .minute], from: morning)
                        center.setOpenalexKey(openalexKey)
                        center.setInterests(text, perDay: perDay, morning: (c.hour ?? 7) * 60 + (c.minute ?? 0), preprints: preprints)
                        dismiss()
                    }
                }
            }
            .sheet(isPresented: $addingWatch) { NewWatchView().environmentObject(model) }
            .sheet(isPresented: $gettingKey) {
                FreeKeySheet { key in
                    openalexKey = key
                    center.setOpenalexKey(key)
                }
            }
            .onDisappear { center.runIfPending() }
            .onAppear {
                text = center.interests; perDay = center.perDay; preprints = center.state.preprints
                openalexKey = center.state.openalexKey ?? ""
                let m = center.state.morning
                morning = Calendar.current.date(bySettingHour: m / 60, minute: m % 60, second: 0, of: Date()) ?? Date()
            }
        }
        #if os(macOS)
        .frame(minWidth: 520, minHeight: 560)
        #endif
    }

    /// Your ORCID iD: connect it, and add your papers to the library.
    @ViewBuilder private var orcidSection: some View {
        Section {
            if let me = center.state.orcid {
                HStack {
                    Label("Connected: \(me.name), \(me.works) paper\(me.works == 1 ? "" : "s")", systemImage: "person.crop.circle.badge.checkmark")
                    Spacer()
                    Button("Disconnect", role: .destructive) { center.disconnectOrcid() }.buttonStyle(.borderless)
                }
                if let p = center.addingMine {
                    HStack {
                        ProgressView(value: Double(p.done), total: Double(max(p.total, 1)))
                        Text("\(p.done) of \(p.total)").font(.caption).monospacedDigit().foregroundStyle(.secondary)
                        Button("Stop") { center.cancelAddMine() }.buttonStyle(.borderless)
                    }
                } else {
                    Button { center.addMyPapers() } label: { Label("Add My Papers to Lunta", systemImage: "tray.and.arrow.down") }
                    if let done = center.addedMine { Text(done).font(.caption).foregroundStyle(.secondary) }
                }
            } else {
                HStack {
                    TextField("0000-0000-0000-0000", text: $orcidText)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.asciiCapable)
                        #endif
                        .onSubmit(connect)
                    Button(connecting ? "Connecting…" : "Connect", action: connect)
                        .buttonStyle(.borderless).tint(.luntaTeal)
                        .disabled(connecting || orcidText.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                if let orcidProblem { Text(orcidProblem).font(.caption).foregroundStyle(.red) }
            }
        } header: { Text("Your ORCID iD") } footer: {
            Text(center.state.orcid == nil
                 ? "Optional. Lunta finds your papers on OpenAlex: papers citing them always show up, and your own never do."
                 : "Papers citing yours always show up. Your papers rank like your library and are never offered as new. “Add My Papers” puts them in the collection My Papers.")
        }
    }

    private func connect() {
        guard !connecting else { return }
        connecting = true
        orcidProblem = nil
        Task {
            orcidProblem = await center.connectOrcid(orcidText)
            connecting = false
            if orcidProblem == nil { orcidText = "" }
        }
    }
}

struct NewWatchView: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @State var kind: Watch.Kind = .author
    @State var value = ""
    @State private var looking = false
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            Form {
                Picker("Follow", selection: $kind) {
                    Text("Journal").tag(Watch.Kind.journal)
                    Text("Author").tag(Watch.Kind.author)
                    Text("Citing…").tag(Watch.Kind.citing)
                    Text("Topic").tag(Watch.Kind.topic)
                }
                .pickerStyle(.segmented)
                TextField(placeholder, text: $value)
                    .autocorrectionDisabled()
                if let problem { Text(problem).font(.caption).foregroundStyle(.red) }
                if kind == .citing {
                    Text("Tip: long-press or right-click a paper in your library › Watch for Papers Citing This.").font(.caption).foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Follow")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(looking ? "Looking…" : "Follow") {
                        let v = value.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard kind == .journal else {
                            WatchCenter.shared.add(Watch(kind: kind, value: v, label: v))
                            dismiss()
                            return
                        }
                        // the journal's own name ("nature neuro" → "Nature Neuroscience")
                        looking = true
                        problem = nil
                        Task {
                            let name = await Task.detached { try? journalName(query: v) }.value
                            looking = false
                            guard let name = name ?? nil else { problem = "No journal called “\(v)” found."; return }
                            WatchCenter.shared.add(Watch(kind: .journal, value: name, label: name))
                            dismiss()
                        }
                    }
                    .disabled(value.trimmingCharacters(in: .whitespaces).isEmpty || looking)
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 240)
        #endif
    }

    private var placeholder: String {
        switch kind {
        case .journal: return "Journal, e.g. Nature Neuroscience"
        case .topic: return "Words, e.g. velocity-based training"
        case .author: return "Author's name"
        case .citing: return "DOI of the paper"
        }
    }
}

/// Context-menu items to start following from a paper.
struct WatchMenu: View {
    let paper: Paper
    var body: some View {
        if !paper.meta.doi.isEmpty {
            Button("Watch for Papers Citing This") {
                WatchCenter.shared.add(Watch(kind: .citing, value: paper.meta.doi, label: String(paper.meta.title.prefix(70))))
            }
        }
        if let a = paper.meta.authors.first {
            Button("Follow \(a)") { WatchCenter.shared.add(Watch(kind: .author, value: a, label: a)) }
        }
        if let last = paper.meta.authors.last, paper.meta.authors.count > 1 {
            Button("Follow \(last)") { WatchCenter.shared.add(Watch(kind: .author, value: last, label: last)) }
        }
    }
}


/// "Get a Free Key…": OpenAlex gives each person one free key by email (POST /api-keys); it works
/// once the link OpenAlex emails is clicked. The email goes only to OpenAlex, only on Send.
struct FreeKeySheet: View {
    var onKey: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var email = ""
    @State private var sending = false
    @State private var problem: String?
    @State private var done = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    if done {
                        Label("Check your inbox and click OpenAlex’s link; the key works once confirmed.", systemImage: "envelope.open")
                            .accessibilityIdentifier("freekey.sent")
                    } else {
                        TextField("Your email", text: $email)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            .keyboardType(.emailAddress)
                            .textContentType(.emailAddress)
                            #endif
                        if let problem { Text(problem).font(.caption).foregroundStyle(.red) }
                    }
                } footer: {
                    if !done {
                        Text("OpenAlex gives you a free personal key (10× the shared allowance). Enter your email; OpenAlex will send a link to confirm it. Use your university or work address: OpenAlex limits new accounts from Gmail, iCloud and the like. Your email goes only to OpenAlex.")
                    }
                }
                if problem != nil, !done {
                    Section { Link("Sign up on openalex.org instead", destination: URL(string: "https://openalex.org/signup")!).tint(.luntaTeal) }
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Free OpenAlex Key")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(done ? "Done" : "Cancel") { dismiss() } }
                if !done {
                    ToolbarItem(placement: .confirmationAction) {
                        if sending { ProgressView().controlSize(.small) }
                        else { Button("Send") { send() }.disabled(email.trimmingCharacters(in: .whitespaces).isEmpty) }
                    }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 380, minHeight: 220)
        #endif
    }

    private func send() {
        let e = email
        sending = true
        problem = nil
        Task {
            do {
                let key = try await Task.detached { try requestOpenalexKey(email: e) }.value
                onKey(key)
                done = true
            } catch {
                problem = error.readable
            }
            sending = false
        }
    }
}
