import Foundation
import SwiftUI
#if os(macOS)
import IOKit
#else
import UIKit
#endif
import LuntaCore
import Paper2EpubKit

extension Paper: Identifiable {}
extension PaperCollection: Identifiable {}

enum SidebarItem: Hashable {
    case all, starred, mustRead, unread
    case discover
    case alerts
    /// Recently Deleted: deleted papers, to put back or delete for good (RecentlyDeleted.swift).
    case trash
    /// Review: a few older highlights a day to read again (Review.swift).
    case review
    case collection(String)
    case tag(String)
    case smart(String)
}

/// App state shared by the Mac and iPhone apps: wraps the Rust `Library` and runs slow work
/// (metadata lookups, conversions, imports) off the main thread.
@MainActor
final class LibraryModel: ObservableObject {
    let lib: Library
    @Published var papers: [Paper] = []
    @Published var snippets: [String: String] = [:]
    @Published var collections: [PaperCollection] = []
    @Published var tags: [String] = []
    @Published var smartFolders: [SmartFolder] = []
    var importingShared = false
    var importSharedAgain = false
    @Published var source: SidebarItem = .all { didSet { reloadList() } }
    @Published var query = "" { didSet { scheduleSearch() } }
    /// While the search index is being made after opening a large library (issue #7): how far it
    /// is; searches meanwhile find only the papers done so far. Nil once search has every paper.
    @Published var searchProgress: SearchProgress?
    private var searchTask: Task<Void, Never>?
    /// The widget's library, published a moment after a run of annotation changes.
    private var widgetPublish: Task<Void, Never>?
    @Published var sort: SortKey = .added { didSet { reloadList() } }
    /// The list shown the other way round from the core's order for `sort` (a second click on the
    /// Mac table's column header, or View › Sort By › Ascending / Descending). The Mac's table
    /// turns it round; the core's list stays as it is.
    @Published var sortReversed = false
    @Published var status: String?
    @Published var progress: Double?
    @Published var errorMessage: String?
    /// Papers just added whose PDF or reading view is still on its way: what is being done
    /// ("Finding the PDF…"), shown in the list next to the paper.
    @Published var preparing: [String: String] = [:]
    @Published private(set) var pendingRemakes: [String: String] = [:]
    private var makingViews = Set<String>()
    #if os(macOS)
    private var attemptedRemakes = Set<String>()
    private var handlingRemake = false
    #endif
    /// Papers Find PDF found free to read on a site that doesn't let apps download the PDF
    /// (PubMed Central): their page says so, with the site to open (`FreeToReadNote`).
    @Published var freeToRead: [String: ReadableAt] = [:]
    /// What Safari sent: its background step (details, PDF, reading view), in turn (SafariInboxImport).
    var safariFollowUp: Task<Void, Never>?
    /// A .bib imported with its citation keys: its report (BibImport.swift).
    @Published var bibImport: BibImportResult?
    /// Checks against the published record (Checks.swift): a checked reference list, a check of
    /// the library, and what the checks found per paper (retractions, published versions).
    @Published var refCheck: RefCheckResult?
    @Published var updatesReport: UpdatesResult?
    @Published var paperUpdates: [String: PaperUpdates] = [:]
    /// Damaged records in the library's change logs (core log_problems), as of the last reload:
    /// Library Storage says so (LogProblemsNote).
    @Published var logProblems: [LogProblem] = []
    var updateChecksScheduled = false
    @Published var counts = (all: 0, starred: 0, mustRead: 0, unread: 0)
    /// Recently Deleted, the latest first (RecentlyDeleted.swift).
    @Published var trashed: [TrashedPaper] = []
    /// Highlights left to review today (Review.swift).
    @Published var reviewCount = 0
    // Discover: searching beyond the library (OpenAlex)
    @Published var discoverQuery = ""
    @Published var discoverResults: [DiscoverHit] = []
    /// Discovered papers being added (their hitKey): added in the background, so a new search can
    /// run meanwhile; a result being added shows as such in any later search too, and isn't added twice.
    @Published private(set) var discoverAdding: Set<String> = []
    /// Papers added from a list of results (Discover, an author's papers…), by `hitKey`: each list shows them as added.
    @Published private(set) var addedHits: [String: String] = [:]
    @Published var discovering = false
    @Published var discoverError: String?
    private var refreshTimer: Timer?
    /// iCloud: hears about other devices' changes as they arrive (CloudOpsWatcher.swift)
    private var opsWatcher: CloudOpsWatcher?
    private var converting = false

    let libraryURL: URL
    let inCloud: Bool

    /// A Google Drive library synced on demand (iPhone and iPad, DriveLibrarySync): fetches a
    /// paper's PDF, reading view or narration from Drive when it is needed. nil otherwise (the Mac
    /// keeps every file; iCloud has its own placeholders).
    weak var onDemand: DriveLibrarySync?
    /// With `onDemand`: the paper files that are in Google Drive and not on this device
    /// ("<id>/paper.pdf"), for the lists' cloud marks. The core counts them as present too
    /// (`Library.setRemoteFiles`), so nothing takes them for missing.
    @Published var remoteOnly: Set<String> = []
    /// Papers open in a reader now (their files aren't removed from under it).
    var reading: Set<String> { Set(readers.keys) }
    /// The readers each paper is open in. A paper can be open in two windows (iPad: the library's
    /// reader and a window of its own); closing one leaves it open in the other.
    private var readers: [String: Set<UUID>] = [:]

    /// A reader (`reader`: its own id) shows this paper now.
    func readerOpened(_ id: String, reader: UUID) { readers[id, default: []].insert(reader) }

    /// That reader is gone (closed, or showing another paper).
    func readerClosed(_ id: String, reader: UUID) {
        readers[id]?.remove(reader)
        if readers[id]?.isEmpty == true { readers[id] = nil }
    }

    nonisolated static var cacheURL: URL {
        if let t = testLibrary { return t.appendingPathComponent("Cache", isDirectory: true) }
        return FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Margins", isDirectory: true)
    }

    /// Test hook (Debug builds only): `-testLibrary <folder>` opens a scratch library in
    /// <folder>/Library with its own cache, device id and backups, and leaves the real library,
    /// iCloud and the background services (Drive copy, feeds, citation add-ins) alone.
    /// UI tests (`-uiTestFixture <folder>`, iOS): a scratch library made from a fixture in the
    /// app's temporary folder (iOS/UITestFixture.swift).
    #if DEBUG
    nonisolated static let testLibrary: URL? = {
        let a = ProcessInfo.processInfo.arguments
        if a.contains("-uiTestFixture") {
            return FileManager.default.temporaryDirectory.appendingPathComponent("lunta-ui-test", isDirectory: true)
        }
        guard let i = a.firstIndex(of: "-testLibrary"), i + 1 < a.count else { return nil }
        return URL(fileURLWithPath: a[i + 1], isDirectory: true)
    }()
    nonisolated static let uiTesting = ProcessInfo.processInfo.arguments.contains("-uiTestFixture")
    #else
    nonisolated static let testLibrary: URL? = nil
    nonisolated static let uiTesting = false
    #endif

    /// This device's id ("mac-1a2b3c4d"), which names its change log and reading-position file.
    /// Settings travel in backups (a new iPhone restored from the old one, Migration Assistant), so
    /// the id is tied to this machine: on another one a new id is made, or two devices in use would
    /// write the same files.
    nonisolated static var deviceID: String {
        if testLibrary != nil { return "mac-testlib" }
        deviceIDLock.lock(); defer { deviceIDLock.unlock() }
        let d = UserDefaults.standard, host = hardwareID
        if let id = d.string(forKey: "deviceID") {
            let owner = d.string(forKey: "deviceIDHost")
            if owner == nil, let host { d.set(host, forKey: "deviceIDHost") }   // made before this check
            if owner == nil || owner == host || host == nil { return id }
        }
        #if os(macOS)
        let prefix = "mac"
        #else
        let prefix = "ios"
        #endif
        let id = "\(prefix)-\(UUID().uuidString.prefix(8).lowercased())"
        d.set(id, forKey: "deviceID")
        if let host { d.set(host, forKey: "deviceIDHost") }
        return id
    }
    nonisolated private static let deviceIDLock = NSLock()

    /// Identifies this machine (not carried over by backups or migration).
    nonisolated private static var hardwareID: String? {
        #if os(macOS)
        let service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOPlatformExpertDevice"))
        defer { IOObjectRelease(service) }
        return IORegistryEntryCreateCFProperty(service, "IOPlatformUUID" as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() as? String
        #else
        return UIDevice.current.identifierForVendor?.uuidString
        #endif
    }

    /// Opens the Rust library (reads all change logs, updates the search index). Slow on first
    /// launch, so call it off the main thread.
    nonisolated static func openLibrary(root: URL) throws -> Library {
        try Library.open(root: root.path, cacheDir: cacheURL.path, deviceId: deviceID)
    }

    convenience init(root: URL, inCloud: Bool) throws {
        self.init(lib: try Self.openLibrary(root: root), root: root, inCloud: inCloud)
    }

    init(lib: Library, root: URL, inCloud: Bool) {
        libraryURL = root
        self.inCloud = inCloud
        self.lib = lib
        downloadSmallFiles()
        indexFullTextInBackground()
        reload()
        watchSearchProgress()
        resumeAdds()
        refreshTimer = Timer.scheduledTimer(withTimeInterval: 10, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        if inCloud { opsWatcher = CloudOpsWatcher { [weak self] in self?.refreshFromDisk() } }
        NowPlaying.shared.model = self   // Highlight Sentence while listening, the listening queue
        LibraryBackup.shared.libraryOpened(self)   // today's snapshot, on this device only (Backup.swift)
        // quitting while reading views are being made isn't the app stopping (ConversionGuard)
        #if os(macOS)
        let quit = NSApplication.willTerminateNotification
        #else
        let quit = UIApplication.willTerminateNotification
        #endif
        NotificationCenter.default.addObserver(forName: quit, object: nil, queue: nil) { _ in ConversionGuard.shared.quitting() }
    }

    // MARK: - Reading the library

    /// Full refresh: list plus sidebar data (collections, tags, counts). Call after the library changes.
    func reload() {
        reloadList()
        collections = lib.collections()
        tags = lib.tags()
        loadSmartFolders()
        paperUpdates = lib.allPaperUpdates()
        let damaged = lib.logProblems()
        if damaged != logProblems { logProblems = damaged }
        // papers whose details weren't found (kept in the library: also from before a relaunch, or
        // another device), and those of adds going on here as they are
        var problems = lib.addProblems()
        for (id, p) in addProblems where addTasks[id] != nil { problems[id] = p }
        if problems != addProblems { addProblems = problems }
        let requests = lib.pendingReadingViewRemakes()
        if requests != pendingRemakes { pendingRemakes = requests }
        #if os(macOS)
        handleRemakes()
        #endif
        let every = lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
        counts = (every.count, every.filter(\.starred).count, every.filter(\.mustRead).count, every.filter { !$0.read }.count)
        trashed = lib.trashedPapers()
        updateReviewCount()
        #if os(iOS)
        publishSafariIndex()   // what the Safari extension answers "in your library?" from
        publishWidgetLibrary() // what a Home Screen widget shows (WidgetPublish.swift)
        #else
        BibFiles.shared.libraryChanged(self)   // .bib files kept updated (BibFiles.swift)
        #endif
        publishSpotlight()   // the papers' titles, authors, journals and years in Spotlight (SpotlightIndex.swift)
        NotesFolder.shared.libraryChanged(self)   // the notes folder, if one is kept (NotesFolder.swift)
    }

    /// A highlight or note was saved, changed or deleted here: only what shows annotations is
    /// refreshed (the list, for its highlight counts and the Highlighted smart folder; the
    /// widget's note counts), not the collections, tags, counts and Safari index a full reload()
    /// reads from the whole library each time (on a large library, a pause after every highlight).
    func annotationsChanged() {
        objectWillChange.send()   // the readers and highlight lists ask for annotations afresh
        reloadList()
        updateReviewCount()
        #if os(iOS)
        widgetPublish?.cancel()
        widgetPublish = Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))   // a run of highlights: published once
            guard !Task.isCancelled else { return }
            self?.publishWidgetLibrary()
        }
        #else
        BibFiles.shared.libraryChanged(self)
        #endif
        NotesFolder.shared.libraryChanged(self)
    }

    /// Typing in the search field: wait for a short pause, then search off the main thread.
    /// Follows `Library.searchProgress` once a second while the index is being made after opening,
    /// then stops, and searches again so the results have every paper.
    private func watchSearchProgress() {
        let lib = self.lib
        Task { [weak self] in
            while true {
                let p = await Task.detached { lib.searchProgress() }.value
                guard let self else { return }
                self.searchProgress = p
                if p == nil {
                    if !self.query.trimmingCharacters(in: .whitespaces).isEmpty { self.reloadList() }
                    return
                }
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    private func scheduleSearch() {
        searchTask?.cancel()
        searchTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 150_000_000)
            guard !Task.isCancelled else { return }
            await self?.reloadList()
        }
    }

    /// Only the paper list (cheap): used for sidebar selection, sorting and search.
    func reloadList() {
        searchTask?.cancel()
        if source == .discover || source == .alerts || source == .trash || source == .review { return }
        let filter = currentFilter()
        let q = query.trimmingCharacters(in: .whitespaces)
        let lib = self.lib
        let sort = self.sort
        if case .smart(let sid) = source, let sf = smartFolder(sid) {
            let all = sf.papers(lib, sort: sort)
            if q.isEmpty { papers = all; snippets = [:]; return }
            // searched among the folder's papers, not the library's best 300 filtered after
            let hits = (try? lib.searchAmong(query: q, limit: 300, ids: all.map(\.id))) ?? []
            papers = hits.map(\.paper)
            snippets = Dictionary(hits.map { ($0.paper.id, $0.snippet) }, uniquingKeysWith: { a, _ in a })
            return
        }
        if q.isEmpty {
            papers = lib.papers(filter: filter, sort: sort)
            snippets = [:]
            return
        }
        let filtered = !(filter.collection == nil && filter.tag == nil && !filter.starredOnly && !filter.unreadOnly && !filter.mustReadOnly)
        searchTask = Task { [weak self] in
            let result = await Task.detached { () -> ([Paper], [String: String]) in
                // a collection, tag or list: searched among its papers (filtering the library's
                // best 300 after missed matches that ranked lower)
                let kept = filtered
                    ? ((try? lib.searchAmong(query: q, limit: 300, ids: lib.papers(filter: filter, sort: sort).map(\.id))) ?? [])
                    : ((try? lib.search(query: q, limit: 300)) ?? [])
                return (kept.map(\.paper), Dictionary(kept.map { ($0.paper.id, $0.snippet) }, uniquingKeysWith: { a, _ in a }))
            }.value
            guard !Task.isCancelled, let self, self.query.trimmingCharacters(in: .whitespaces) == q else { return }
            self.papers = result.0
            self.snippets = result.1
            RecentSearches.shared.searched(q, found: result.0.count)
        }
    }

    private func currentFilter() -> PaperFilter {
        var filter = PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false)
        switch source {
        case .all: break
        case .starred: filter.starredOnly = true
        case .mustRead: filter.mustReadOnly = true
        case .unread: filter.unreadOnly = true
        case .discover, .alerts, .trash, .review: break
        case .collection(let id): filter.collection = id
        case .tag(let t): filter.tag = t
        case .smart: break
        }
        return filter
    }

    var sourceTitle: String {
        switch source {
        case .all: return "All Papers"
        case .starred: return "Starred"
        case .mustRead: return "Must Read"
        case .unread: return "Unread"
        case .discover: return "Discover"
        case .alerts: return "New for You"
        case .trash: return "Recently Deleted"
        case .review: return "Review"
        case .collection(let id): return collections.first { $0.id == id }?.name ?? "Collection"
        case .tag(let t): return "#\(t)"
        case .smart(let id): return smartFolder(id)?.name ?? "Smart Folder"
        }
    }

    /// Picks up changes written by agents (lunta-mcp) or synced from other devices while the app is open:
    /// checks the change logs' sizes every few seconds and reloads only when one grew.
    func watchForOutsideChanges() {
        let ops = libraryURL.appendingPathComponent("ops")
        var last: [String: Int] = [:]
        Timer.scheduledTimer(withTimeInterval: 3, repeats: true) { [weak self] _ in
            var now: [String: Int] = [:]
            for f in (try? FileManager.default.contentsOfDirectory(at: ops, includingPropertiesForKeys: [.fileSizeKey])) ?? [] {
                now[f.lastPathComponent] = (try? f.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            }
            guard now != last else { return }
            let first = last.isEmpty
            last = now
            if !first { Task { @MainActor in self?.refreshFromDisk() } }
        }
    }

    private func refreshFromDisk() {
        if (try? lib.refresh()) == true { reload() }
    }

    func refresh() {
        downloadSmallFiles()
        if (try? lib.refresh()) == true { reload() }
    }

    /// iCloud: fetch change logs and full texts eagerly (small); PDFs and reading views on demand.
    /// Off the main thread: it lists every paper's folder, and listing an iCloud folder can hang
    /// while iCloud is busy (which froze the whole app, quitting included).
    private func downloadSmallFiles() {
        guard inCloud, !scanningPlaceholders else { return }
        scanningPlaceholders = true
        let lib = self.lib
        Task.detached(priority: .utility) { [weak self] in
            for p in lib.pendingDownloads() where p.contains("/ops/") || p.hasSuffix(".fulltext.txt.icloud") {
                CloudLibrary.startDownload(CloudLibrary.realURL(forPlaceholder: p))
            }
            // the change logs already here: ask for iCloud's newest version too (iOS is slow to
            // replace a file it has; a no-op when it's current)
            if let root = await self?.libraryURL {
                let ops = root.appendingPathComponent("ops")
                for f in (try? FileManager.default.contentsOfDirectory(at: ops, includingPropertiesForKeys: nil)) ?? [] where f.pathExtension == "jsonl" {
                    CloudLibrary.startDownload(f)
                }
            }
            await MainActor.run { self?.scanningPlaceholders = false }
        }
    }
    private var scanningPlaceholders = false

    /// What getting a paper's file gave.
    enum FileFetch {
        case ready(URL)
        /// The paper has no such file.
        case missing
        /// It's in iCloud or Google Drive and couldn't be downloaded: why, for the user.
        case failed(String)
    }

    /// Makes sure a paper's file is on this device: downloaded from iCloud, or from Google Drive
    /// for a library synced on demand. Every place that reads a paper's file goes through here
    /// (or `ensureLocal`).
    func fetchFile(_ id: String, _ kind: FileKind) async -> FileFetch {
        guard lib.fileStatus(id: id, kind: kind) != .missing else { return .missing }
        let url = URL(fileURLWithPath: lib.expectedFilePath(id: id, kind: kind))
        if onDemand != nil, kind == .pdf || kind == .epub || kind == .audio { DriveLibrarySync.used(id) }
        if let drive = onDemand, !FileManager.default.fileExists(atPath: url.path) {
            if let problem = await drive.fetch(id, [kind]) { return .failed(problem) }
            return FileManager.default.fileExists(atPath: url.path) ? .ready(url) : .failed(DriveLibrarySync.notInDrive)
        }
        if !inCloud { return .ready(url) }
        guard await CloudLibrary.download(url) else { return .failed("It couldn’t be downloaded from iCloud. Check that you’re online, then try again.") }
        // reading views and full texts can be remade on another device (e.g. figures added): if
        // iCloud has a newer version than the copy here, wait briefly for it
        if kind == .epub || kind == .fulltext { await CloudLibrary.freshen(url) }
        return .ready(url)
    }

    /// `fetchFile`, for callers that only need the file or nothing.
    func ensureLocal(_ id: String, _ kind: FileKind) async -> URL? {
        if case .ready(let u) = await fetchFile(id, kind) { return u }
        return nil
    }

    /// True if the file still has to come down from iCloud or Google Drive (for "Downloading…" messages).
    func needsDownload(_ id: String, _ kind: FileKind) -> Bool {
        if onDemand != nil { return lib.fileStatus(id: id, kind: kind) == .inCloud }
        guard inCloud, lib.fileStatus(id: id, kind: kind) != .missing else { return false }
        return !CloudLibrary.isDownloaded(URL(fileURLWithPath: lib.expectedFilePath(id: id, kind: kind)))
    }

    /// Where files that aren't here yet come from: "iCloud" or "Google Drive".
    var downloadSource: String { onDemand != nil ? "Google Drive" : "iCloud" }

    /// A library synced on demand: the file is in Google Drive and not on this device.
    func isRemoteOnly(_ id: String, _ kind: FileKind) -> Bool {
        onDemand != nil && remoteOnly.contains("\(id)/\(kind.fileName)")
    }

    /// A library synced on demand: which of the paper's PDF, reading view and narration are only in Google Drive.
    func inDrive(_ id: String) -> Set<FileKind> {
        guard onDemand != nil, !remoteOnly.isEmpty else { return [] }
        return Set([FileKind.pdf, .epub, .audio].filter { remoteOnly.contains("\(id)/\($0.fileName)") })
    }

    /// Download (a library synced on demand): the paper's files, for reading offline.
    func download(_ id: String) async {
        guard let drive = onDemand else { return }
        let title = paper(id)?.meta.title ?? ""
        status = "Downloading “\(title.count > 50 ? String(title.prefix(47)) + "…" : title)” from Google Drive…"
        let problem = await drive.fetch(id, [])
        status = nil
        if let problem { errorMessage = problem }
    }

    /// Remove Download (a library synced on demand): frees the space; the files stay in Google Drive.
    func removeDownload(_ id: String) async {
        guard let drive = onDemand else { return }
        if let message = await drive.removeDownload(id) { errorMessage = message }
    }

    /// A library synced on demand: some of the paper's files (PDF, reading view, narration) are only in Google Drive.
    func hasRemoteOnly(_ id: String) -> Bool {
        onDemand != nil && [FileKind.pdf, .epub, .audio].contains { remoteOnly.contains("\(id)/\($0.fileName)") }
    }

    /// A library synced on demand: the paper's PDF, reading view or narration is on this device (can be removed).
    func hasDownload(_ id: String) -> Bool {
        guard onDemand != nil, DriveLibrarySync.onDemand else { return false }
        return [FileKind.pdf, .epub, .audio].contains { lib.fileStatus(id: id, kind: $0) == .local }
    }

    /// Adds full texts to the search index a few papers at a time (files may first have to
    /// download from iCloud), without blocking the app.
    func indexFullTextInBackground() {
        let lib = self.lib
        let cloud = inCloud
        Task.detached(priority: .utility) {
            if cloud {
                // ask iCloud for all full texts up front; they are small
                for p in lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added) {
                    let u = URL(fileURLWithPath: lib.expectedFilePath(id: p.id, kind: .fulltext))
                    if FileManager.default.fileExists(atPath: u.path) && !CloudLibrary.isDownloaded(u) { CloudLibrary.startDownload(u) }
                }
            }
            while let n = try? lib.indexFulltext(max: 10), n > 0 {}
        }
    }

    func paper(_ id: String) -> Paper? { lib.paper(id: id) }

    func fileURL(_ id: String, _ kind: FileKind) -> URL? {
        lib.filePath(id: id, kind: kind).map { URL(fileURLWithPath: $0) }
    }

    // MARK: - Editing

    /// Saves edited details (`undo`: where Edit Details is undone; LibraryUndo.swift).
    func updateMeta(_ id: String, _ meta: PaperMeta, undo: UndoManager? = nil) {
        let before = paper(id)?.meta
        do { try lib.updateMeta(id: id, meta: meta) } catch { errorMessage = error.readable; reload(); return }
        reload()
        if let before, before != meta {
            registerUndo(undo, "Edit Details") { m in m.updateMeta(id, before, undo: undo) }
        }
    }

    // (`undo`, here and below: where the edit is undone, LibraryUndo.swift; nil, as on the Mac: nowhere)
    func toggleStar(_ p: Paper, undo: UndoManager? = nil) { setStarred([p.id], !p.starred, undo: undo) }
    func setStarred(_ ids: [String], _ on: Bool, undo: UndoManager? = nil) {
        guard !ids.isEmpty else { return }
        setFlag(ids, on, name: Self.undoName(on ? "Star" : "Unstar", ids.count), undo: undo,
                get: \.starred, set: { try $0.setStarred(id: $1, starred: $2) })
    }
    func setRead(_ p: Paper, _ read: Bool, undo: UndoManager? = nil) { setRead([p.id], read, undo: undo) }
    func setRead(_ ids: [String], _ read: Bool, undo: UndoManager? = nil) {
        guard !ids.isEmpty else { return }
        editReading(ids, name: Self.undoName("Mark", ids.count, read ? "as Read" : "as Unread"), undo: undo) { try $0.setRead(id: $1, read: read) }
    }
    /// On (marking them unread) or off the Must Read list.
    func setMustRead(_ ids: [String], _ on: Bool, undo: UndoManager? = nil) {
        guard !ids.isEmpty else { return }
        editReading(ids, name: on ? Self.undoName("Add", ids.count, "to Must Read") : Self.undoName("Remove", ids.count, "from Must Read"),
                    undo: undo) { try $0.setMustRead(id: $1, mustRead: on) }
    }
    func toggleMustRead(_ p: Paper, undo: UndoManager? = nil) { setMustRead([p.id], !p.mustRead, undo: undo) }
    /// Keep Away from AI, on every device (a confidential paper, such as a manuscript under
    /// review): no AI model is given any of it (Claude, ChatGPT, Lunta's model on the device) and
    /// AI agents don't see it, nor Spotlight, Siri, Handoff or the widget.
    func setKeepFromAI(_ ids: [String], _ on: Bool, undo: UndoManager? = nil) {
        guard !ids.isEmpty else { return }
        setFlag(ids, on, name: on ? Self.undoName("Keep", ids.count, "Away from AI") : Self.undoName("Stop Keeping", ids.count, "Away from AI"),
                undo: undo, get: \.keepFromAi, set: { try $0.setKeepFromAi(id: $1, keep: $2) })
    }
    func toggleKeepFromAI(_ p: Paper, undo: UndoManager? = nil) { setKeepFromAI([p.id], !p.keepFromAi, undo: undo) }
    /// Keep Away from AI is on for this paper (false for an id not in the library).
    func keptFromAI(_ id: String) -> Bool { paper(id)?.keepFromAi == true }
    /// Opening a paper marks it read, but keeps it on the Must Read list.
    func markOpened(_ p: Paper) { if !p.read { try? lib.markOpened(id: p.id); reload() } }
    /// Moves papers to Recently Deleted (on every device); Undo puts them back.
    func delete(_ ids: [String], undo: UndoManager? = nil) {
        let gone = ids.filter { paper($0) != nil }
        for id in gone { try? lib.deletePaper(id: id) }
        reload()
        guard !gone.isEmpty else { return }
        let name = Self.undoName("Delete", gone.count)
        registerUndo(undo, name) { m in
            m.putBack(gone)
            m.registerUndo(undo, name) { m in m.delete(gone, undo: undo) }
        }
    }
    func setTag(_ p: Paper, _ tag: String, _ on: Bool) { try? lib.setTag(id: p.id, tag: tag, present: on); reload() }

    func newCollection(_ name: String) {
        guard !name.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        _ = try? lib.createCollection(name: name, parent: nil)
        reload()
    }

    func setMembership(_ ids: [String], collection: String, _ on: Bool, undo: UndoManager? = nil) {
        let name = collections.first { $0.id == collection }?.name ?? "Folder"
        setFlag(ids, on, name: on ? Self.undoName("Add", ids.count, "to “\(name)”") : Self.undoName("Remove", ids.count, "from “\(name)”"),
                undo: undo, get: { $0.collections.contains(collection) },
                set: { try $0.setMembership(collection: collection, paper: $1, present: $2) })
    }

    func citation(_ id: String, _ style: CitationStyle) -> String { lib.citation(id: id, style: style) ?? "" }
    /// Several papers' references in one style, a blank line apart.
    func citations(_ ids: [String], _ style: CitationStyle) -> String {
        ids.map { citation($0, style) }.filter { !$0.isEmpty }.joined(separator: "\n\n")
    }
    func bibtex(_ ids: [String]) -> String { lib.exportBibtex(ids: ids) }
    func ris(_ ids: [String]) -> String { lib.exportRis(ids: ids) }

    // MARK: - Adding papers

    /// Why a paper added by `startAdd` has no details (they couldn't be found): shown on its row
    /// and page with Retry. The paper stays as it was put in (its id as its title).
    @Published var addProblems: [String: String] = [:]
    /// What each paper being added (or that couldn't be) was added by: for Retry.
    private var addRequests: [String: AddRequest] = [:]
    /// The background part of each add (`finishAdd`): its result is the paper's id then.
    private var addTasks: [String: Task<String?, Never>] = [:]
    struct AddRequest { let input: String; let known: PaperMeta?; let findPDF: Bool }

    /// Adds a paper by DOI, link, PMCID, PubMed or arXiv id and returns its id at once: it is in
    /// the list, and can be opened, before anything is looked up (`Library.startAdd`: the id, a
    /// search result's details in `known`). Its details, reading view (an open XML version) and,
    /// without one, a legal open-access PDF and the reading view from it come in the background
    /// (`finishAdd`), its row and page saying which (`preparing`); a reader that has it open shows
    /// the PDF when it is in and offers the reading view when it is made. A paper already in the
    /// library is given at once. A web page is put in by its address and a title as typed, the
    /// same way (the page read, the paper found by its title, after). `known` fills in what the
    /// lookup misses (arXiv DOIs, which Crossref doesn't know). The library keeps the add marked
    /// until it is done, so it goes on if the app is closed first (`resumeAdds`).
    func startAdd(_ input: String, known: PaperMeta? = nil, findPDF: Bool = true) async -> String? {
        let input = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !input.isEmpty else { return nil }
        let lib = self.lib, t0 = Date()
        guard let start = try? await Task.detached(priority: .userInitiated, operation: { try lib.startAdd(input: input, known: known) }).value else {
            return await addLookingUp(input, known: known, findPDF: findPDF)
        }
        let id = start.paper.id
        if start.existing {
            // added before, or being added now: open that one
            return id
        }
        addRequests[id] = AddRequest(input: input, known: known, findPDF: findPDF)
        preparing[id] = "Finding the details…"
        reload()
        addTasks[id] = Task { await self.finishAdd(id) }
        NSLog("Lunta: add %@: in the library in %.0f ms", input, Date().timeIntervalSince(t0) * 1000)
        return id
    }

    /// Adds a paper (as `startAdd`) and returns its id when its details, PDF and reading view are
    /// in (or couldn't be found): adding many at once (New for You's Add All, a reference list).
    @discardableResult
    func add(_ input: String, known: PaperMeta? = nil, findPDF: Bool = true) async -> String? {
        guard let id = await startAdd(input, known: known, findPDF: findPDF) else { return nil }
        guard let task = addTasks[id] else { return id }
        return await task.value
    }

    /// The paper's id when its background add (`finishAdd`) is done (another id if it turned out
    /// to be in the library already); at once when none is running.
    func addFinished(_ id: String) async -> String? {
        guard let task = addTasks[id] else { return lib.paper(id: id) == nil ? nil : id }
        return await task.value
    }

    /// Retry on a paper whose details couldn't be found: the background part of adding it again.
    func retryAdd(_ id: String) {
        guard addTasks[id] == nil, let p = lib.paper(id: id) else { return }
        if addRequests[id] == nil {
            // (added before the app was last opened: by what it was added by, else by what it has)
            let m = p.meta
            let kept = lib.pendingAdd(id: id)?.input ?? ""
            let input = kept.isEmpty ? [m.doi, m.arxiv.isEmpty ? "" : "arXiv:\(m.arxiv)", m.pmcid, m.pmid.isEmpty ? "" : "PMID: \(m.pmid)", m.url].first { !$0.isEmpty } ?? m.title : kept
            addRequests[id] = AddRequest(input: input, known: nil, findPDF: true)
        }
        if let req = addRequests[id] { try? lib.setAdding(id: id, input: req.input) }
        addProblems[id] = nil
        preparing[id] = "Finding the details…"
        addTasks[id] = Task { await self.finishAdd(id) }
    }

    /// At launch: adds the app was closed in the middle of go on (`Library.addsToResume`: this
    /// device's, and another's it left for more than ten minutes).
    func resumeAdds() {
        #if DEBUG
        if LibraryModel.addStub == nil, ProcessInfo.processInfo.arguments.contains("-uiTestFixture") { return }
        #endif
        for a in lib.addsToResume() where addTasks[a.paperId] == nil {
            addRequests[a.paperId] = AddRequest(input: a.input, known: nil, findPDF: true)
            preparing[a.paperId] = "Finding the details…"
            addTasks[a.paperId] = Task { await self.finishAdd(a.paperId) }
            NSLog("Lunta: add %@: going on from before", a.input)
        }
    }

    /// The background part of adding (`finishingAdd`); the library's mark of the add goes when it
    /// is done, or keeps why its details couldn't be found (Retry after a relaunch too). It goes on
    /// for a while when the app goes to the background (iPhone, iPad); cut short, it goes on at
    /// the next launch (`resumeAdds`).
    private func finishAdd(_ id: String) async -> String? {
        let running = KeepsRunning("Adding a paper")
        defer { addTasks[id] = nil; running.end() }
        let now = await finishingAdd(id)
        let pid = now ?? id
        if lib.paper(id: pid) != nil { try? lib.addDone(id: pid, problem: addProblems[pid]) }
        return now
    }

    /// The background part of adding a paper `startAdd` put in: its details looked up while the
    /// reading view is made from an open XML version (the details first: its title and authors fill
    /// in as soon as they are found), then, without one, a free PDF (`findPDF`: readable from then
    /// on) and the reading view made from it. Returns the paper's id (another one when the details
    /// show it was in the library by another of its ids, `Library.fillIn`).
    private func finishingAdd(_ id: String) async -> String? {
        guard let req = addRequests[id] else { return id }
        var input = req.input
        let lib = self.lib
        if isWebLink(input: input) {
            // a web page: read, its details and reading view from it; a page that declares a DOI goes on as that paper
            switch await finishWebAdd(id, url: input) {
            case .done(let pid): return pid
            case .failed(let why):
                preparing[id] = nil
                addProblems[id] = why
                return id
            case .paper(let by): input = by
            }
        } else if !inputHasIdentifier(input: input) {
            // a title: its paper at Crossref, then as that paper
            preparing[id] = "Finding the paper…"
            let typed = input
            let found = await Task.detached(priority: .userInitiated) { () -> Result<ReferenceIds?, Error> in
                #if DEBUG
                if LibraryModel.addStub != nil { return .success(nil) }
                #endif
                return Result { try resolveReference(text: typed) }
            }.value
            switch found {
            case .success(let ids?) where !ids.doi.isEmpty || !ids.arxiv.isEmpty:
                input = ids.doi.isEmpty ? "arXiv:\(ids.arxiv)" : ids.doi
                preparing[id] = "Finding the details…"
            case .success:
                preparing[id] = nil
                addProblems[id] = "Couldn’t find a paper titled “\(typed)”. Add it by its DOI or a link to it, or check the title."
                return id
            case .failure(let e):
                preparing[id] = nil
                addProblems[id] = "Couldn’t look up “\(typed)”: \(e.readable)"
                return id
            }
        }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-add-\(UUID())")
        defer { try? FileManager.default.removeItem(at: tmp) }
        let started = Date()
        let lookup = input
        // the reading view needs none of the details: made while they are looked up
        let conversion = Task.detached(priority: .userInitiated) { () -> Converted? in
            #if DEBUG
            if let stub = LibraryModel.addStub { return await stub.readingView(lookup) }
            #endif
            guard let r = try? await Paper2Epub.convert(lookup, into: tmp), let epub = try? Data(contentsOf: r.file) else { return nil }
            return Converted(epub: epub, text: r.fulltext, meta: Self.meta(from: r))
        }
        let looked = await Task.detached(priority: .userInitiated) { () -> PaperMeta? in
            #if DEBUG
            if let stub = LibraryModel.addStub { return await stub.details(lookup) }
            #endif
            return try? resolveMetadata(input: lookup)
        }.value
        var m = looked ?? .empty
        var conv: Converted?
        var convDone = false
        if m.title.isEmpty {
            conv = await conversion.value; convDone = true
            if let c = conv {
                if m.doi.isEmpty { m = c.meta } else {
                    m.title = c.meta.title
                    if m.authors.isEmpty { m.authors = c.meta.authors }
                }
            }
        }
        Self.fill(&m, from: req.known)
        guard !m.title.isEmpty || !m.doi.isEmpty else {
            preparing[id] = nil
            addProblems[id] = "Couldn’t find the details of “\(input)”. Check the DOI or link, or try again when you’re online."
            NSLog("Lunta: add %@: no details (%.1f s)", input, Date().timeIntervalSince(started))
            return id
        }
        var pid = id
        let details = m
        if let now = try? await Task.detached(operation: { try lib.fillIn(id: id, meta: details) }).value {
            pid = now
        }
        if pid != id {
            // it was in the library already (by another of its ids): that one it is
            preparing[id] = nil
            addRequests[id] = nil
            paperMoved(id, to: pid)
        }
        NSLog("Lunta: add %@: details in %.1f s", input, Date().timeIntervalSince(started))
        defer { preparing[pid] = nil; addRequests[pid] = nil }
        // an open XML version that isn't made in 3 s: a free PDF meanwhile, readable while it is made
        var pdfMeanwhile: Task<Bool, Never>?
        var pdfLookedFor = false
        if !convDone {
            preparing[pid] = "Making the reading view…"
            reload()
            if req.findPDF {
                pdfMeanwhile = Task { [weak self] in
                    try? await Task.sleep(for: .seconds(3))
                    guard let self, !Task.isCancelled else { return false }
                    await self.pdfWhileAdding(pid)
                    if self.preparing[pid] != nil { self.preparing[pid] = "Making the reading view…" }
                    return true
                }
            }
            conv = await conversion.value
            // (made: the PDF search goes on by itself, if it started; not made: it is waited for)
            pdfMeanwhile?.cancel()
            if conv == nil { pdfLookedFor = await pdfMeanwhile?.value ?? false }
        }
        if let c = conv, lib.paper(id: pid)?.hasEpub == false {
            try? await Task.detached {
                try lib.attachFile(id: pid, kind: .epub, data: c.epub)
                try lib.attachFile(id: pid, kind: .fulltext, data: Data(c.text.utf8))
            }.value
            reload()
            NSLog("Lunta: add %@: reading view in %.1f s", input, Date().timeIntervalSince(started))
            NotificationCenter.default.post(name: .luntaReadingViewMade, object: pid)
            return pid
        }
        reload()
        // no open XML version: a legal open-access PDF, and the reading view from it
        guard let added = lib.paper(id: pid) else { return pid }
        if added.hasPdf, !added.hasEpub {
            // (found meanwhile): the reading view from it
            preparing[pid] = "Making the reading view…"
            await makeReadingView(pid)
            reload()
            return pid
        }
        if req.findPDF, !pdfLookedFor, !added.hasPdf, !added.meta.doi.isEmpty || !added.meta.arxiv.isEmpty || !added.meta.pmcid.isEmpty {
            if await self.findPDF(pid) != nil {
                NSLog("Lunta: add %@: PDF and reading view in %.1f s", input, Date().timeIntervalSince(started))
                return pid
            }
        }
        if !added.hasPdf { status = "Added “\(added.meta.title)” (no open full text found)" }
        return pid
    }

    /// A free PDF for a paper being added, while its reading view is still being made: in, and
    /// shown by a reader that has the paper open (`luntaPDFArrived`).
    private func pdfWhileAdding(_ id: String) async {
        guard let p = lib.paper(id: id), !p.hasPdf, !p.meta.doi.isEmpty || !p.meta.arxiv.isEmpty || !p.meta.pmcid.isEmpty else { return }
        preparing[id] = "Finding the PDF…"
        let lib = self.lib
        let found = await Task.detached(priority: .userInitiated) { () -> Bool in
            #if DEBUG
            if let stub = LibraryModel.addStub {
                guard let data = await stub.pdf(id) else { return false }
                return (try? lib.attachFile(id: id, kind: .pdf, data: data)) != nil
            }
            #endif
            return ((try? lib.findPdf(id: id)) ?? nil) != nil
        }.value
        reload()
        if found, lib.paper(id: id)?.hasPdf == true { NotificationCenter.default.post(name: .luntaPDFArrived, object: id) }
    }

    /// Papers just added that turned out to be in the library already, by another of their ids
    /// (the one added is gone): its id → the paper's. Readers and pages of the one added follow
    /// (`currentID`, `FollowsMovedPaper`).
    @Published private(set) var movedPapers: [String: String] = [:]

    /// The paper's id now: another one when it was merged into a paper already in the library.
    func currentID(_ id: String) -> String {
        var now = id, seen: Set<String> = [id]
        while let next = movedPapers[now], seen.insert(next).inserted { now = next }
        return now
    }

    /// A paper being added turned out to be `to`: it goes, readers, pages and selections of it
    /// open `to` (`luntaPaperMoved`).
    private func paperMoved(_ id: String, to: String) {
        movedPapers[id] = to
        addProblems[id] = nil
        preparing[id] = nil
        NotificationCenter.default.post(name: .luntaPaperMoved, object: id, userInfo: ["to": to])
    }

    enum WebAdd { case done(String), failed(String), paper(String) }

    /// A web page `startAdd` put in by its address: read (a robot check or cookie wall is an error
    /// naming the site: Retry), its details and reading view from it. A page that declares a DOI
    /// goes on as that paper (`.paper`); a page in the library already (by its address) is that
    /// one.
    private func finishWebAdd(_ id: String, url: String) async -> WebAdd {
        let host = URL(string: url)?.host?.replacingOccurrences(of: "www.", with: "") ?? url
        preparing[id] = "Reading \(host)…"
        let page: LuntaCore.WebPage
        do {
            #if DEBUG
            if LibraryModel.addStub != nil { throw ConversionError.message("\(host) can't be read in UI tests.") }
            #endif
            page = try await Task.detached(priority: .userInitiated) { try fetchWebPage(url: url) }.value
        } catch { return .failed(error.readable) }
        let lib = self.lib
        if !page.scholarlyId.isEmpty {
            // the page is a paper's: added as that paper, its address kept as its link
            var m = PaperMeta.empty
            m.title = page.scholarlyId
            m.url = lib.paper(id: id)?.meta.url ?? url
            try? lib.updateMeta(id: id, meta: m)
            try? lib.setAdding(id: id, input: page.scholarlyId)
            addRequests[id] = addRequests[id].map { AddRequest(input: page.scholarlyId, known: $0.known, findPDF: $0.findPDF) }
            preparing[id] = "Finding the details…"
            reload()
            return .paper(page.scholarlyId)
        }
        if let there = lib.findByUrl(url: page.url), there.id != id {
            // in the library already by its address (redirected to it, or its canonical one)
            try? lib.deletePaperNow(id: id)
            paperMoved(id, to: there.id)
            reload()
            return .done(there.id)
        }
        var m = page.meta
        if m.title.isEmpty { m.title = lib.paper(id: id)?.meta.title ?? page.url }
        let details = m
        let pid = (try? await Task.detached { try lib.fillIn(id: id, meta: details) }.value) ?? id
        reload()
        defer { preparing[pid] = nil; addRequests[pid] = nil }
        guard page.article.problem.isEmpty else {
            status = "Added “\(m.title)” as a web page (too little text for a reading view)"
            return .done(pid)
        }
        preparing[pid] = "Making the reading view…"
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-web-\(UUID())")
        defer { try? FileManager.default.removeItem(at: tmp) }
        let chapters: [Paper2Epub.WebChapter] = page.article.chapters.map { c in
            (title: c.title, html: c.html, headings: c.headings.map { (level: Int($0.level), id: $0.id, title: $0.title) })
        }
        if let r = try? await Paper2Epub.convert(webPage: chapters, imageURLs: page.article.images, title: m.title, authors: m.authors,
                                                 date: m.date, site: m.journal, url: page.url, into: tmp),
           let epub = try? Data(contentsOf: r.file) {
            let text = r.fulltext
            // (a page in the library already keeps the reading view it has)
            _ = try? await Task.detached { try lib.addMissingFiles(id: pid, pdf: nil, epub: epub, fulltext: text) }.value
            reload()
            NotificationCenter.default.post(name: .luntaReadingViewMade, object: pid)
        } else {
            status = "Added “\(m.title)” as a web page (no reading view could be made)"
        }
        return .done(pid)
    }

    /// A reading view made while adding: the book, its text, and the details it read.
    struct Converted: Sendable { let epub: Data; let text: String; let meta: PaperMeta }

    #if DEBUG
    /// UI tests (`-uiTestSlowAdd`, iOS/UITestFixture.swift): adding without the network, each
    /// step taking its time, to check what the paper's page shows meanwhile.
    struct AddStub: Sendable {
        var details: @Sendable (String) async -> PaperMeta?
        var readingView: @Sendable (String) async -> Converted?
        var pdf: @Sendable (String) async -> Data?
    }
    nonisolated(unsafe) static var addStub: AddStub?
    #endif

    /// The old way, for what `Library.startAdd` can't put in at once (a web page, an input naming no
    /// paper): the details looked up first, then the paper is in the list and its reading view and
    /// PDF follow (as `finishAdd`). Returns when all of that is done.
    private func addLookingUp(_ input: String, known: PaperMeta?, findPDF: Bool) async -> String? {
        let input = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !input.isEmpty else { return nil }
        // a plain web page or blog post (a page that declares a DOI is added as that paper);
        // a page that couldn't be read goes on as a link to an article
        var webError: String?
        if known == nil, isWebLink(input: input) {
            switch await addWebPage(input) {
            case .success(let id): return id
            case .failure(let e): webError = e.readable
            }
        }
        status = "Adding \(input)…"
        defer { status = nil }
        let lib = self.lib
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-add-\(UUID())")
        defer { try? FileManager.default.removeItem(at: tmp) }
        // the reading view needs none of the details: made while they are looked up
        let conversion = Task.detached(priority: .userInitiated) { try? await Paper2Epub.convert(input, into: tmp) }
        let meta = await Task.detached(priority: .userInitiated) { try? resolveMetadata(input: input) }.value
        // in the list at once, with the details found
        var shown: String?
        if var m = meta {
            Self.fill(&m, from: known)
            if !m.title.isEmpty {
                let early = m
                shown = try? await Task.detached { try lib.addPaper(meta: early, pdf: nil, epub: nil, fulltext: nil) }.value.id
                if let id = shown {
                    preparing[id] = "Making the reading view…"
                    reload()
                }
            }
        }
        defer { if let id = shown { preparing[id] = nil } }
        let conv = await conversion.value
        do {
            var m = meta ?? Self.meta(from: conv)
            if m.title.isEmpty, let c = conv { m = Self.meta(from: c) }
            Self.fill(&m, from: known)
            guard !m.title.isEmpty || !m.doi.isEmpty else {
                errorMessage = "Couldn't find “\(input)”. Try a DOI or a link to the article." + (webError.map { "\n\($0)" } ?? "")
                return nil
            }
            let epub = conv.flatMap { try? Data(contentsOf: $0.file) }
            let added: Paper
            if let id = shown {
                // (added above with the same details: only the reading view to put in, if it has
                // none: the paper may have been in the library already, with its own and its highlights)
                if let epub {
                    let text = conv?.fulltext
                    _ = try await Task.detached { try lib.addMissingFiles(id: id, pdf: nil, epub: epub, fulltext: text) }.value
                }
                guard let p = lib.paper(id: id) else { return nil }
                added = p
            } else {
                let mm = m
                added = try await Task.detached { try lib.addPaper(meta: mm, pdf: nil, epub: epub, fulltext: conv?.fulltext) }.value
            }
            reload()
            if conv != nil, shown != nil { NotificationCenter.default.post(name: .luntaReadingViewMade, object: added.id) }
            if conv == nil {
                // no open XML version: a legal open-access PDF, and the reading view from it
                if findPDF, !added.hasPdf, !added.meta.doi.isEmpty || !added.meta.arxiv.isEmpty || !added.meta.pmcid.isEmpty {
                    status = "Finding a free PDF of “\(added.meta.title)”…"
                    if await self.findPDF(added.id) != nil { return added.id }
                }
                status = "Added “\(added.meta.title)” (no open full text found)"
            }
            return added.id
        } catch {
            errorMessage = error.readable
        }
        return nil
    }

    /// Fills what the lookup missed from what was already known about the paper.
    static func fill(_ m: inout PaperMeta, from k: PaperMeta?) {
        guard let k else { return }
        if m.title.isEmpty { m.title = k.title }
        if m.authors.isEmpty { m.authors = k.authors }
        if m.date.isEmpty { m.date = k.date }
        if m.journal.isEmpty { m.journal = k.journal }
        if m.doi.isEmpty { m.doi = k.doi }
        if m.pmid.isEmpty { m.pmid = k.pmid }
        if m.pmcid.isEmpty { m.pmcid = k.pmcid }
        if m.arxiv.isEmpty { m.arxiv = k.arxiv }
        if m.url.isEmpty { m.url = k.url }
        if m.abstractText.isEmpty { m.abstractText = k.abstractText }
    }

    /// Adds a web page or blog post by its address: its details read off the page by the core
    /// (title, authors, date, site; read today), its reading view from the main text the core
    /// picked out (Paper2EpubKit fetches the images and writes the book). `html`: the page as
    /// the browser has it (the Safari extension's Save); without it the core fetches the page
    /// once. A page that declares a DOI is added as that paper; one already in the library (same
    /// address) is kept. A page with too little text is added with its details only.
    func addWebPage(_ url: String, html: String? = nil) async -> Result<String, Error> {
        status = "Reading \(URL(string: url)?.host ?? url)…"
        defer { status = nil }
        let page: LuntaCore.WebPage
        do {
            if let html, !html.isEmpty {
                page = await Task.detached { readWebPage(html: html, url: url) }.value
            } else {
                page = try await Task.detached { try fetchWebPage(url: url) }.value
            }
        } catch { return .failure(error) }
        if !page.scholarlyId.isEmpty {
            if let id = await add(page.scholarlyId) { return .success(id) }
            return .failure(ConversionError.message(errorMessage ?? "Couldn't add \(page.scholarlyId)"))
        }
        if let p = lib.findByUrl(url: page.url), p.hasEpub { return .success(p.id) }
        var m = page.meta
        if m.title.isEmpty { m.title = page.url }
        var epub: Data?, text: String?
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-web-\(UUID())")
        defer { try? FileManager.default.removeItem(at: tmp) }
        if page.article.problem.isEmpty {
            status = "Making the reading view…"
            let chapters: [Paper2Epub.WebChapter] = page.article.chapters.map { c in
                (title: c.title, html: c.html, headings: c.headings.map { (level: Int($0.level), id: $0.id, title: $0.title) })
            }
            if let r = try? await Paper2Epub.convert(webPage: chapters, imageURLs: page.article.images, title: m.title, authors: m.authors,
                                                     date: m.date, site: m.journal, url: page.url, into: tmp) {
                epub = try? Data(contentsOf: r.file)
                text = r.fulltext
            }
        }
        let lib = self.lib, meta = m, e = epub, t = text
        do {
            let added = try await Task.detached { try lib.addPaper(meta: meta, pdf: nil, epub: e, fulltext: t) }.value
            reload()
            if e == nil { status = "Added “\(added.meta.title)” as a web page (\(page.article.problem.isEmpty ? "no reading view could be made" : "too little text for a reading view"))" }
            return .success(added.id)
        } catch { return .failure(error) }
    }

    /// Adds PDFs (dragged in or picked): matches them to existing papers by DOI, converts them for reading.
    /// What happened to each PDF added by dropping or File › Add PDF (shown as a summary card).
    struct AddOutcome: Identifiable, Equatable {
        /// `alreadyInLibrary`: the same PDF (byte for byte) is a paper's PDF already: nothing changed.
        /// `otherPDF`: the paper was in the library with another PDF and kept it (adding never
        /// replaces a PDF; the card offers Replace PDF…, which asks first).
        enum Kind { case added, attached, alreadyInLibrary, otherPDF, failed }
        let id = UUID()
        let file: String
        let kind: Kind
        let paperID: String?
        let title: String
        /// Highlights and notes from other apps in the PDF (Import Highlights from PDF, PDFMarks.swift).
        var marks = 0
        /// `otherPDF`: the PDF that was added, for Replace PDF….
        var replacement: Data? = nil

        /// The card's line under the title.
        var detail: String {
            switch kind {
            case .added: return "Added · \(file)"
            case .attached: return "PDF attached to a paper you already had"
            case .alreadyInLibrary: return "Already in your library"
            case .otherPDF: return "In your library with another PDF, which it keeps"
            case .failed: return file
            }
        }

        /// The results card's headline for these outcomes.
        static func headline(_ list: [AddOutcome]) -> String {
            let added = list.filter { $0.kind == .added || $0.kind == .attached }.count
            let had = list.filter { $0.kind == .alreadyInLibrary }.count
            let kept = list.filter { $0.kind == .otherPDF }.count
            let bad = list.filter { $0.kind == .failed }.count
            if had == 0 && kept == 0 && bad == 0 { return added == 1 ? "PDF added" : "\(added) PDFs added" }
            if added == 0 && kept == 0 && bad == 0 { return had == 1 ? "Already in your library" : "\(had) PDFs already in your library" }
            if added == 0 && had == 0 && bad == 0 { return kept == 1 ? "Already in your library with another PDF" : "\(kept) papers already have another PDF" }
            if added == 0 && had == 0 && kept == 0 { return "Couldn't add \(bad == 1 ? "the PDF" : "\(bad) PDFs")" }
            return [added > 0 ? "\(added) added" : nil, had > 0 ? "\(had) already in your library" : nil,
                    kept > 0 ? "\(kept) kept \(kept == 1 ? "its" : "their") own PDF" : nil,
                    bad > 0 ? "\(bad) couldn't be added" : nil].compactMap { $0 }.joined(separator: ", ")
        }
    }
    @Published var addOutcomes: [AddOutcome] = []
    /// A paper whose PDF's highlights from other apps are being reviewed for import (the Mac
    /// library window's sheet, from the Added card).
    @Published var pdfMarksRequest: PDFMarksRequest?
    /// A PDF just added on the iPhone or iPad with highlights from another app: the library asks
    /// whether to review them (PDFMarksOfferAlert).
    @Published var pdfMarksOffer: PDFMarksOffer?
    /// Replace PDF… from the Added card (a PDF added for a paper that kept another one): the
    /// library window asks first (ReplacePDFConfirm), saying what happens to the highlights.
    @Published var replacePDFRequest: PendingPDF?

    /// `privately`: Add Without Online Lookups (`addProtectedPDF`): each PDF a new paper, nothing
    /// about it looked up online, now or later, and kept away from AI when `keepFromAI`.
    @discardableResult
    func addPDFs(_ urls: [URL], privately: Bool = false, keepFromAI: Bool = true) async -> [AddOutcome] {
        var out: [AddOutcome] = []
        let started = Int64(Date().timeIntervalSince1970 * 1000) - 1000
        for (i, url) in urls.enumerated() {
            let name = url.lastPathComponent
            pdfStep = urls.count > 1 ? "PDF \(i + 1) of \(urls.count) · \(name)" : name
            status = "\(pdfStep): reading…"
            // read and searched for its DOI off the main thread (a large PDF takes a moment)
            let read = await Task.detached(priority: .userInitiated) { () -> (data: Data, doi: String?)? in
                guard let data = try? Data(contentsOf: url), data.starts(with: Array("%PDF".utf8)) else { return nil }
                return (data, Paper2Epub.doi(inPDF: data))
            }.value
            guard let (data, doi) = read else {
                out.append(AddOutcome(file: name, kind: .failed, paperID: nil, title: "Not a readable PDF"))
                continue
            }
            if privately {
                if let p = await addProtectedPDF(data, name: name, keepFromAI: keepFromAI) {
                    out.append(AddOutcome(file: name, kind: .added, paperID: p.id, title: p.meta.title))
                } else {
                    out.append(AddOutcome(file: name, kind: .failed, paperID: nil, title: "Couldn't add this PDF"))
                }
                continue
            }
            // dropped again (or added twice): the paper's own PDF, left as it is (never a
            // protected paper's: it is never joined with anything)
            if let doi, let existing = lib.findByDoiToAdd(doi: doi), existing.hasPdf, let have = fileURL(existing.id, .pdf),
               await Task.detached(operation: { Self.sameFile(have, data) }).value {
                out.append(AddOutcome(file: name, kind: .alreadyInLibrary, paperID: existing.id, title: existing.meta.title))
                continue
            }
            if let r = await addPDFKeeping(data, name: name, privately: privately, doi: .some(doi)) {
                let p = r.paper
                // a paper that has another PDF keeps it: the card offers Replace PDF…, which asks first
                if r.files?.keptOtherPdf == true {
                    out.append(AddOutcome(file: name, kind: .otherPDF, paperID: p.id, title: p.meta.title, replacement: data))
                    continue
                }
                if r.files?.samePdf == true {
                    out.append(AddOutcome(file: name, kind: .alreadyInLibrary, paperID: p.id, title: p.meta.title))
                    continue
                }
                // highlights made in another app: offered on the Added card, never imported unasked
                let marks = await Task.detached(priority: .utility) { Self.otherAppsMarks(in: data) }.value
                out.append(AddOutcome(file: name, kind: p.added >= started ? .added : .attached, paperID: p.id, title: p.meta.title, marks: marks))
            } else {
                out.append(AddOutcome(file: name, kind: .failed, paperID: nil, title: "Couldn't add this PDF"))
            }
        }
        pdfStep = ""
        status = nil
        reload()
        addOutcomes = out
        #if os(iOS)
        // (the Mac's Added card offers them; on the iPhone and iPad the library asks, PDFMarks.swift)
        if let o = out.first(where: { $0.marks > 0 && $0.paperID != nil }) {
            pdfMarksOffer = PDFMarksOffer(paperID: o.paperID!, title: o.title, count: o.marks)
        }
        #endif
        return out
    }

    /// Current file label for step-by-step status while adding PDFs.
    private var pdfStep = ""
    private func step(_ s: String) { if !pdfStep.isEmpty { status = "\(pdfStep): \(s)" } }

    /// Whether the file holds exactly these bytes (a file still in iCloud doesn't).
    nonisolated private static func sameFile(_ url: URL, _ data: Data) -> Bool {
        guard let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize, size == data.count else { return false }
        return (try? Data(contentsOf: url)) == data
    }

    /// Add Without Online Lookups: a new paper from the PDF alone, in one record that keeps it
    /// protected from the start on every device (`Library.addProtectedPaper`): nothing about it is
    /// looked up online, now or later, and it is never joined with a paper in the library (nor
    /// one added later with it). The reading view is made offline. `keepFromAI`: Keep Away from
    /// AI too (the on-device model doesn't read its first page either).
    func addProtectedPDF(_ data: Data, name: String, keepFromAI: Bool) async -> Paper? {
        let lib = self.lib
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-pdf-\(UUID())")
        try? FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmp) }
        let file = tmp.appendingPathComponent(name.hasSuffix(".pdf") ? name : name + ".pdf")
        try? data.write(to: file)
        step("making the reading view (offline)…")
        let conv = try? await Paper2Epub.$offline.withValue(true) { try await Paper2Epub.convert(file: file, into: tmp) }
        var meta = Self.meta(from: conv)
        if !keepFromAI, meta.authors.isEmpty || meta.title.isEmpty {
            step("reading the title and authors…")
            if let x = await PDFDetails.extract(fromPDF: data) {
                if !x.title.isEmpty, meta.title.isEmpty || meta.title.count < 15 { meta.title = x.title }
                if meta.authors.isEmpty { meta.authors = x.authors }
                if meta.journal.isEmpty { meta.journal = x.journal }
                if meta.date.isEmpty { meta.date = x.year }
                if meta.doi.isEmpty { meta.doi = x.doi }
            }
        }
        if meta.title.isEmpty { meta.title = (name as NSString).deletingPathExtension }
        step("saving…")
        let m = meta
        let epub = conv.flatMap { try? Data(contentsOf: $0.file) }
        let text = conv?.fulltext
        do {
            return try await Task.detached { try lib.addProtectedPaper(meta: m, pdf: data, epub: epub, fulltext: text, keepFromAi: keepFromAI, noLookups: true) }.value
        } catch {
            errorMessage = "Couldn't add “\(name)” without online lookups: \(error.readable)"
            return nil
        }
    }

    @discardableResult
    /// `privately`: no network lookups at all; the details come only from the PDF itself (Add
    /// Without Online Lookups uses `addProtectedPDF`).
    /// `known`: the PDF's DOI (or nil: none) when the caller has looked for it already.
    func addPDF(_ data: Data, name: String, privately: Bool = false, doi known: String?? = nil) async -> Paper? {
        await addPDFKeeping(data, name: name, privately: privately, doi: known)?.paper
    }

    /// `addPDF`, saying also what a paper already in the library got (`files`; nil for a new
    /// paper): only the files it lacked. A PDF it has stays (`keptOtherPdf` when it isn't this
    /// one), and so does its reading view; a missing reading view is made from the PDF it keeps,
    /// so PDF, reading view and text stay one set.
    func addPDFKeeping(_ data: Data, name: String, privately: Bool = false, doi known: String?? = nil) async -> (paper: Paper, files: MissingFiles?)? {
        let lib = self.lib
        let doi: String?
        if let known { doi = known } else { doi = await Task.detached(priority: .userInitiated) { Paper2Epub.doi(inPDF: data) }.value }
        if let doi, let existing = lib.findByDoiToAdd(doi: doi) {
            let files = try? await Task.detached { try lib.addMissingFiles(id: existing.id, pdf: data, epub: nil, fulltext: nil) }.value
            if !existing.hasEpub { reload(); await preparingReadingView(existing.id) }
            return lib.paper(id: existing.id).map { (paper: $0, files: files) }
        }
        // a DOI in the PDF that finds the paper's details: in the list (and readable, as its PDF)
        // at once, the reading view made after (it was made first, which took a while)
        if let doi, !privately {
            step("looking up the paper's details…")
            if let m = await Task.detached(priority: .userInitiated, operation: { try? resolveMetadata(input: doi) }).value, !m.title.isEmpty,
               let p = try? await Task.detached(operation: { try lib.addPaper(meta: m, pdf: data, epub: nil, fulltext: nil) }).value {
                reload()
                step("making the reading view…")
                await preparingReadingView(p.id)
                return lib.paper(id: p.id).map { (paper: $0, files: nil) }
            }
        }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-pdf-\(UUID())")
        try? FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
        let file = tmp.appendingPathComponent(name.hasSuffix(".pdf") ? name : name + ".pdf")
        try? data.write(to: file)
        step("making the reading view…")
        let conv = try? await Paper2Epub.$offline.withValue(privately) { try await Paper2Epub.convert(file: file, into: tmp) }
        step("looking up the paper's details…")
        var meta = PaperMeta.empty
        if let doi, !privately { meta = (await Task.detached { try? resolveMetadata(input: doi) }.value) ?? meta }
        if meta.title.isEmpty, let conv { meta = Self.meta(from: conv) }
        // Keep the PDF's ID even if both the lookup and the reading view failed.
        if meta.doi.isEmpty, let doi, doi.lowercased().hasPrefix("10.48550/arxiv.") {
            meta.doi = doi
            meta.arxiv = String(doi.dropFirst("10.48550/arxiv.".count))
        }
        // no authors from the PDF's layout: let the on-device model read them off the first page
        if meta.authors.isEmpty || meta.title.isEmpty {
            step("reading the title and authors…")
            if let x = await PDFDetails.extract(fromPDF: data) {
                if !x.title.isEmpty, meta.title.isEmpty || meta.title.count < 15 || !meta.title.lowercased().hasPrefix(String(x.title.lowercased().prefix(12))) {
                    meta.title = x.title
                }
                if meta.authors.isEmpty { meta.authors = x.authors }
                if meta.journal.isEmpty { meta.journal = x.journal }
                if meta.date.isEmpty { meta.date = x.year }
                if meta.doi.isEmpty, !x.doi.isEmpty {
                    meta.doi = x.doi
                    if !privately, let full = await Task.detached(operation: { try? resolveMetadata(input: x.doi) }).value, !full.title.isEmpty {
                        meta = full
                    }
                }
            }
        }
        // no DOI in the PDF: look the title up on OpenAlex and adopt the matching record
        if !privately, (doi == nil || meta.doi.isEmpty), meta.title.count > 15, let found = await lookUpByTitle(meta.title) {
            var m = found
            if !found.doi.isEmpty, let full = await Task.detached(operation: { try? resolveMetadata(input: found.doi) }).value { m = full }
            if m.abstractText.isEmpty { m.abstractText = found.abstractText.isEmpty ? meta.abstractText : found.abstractText }
            meta = m
            // the PDF may be a paper that is already in the library
            if !meta.doi.isEmpty, let existing = lib.findByDoiToAdd(doi: meta.doi) {
                // only what it lacks: the reading view made from this PDF only beside this PDF
                let epub = conv.flatMap { try? Data(contentsOf: $0.file) }, text = conv?.fulltext
                let files = try? await Task.detached { try lib.addMissingFiles(id: existing.id, pdf: data, epub: epub, fulltext: text) }.value
                try? FileManager.default.removeItem(at: tmp)
                if files?.keptOtherPdf == true, !existing.hasEpub { reload(); await preparingReadingView(existing.id) }
                return lib.paper(id: existing.id).map { (paper: $0, files: files) }
            }
        }
        if meta.title.isEmpty { meta.title = (name as NSString).deletingPathExtension }
        step("saving…")
        let m = meta
        let epub = conv.flatMap { try? Data(contentsOf: $0.file) }
        let p = try? await Task.detached { try lib.addPaper(meta: m, pdf: data, epub: epub, fulltext: conv?.fulltext) }.value
        try? FileManager.default.removeItem(at: tmp)
        return p.map { (paper: $0, files: nil) }
    }

    /// Finds the published record for a title on OpenAlex (only accepts a close title match).
    func lookUpByTitle(_ title: String) async -> PaperMeta? {
        let lib = self.lib
        let hits = await Task.detached { (try? lib.discover(query: title, limit: 5)) ?? [] }.value
        func norm(_ s: String) -> String { s.lowercased().filter { $0.isLetter || $0.isNumber } }
        let want = norm(title)
        return hits.first { h in
            let t = norm(h.meta.title)
            return !t.isEmpty && (t == want || (min(t.count, want.count) > 25 && (t.hasPrefix(want) || want.hasPrefix(t))))
        }?.meta
    }

    nonisolated static func meta(from c: ConversionResult?) -> PaperMeta {
        guard let c else { return .empty }
        var m = PaperMeta.empty
        m.title = c.meta.title
        m.authors = c.meta.authors
        m.date = c.meta.date
        m.journal = c.meta.journal
        m.doi = c.meta.doi
        m.arxiv = c.meta.arxiv
        if !m.arxiv.isEmpty { m.url = c.meta.url }
        m.abstractText = c.meta.abstract
        m.license = c.meta.license
        m.keywords = c.meta.keywords
        return m
    }

    // MARK: - Import

    /// Imports a BibTeX / RIS export (e.g. ReadCube Papers' “Export to… → Bibliography file”),
    /// then optionally matches a folder of exported PDFs and builds reading views in the background.
    /// `folder`: put the imported papers in this folder (made if needed). Exports carry no folders, so
    /// a collection is moved by exporting it on its own and importing it into a folder of the same name.
    /// `roots`: more folders to look for the export's PDFs in (a picked export folder or unpacked ZIP).
    @discardableResult
    func importExport(file: URL, pdfFolder: URL?, folder: String? = nil, roots: [URL] = [], readingViews: Bool = true) async -> ImportSummary? {
        do {
            let summary = try await runImport(file: file, pdfFolder: pdfFolder, folder: folder, roots: roots)
            if readingViews { await makeReadingViews() }
            return summary
        } catch {
            errorMessage = "Import failed: \(error.readable)"
            status = nil
            progress = nil
            return nil
        }
    }

    /// The import itself (see `importExport`); throws instead of showing the error.
    func runImport(file: URL, pdfFolder: URL?, folder: String?, roots: [URL]) async throws -> ImportSummary {
        status = "Importing \(file.lastPathComponent)…"
        defer { progress = nil }
        let lib = self.lib
        // the export read and its PDFs found off the main thread (files in iCloud Drive are downloaded first).
        // PDF paths relative to the export (Zotero's "Export Files": files/12/paper.pdf) are found next to it.
        let roots = [file.deletingLastPathComponent()] + roots
        let read = try await Task.detached { try ImportSource.read(file, roots: roots) }.value
        let (entries, found, missing) = (read.entries, read.found, read.missing)
        // in batches, so the status shows how far it has got and the library fills in as it goes
        var summary = ImportSummary(missingPDFs: missing, unread: read.unread)
        var ids: [String] = []
        let step = 20
        for start in stride(from: 0, to: entries.count, by: step) {
            status = "Importing \(file.lastPathComponent): \(start) of \(entries.count) papers"
            progress = Double(start) / Double(max(1, entries.count))
            let batch = Array(entries[start ..< min(start + step, entries.count)])
            let r = try await Task.detached { try lib.importEntries(entries: batch) }.value
            summary.added += Int(r.added)
            summary.merged += Int(r.merged)
            summary.skipped += Int(r.skipped)
            summary.keptProtected += Int(r.keptProtected)
            summary.pdfs += Int(r.pdfsCopied)
            ids += r.paperIds
            if (start / step) % 5 == 4 { reload() }
        }
        if let name = folder?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty, !ids.isEmpty {
            try await Task.detached { [ids] in
                let col = try lib.collections().first(where: { $0.name.caseInsensitiveCompare(name) == .orderedSame })
                    ?? lib.createCollection(name: name, parent: nil)
                for id in ids { try lib.setMembership(collection: col.id, paper: id, present: true) }
            }.value
            summary.folder = name
        }
        reload()
        status = "Imported \(summary.added) new papers, merged \(summary.merged)" + (summary.folder.map { " into “\($0)”." } ?? ".")
        if let pdfFolder { summary.matched = await importPDFFolder(pdfFolder, skipping: found).attached }
        status = summary.text
        return summary
    }

    /// Matches a folder of PDFs (e.g. ReadCube Papers' “Export PDFs”) to papers in the library:
    /// by the DOI printed in the PDF, else by finding a paper's title on the first pages.
    /// PDFs that match nothing are reported, not added (avoids duplicates). `skipping`: PDFs already
    /// taken from the export (their resolved paths). Returns how many were attached, and the summary.
    @discardableResult
    func importPDFFolder(_ folder: URL, skipping: Set<String> = []) async -> (attached: Int, text: String) {
        let fm = FileManager.default
        let pdfs = (fm.enumerator(at: folder, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])?.compactMap { $0 as? URL } ?? [])
            .filter { $0.pathExtension.lowercased() == "pdf" && !skipping.contains($0.resolvingSymlinksInPath().path) }
        // nothing left once the export's own PDFs are taken (a Zotero export folder): no second status
        if pdfs.isEmpty && !skipping.isEmpty { return (0, "") }
        let lib = self.lib
        let norm: @Sendable (String) -> String = { s in s.lowercased().filter { $0.isLetter || $0.isNumber } }
        let all = lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
        let titles: [(String, String)] = all.filter { !$0.keepFromAi && !$0.noLookups }.map { ($0.id, norm($0.meta.title)) }.filter { $0.1.count >= 25 }
        var byDOI = 0, byTitle = 0, already = 0
        var unmatched: [String] = []
        for (i, url) in pdfs.enumerated() {
            status = "Matching PDFs: \(i + 1) of \(pdfs.count)"
            progress = Double(i) / Double(max(1, pdfs.count))
            // read off the main thread; a PDF in iCloud Drive is downloaded first
            let found: (data: Data, id: String, how: Int)?? = await Task.detached {
                guard let data = try? ImportSource.coordinated(url, { try Data(contentsOf: $0) }) else { return nil }
                if let doi = Paper2Epub.doi(inPDF: data), let p = lib.findByDoiToAdd(doi: doi) { return (data, p.id, 0) }
                let text = norm(Paper2Epub.firstPagesText(ofPDF: data))
                // longest title found on the first pages wins (avoids short generic titles)
                if let hit = titles.filter({ text.contains($0.1) }).max(by: { $0.1.count < $1.1.count }) { return (data, hit.0, 1) }
                return .some(nil)
            }.value
            guard let read = found else { continue }
            guard let match = read else { unmatched.append(url.lastPathComponent); continue }
            if lib.paper(id: match.id)?.hasPdf == true { already += 1; continue }
            let data = match.data
            try? await Task.detached { try lib.attachFile(id: match.id, kind: .pdf, data: data) }.value
            if match.how == 0 { byDOI += 1 } else { byTitle += 1 }
            if (byDOI + byTitle) % 25 == 0 { reload() }
        }
        progress = nil
        reload()
        NSLog("Lunta: PDF import: %d by DOI, %d by title, %d already had a PDF, %d unmatched", byDOI, byTitle, already, unmatched.count)
        if !unmatched.isEmpty { NSLog("Lunta: unmatched PDFs: %@", unmatched.joined(separator: ", ")) }
        let text = "PDFs: \(byDOI + byTitle) attached (\(byDOI) by DOI, \(byTitle) by title), \(unmatched.count) not matched to a paper."
        status = text
        return (byDOI + byTitle, text)
    }

    // MARK: - Natural narration

    /// Loads the rendered neural narration for a paper into `narrator`, if there is one.
    func loadNeuralNarration(_ id: String, into narrator: Narrator, pageItems: [NarrationItem]) async -> Bool {
        guard paper(id)?.hasAudio == true,
              let idx = await ensureLocal(id, .audioIndex), let audio = await ensureLocal(id, .audio),
              let data = try? Data(contentsOf: idx),
              let timings = try? JSONDecoder().decode(NarrationTimings.self, from: data) else { return false }
        return narrator.loadAudio(audio, timings: timings, pageItems: pageItems, title: paper(id)?.meta.title ?? "")
    }

    // MARK: - Discover

    /// Searches beyond the library (OpenAlex).
    func discover(_ query: String) async {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        discoverQuery = q
        guard !q.isEmpty else { discoverResults = []; return }
        discovering = true
        discoverError = nil
        let lib = self.lib
        do {
            discoverResults = try await Task.detached { try lib.discover(query: q, limit: 40) }.value
        } catch {
            discoverError = "Search failed: \(error.readable)"
        }
        discovering = false
    }

    /// Opens Discover with the current library search.
    func searchBeyondLibrary() {
        let q = query
        source = .discover
        Task { await discover(q) }
    }

    /// Adds a discovered paper and returns its id at once, with the details the result has (its
    /// details from Crossref, its reading view or PDF come in the background: `startAdd`).
    @discardableResult
    func addDiscovered(_ hit: DiscoverHit) async -> String? {
        if let id = hit.inLibrary { return id }
        let key = Self.hitKey(hit)
        guard !discoverAdding.contains(key) else { return nil }
        discoverAdding.insert(key)
        defer { discoverAdding.remove(key) }
        var id: String?
        if !hit.meta.doi.isEmpty {
            id = lib.findByDoiToAdd(doi: hit.meta.doi)?.id
            if id == nil { id = await startAdd(hit.meta.doi, known: hit.meta) }
        }
        if id == nil {
            let lib = self.lib
            let meta = hit.meta
            id = try? await Task.detached { try lib.addPaper(meta: meta, pdf: nil, epub: nil, fulltext: nil) }.value.id
            reload()
        }
        guard let id else { return nil }
        markAdded(hit, id)
        // its details may show it was in the library already (by another id): the result is that one
        Task { if let now = await addFinished(id), now != id { markAdded(hit, now) } }
        return id
    }

    private func markAdded(_ hit: DiscoverHit, _ id: String) {
        addedHits[Self.hitKey(hit)] = id
        if let i = discoverResults.firstIndex(where: { $0.meta.doi == hit.meta.doi && $0.meta.title == hit.meta.title }) {
            discoverResults[i].inLibrary = id
        }
        // the same paper in New for You shows as added too (and counts as a paper you wanted)
        WatchCenter.shared.added(key: Self.hitKey(hit), id: id)
    }

    // MARK: - Finding PDFs

    /// Looks for a legal open-access PDF (PMC, Europe PMC, OpenAlex, arXiv, preprint servers),
    /// attaches it and, if needed, builds the reading view from it. Returns the source, or nil.
    @discardableResult
    func findPDF(_ id: String) async -> String? {
        let lib = self.lib
        let had = preparing[id]
        preparing[id] = "Finding the PDF…"
        defer { preparing[id] = had }
        let found = await Task.detached(priority: .userInitiated) { () -> FindPdfOutcome? in
            #if DEBUG
            if let stub = LibraryModel.addStub {
                guard let data = await stub.pdf(id) else { return nil }
                try? lib.attachFile(id: id, kind: .pdf, data: data)
                return FindPdfOutcome(source: "the UI test", readableAt: nil)
            }
            #endif
            return try? lib.findPdfOrPage(id: id)
        }.value
        var source = found?.source
        if source != nil, lib.paper(id: id)?.hasPdf != true { source = nil }
        // no PDF for apps, but free to read on a site (PubMed Central): the paper's page says where
        if source == nil, let at = found?.readableAt { freeToRead[id] = at }
        // the paper can be opened (as its PDF) now: the reading view is made after
        reload()
        if source != nil { NotificationCenter.default.post(name: .luntaPDFArrived, object: id) }
        if source != nil, lib.paper(id: id)?.hasEpub == false {
            preparing[id] = "Making the reading view…"
            await makeReadingView(id)
            reload()
        }
        return source
    }

    /// Makes the reading view of a paper that has just come in, marked as being prepared in the list.
    func preparingReadingView(_ id: String) async {
        guard lib.paper(id: id)?.hasEpub == false else { return }
        preparing[id] = "Making the reading view…"
        defer { preparing[id] = nil }
        await makeReadingView(id)
        reload()
    }

    /// Finds PDFs for every paper that has none, a few at a time.
    func findMissingPDFs() async {
        let todo = lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
            .filter { !$0.hasPdf && (!$0.meta.doi.isEmpty || !$0.meta.pmcid.isEmpty || !$0.meta.arxiv.isEmpty) }
        guard !todo.isEmpty else { status = "Every paper already has a PDF."; return }
        var done = 0, found = 0
        await withTaskGroup(of: Bool.self) { group in
            var it = todo.makeIterator()
            for _ in 0..<4 { if let p = it.next() { group.addTask { await self.findPDF(p.id) != nil } } }
            for await ok in group {
                done += 1
                if ok { found += 1 }
                status = "Finding PDFs: \(done) of \(todo.count) (\(found) found)"
                progress = Double(done) / Double(todo.count)
                if let p = it.next() { group.addTask { await self.findPDF(p.id) != nil } }
            }
        }
        progress = nil
        status = "Found open-access PDFs for \(found) of \(todo.count) papers."
    }

    // MARK: - Reading views

    /// Makes the reflowable reading view for one paper: from its PDF if we have one (the converter
    /// still prefers an open-access XML version found via the PDF's DOI), else via PMCID / DOI.
    /// DOIs of preprint servers (same list as the core's `is_preprint_doi`).
    nonisolated static func isPreprintDOI(_ doi: String) -> Bool {
        let d = doi.lowercased()
        return ["10.1101/", "10.64898/", "10.48550/", "10.21203/", "10.2139/ssrn", "10.31219/", "10.31234/", "10.26434/", "10.20944/", "10.22541/"].contains { d.hasPrefix($0) }
    }

    #if os(macOS)
    /// One at a time, once per request this launch. Failed conversions stay pending
    /// for a manual retry, the next launch or another device.
    private func handleRemakes() {
        guard !handlingRemake, let (id, request) = pendingRemakes.first(where: { id, request in
            !attemptedRemakes.contains(request) && !makingViews.contains(id) && preparing[id] == nil
                && !ConversionGuard.shared.stoppedApp(id) && lib.paper(id: id)?.hasPdf == true
        }) else { return }
        handlingRemake = true
        attemptedRemakes.insert(request)
        Task {
            if lib.pendingReadingViewRemakes()[id] == request {
                await makeReadingView(id)
            }
            handlingRemake = false
            reload()
        }
    }
    #endif

    @discardableResult
    func makeReadingView(_ id: String) async -> Bool {
        guard let p = lib.paper(id: id) else { return false }
        guard makingViews.insert(id).inserted else { return false }
        defer { makingViews.remove(id) }
        let request = pendingRemakes[id]
        let lib = self.lib
        func save(_ epub: Data, _ text: String) async -> Bool {
            do {
                try await Task.detached {
                    if let request {
                        try lib.saveRequestedReadingView(id: id, request: request, epub: epub, fulltext: text)
                    } else {
                        try lib.attachFile(id: id, kind: .epub, data: epub)
                        try lib.attachFile(id: id, kind: .fulltext, data: Data(text.utf8))
                    }
                }.value
                return true
            } catch { return false }
        }
        #if DEBUG
        if let stub = Self.addStub {
            guard let c = await stub.readingView("pdf:\(id)") else { return false }
            guard await save(c.epub, c.text) else { return false }
            NotificationCenter.default.post(name: .luntaReadingViewMade, object: id)
            return true
        }
        #endif
        // written down while it's made: macOS's PDF code can stop the app on a page (ConversionGuard)
        ConversionGuard.shared.begin(id)
        defer { ConversionGuard.shared.end(id) }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-conv-\(UUID())")
        defer { try? FileManager.default.removeItem(at: tmp) }
        var result: ConversionResult?
        // arXiv: the HTML arXiv renders from the LaTeX (real equations, figures) beats the PDF
        // (only for papers that are arXiv preprints: a paper published in a journal is read in its published form)
        let journalDOI = !p.meta.doi.isEmpty && !Self.isPreprintDOI(p.meta.doi)
        let arxiv = journalDOI ? ""
            : !p.meta.arxiv.isEmpty ? p.meta.arxiv
            : (p.meta.doi.lowercased().hasPrefix("10.48550/arxiv.") ? String(p.meta.doi.dropFirst("10.48550/arxiv.".count)) : "")
        if p.noLookups {
            // added without online lookups: from its own PDF only, offline
            if let pdf = await ensureLocal(id, .pdf) {
                result = try? await Paper2Epub.$offline.withValue(true) { try await Paper2Epub.convert(file: pdf, into: tmp) }
            }
        }
        if !p.noLookups, !arxiv.isEmpty {
            result = try? await Paper2Epub.convert("arxiv:\(arxiv)", into: tmp)
        }
        // a PMC paper without a DOI: its XML beats the PDF
        if !p.noLookups, result == nil, p.meta.doi.isEmpty, !p.meta.pmcid.isEmpty {
            result = try? await Paper2Epub.convert(p.meta.pmcid, into: tmp)
        }
        if result != nil || p.noLookups {
        } else if let pdf = await ensureLocal(id, .pdf) {
            // the paper's own DOI finds its XML version even when the PDF doesn't show it
            result = try? await Paper2Epub.$knownDOI.withValue(p.meta.doi) { try await Paper2Epub.convert(file: pdf, into: tmp) }
        } else {
            for input in [p.meta.pmcid, p.meta.doi] where !input.isEmpty {
                if let r = try? await Paper2Epub.convert(input, into: tmp) { result = r; break }
            }
            // no open XML: look for a legal open-access PDF (published, accepted or preprint) and use that
            if result == nil, !p.meta.doi.isEmpty || !p.meta.arxiv.isEmpty {
                let lib = self.lib
                if (await Task.detached { (try? lib.findPdf(id: id)) ?? nil }.value) != nil, let pdf = fileURL(id, .pdf) {
                    result = try? await Paper2Epub.$knownDOI.withValue(p.meta.doi) { try await Paper2Epub.convert(file: pdf, into: tmp) }
                }
            }
        }
        NSLog("Lunta: reading view %@ for %@", result == nil ? "FAILED" : "ok", p.meta.title.prefix(60).description)
        guard let r = result, let epub = try? Data(contentsOf: r.file) else {
            UserDefaults.standard.set(Date().timeIntervalSince1970, forKey: "noFullText.\(id)")
            return false
        }
        guard await save(epub, r.fulltext) else { return false }
        // details the paper lacks (a PDF added before the converter could read its byline): filled from
        // the new conversion, never replacing what the paper has
        if request == nil, let fresh = lib.paper(id: id)?.meta {
            let got = Self.meta(from: r)
            var m = fresh, changed = false
            if m.authors.isEmpty, !got.authors.isEmpty { m.authors = got.authors; changed = true }
            if m.date.count < got.date.count, got.date.hasPrefix(m.date) { m.date = got.date; changed = true }
            if m.abstractText.isEmpty, !got.abstractText.isEmpty { m.abstractText = got.abstractText; changed = true }
            if changed { try? lib.updateMeta(id: id, meta: m) }
        }
        // a reader that has the paper open shows the new reading view
        NotificationCenter.default.post(name: .luntaReadingViewMade, object: id)
        return true
    }

    /// Reading views made from an XML version whose figure images couldn't be downloaded (PMC
    /// author manuscripts have none) show "[Figure image not available]": remade once from the
    /// paper's PDF, which supplies the figures. Kept only if the PDF did supply some.
    /// One line per paper in ~/Library/Logs/Lunta/figures.log (what the remake did and why).
    nonisolated static func figLog(_ line: String) {
        let dir = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0].appendingPathComponent("Logs/Lunta", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent("figures.log")
        let data = Data("\(Date().formatted(.iso8601)) \(line)\n".utf8)
        if let h = try? FileHandle(forWritingTo: url) { h.seekToEndOfFile(); h.write(data); try? h.close() } else { try? data.write(to: url) }
    }

    /// Asks iCloud for newer versions of reading views that are already on this device (another
    /// device may have remade them), so they're current before they're opened.
    func freshenReadingViews() {
        guard inCloud else { return }
        let urls = papers.filter(\.hasEpub).map { URL(fileURLWithPath: lib.expectedFilePath(id: $0.id, kind: .epub)) }
        Task.detached(priority: .utility) {
            var n = 0
            for u in urls where CloudLibrary.isStale(u) { CloudLibrary.startDownload(u); n += 1 }
            NSLog("Lunta: newer reading views to fetch: %d", n)
        }
    }

    func remakeMissingFigures() async {
        let marker = "[Figure image not available]"
        let all = lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
        let lib = self.lib
        let onDemand = self.onDemand != nil && DriveLibrarySync.onDemand
        let todo: [Paper] = await Task.detached(priority: .utility) {
            all.filter { p in
                guard p.hasEpub, p.hasPdf, !UserDefaults.standard.bool(forKey: "figuresFromPDF.\(p.id)"),
                      !ConversionGuard.shared.stoppedApp(p.id),   // (reading its PDF stopped the app)
                      !onDemand || lib.fileStatus(id: p.id, kind: .pdf) != .inCloud,   // (a PDF left in Google Drive isn't downloaded for this)
                      let path = lib.filePath(id: p.id, kind: .fulltext),
                      let text = try? String(contentsOfFile: path, encoding: .utf8) else { return false }
                return text.contains(marker)
            }
        }.value
        NSLog("Lunta: reading views missing figures: %d", todo.count)
        guard !todo.isEmpty else { return }
        var fixed = 0
        for (i, p) in todo.enumerated() {
            status = "Adding missing figures from PDFs: \(i + 1) of \(todo.count)"
            // marked done only when the PDF was read (figures or none); a failure is tried again next launch
            let done = { UserDefaults.standard.set(true, forKey: "figuresFromPDF.\(p.id)") }
            guard let pdf = await ensureLocal(p.id, .pdf) else { Self.figLog("\(p.id): PDF not available"); continue }
            let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("lunta-figs-\(UUID())")
            defer { try? FileManager.default.removeItem(at: tmp) }
            let r: ConversionResult
            // (offline for a paper added without online lookups; written down while it's made: ConversionGuard)
            ConversionGuard.shared.begin(p.id)
            do {
                r = try await Paper2Epub.$offline.withValue(p.noLookups) { try await Paper2Epub.convert(file: pdf, into: tmp) }
                ConversionGuard.shared.end(p.id)
            } catch {
                ConversionGuard.shared.end(p.id)
                Self.figLog("\(p.id): conversion failed: \(error.localizedDescription)"); continue
            }
            guard r.notes.contains(where: { $0.contains("taken from the PDF") }),
                  let epub = try? Data(contentsOf: r.file) else {
                Self.figLog("\(p.id): no figures from the PDF (\(r.source); \(r.notes.joined(separator: " | ")))"); done(); continue
            }
            Self.figLog("\(p.id): \(r.notes.joined(separator: " | "))")
            let text = Data(r.fulltext.utf8)
            let id = p.id
            let saved: Bool = await Task.detached {
                do {
                    try lib.attachFile(id: id, kind: .epub, data: epub)
                    try lib.attachFile(id: id, kind: .fulltext, data: text)
                    return true
                } catch { return false }
            }.value
            if saved { fixed += 1; done() } else { Self.figLog("\(p.id): couldn't save the new reading view") }
        }
        reload()
        status = fixed > 0 ? "Added missing figures to \(fixed) reading view\(fixed == 1 ? "" : "s")." : nil
    }

    /// Builds reading views for every paper that lacks one (PMC papers first), a few at a time.
    /// Makes (or remakes) the reading views of the chosen papers, with progress in the status bar:
    /// "Making reading views: 3 of 18 — <title>", then how many were made.
    func makeReadingViews(_ ids: [String]) async {
        guard !ids.isEmpty else { return }
        let one = ids.count == 1
        var ok = 0, failed: [String] = []
        // remaking: a failure keeps the reading view the paper had
        let remaking = ids.contains { lib.paper(id: $0)?.hasEpub == true }
        let verb = remaking ? "Remaking" : "Making"
        for (i, id) in ids.enumerated() {
            let title = lib.paper(id: id)?.meta.title ?? ""
            let short = title.count > 60 ? String(title.prefix(57)) + "…" : title
            status = one ? "\(verb) the reading view: \(short)" : "\(verb) reading views: \(i + 1) of \(ids.count) — \(short)"
            progress = one ? nil : Double(i) / Double(ids.count)
            if await makeReadingView(id) { ok += 1 } else { failed.append(short) }
            if !one, (i + 1) % 5 == 0 { reload() }
        }
        reload()
        if one {
            status = ok == 1 ? (remaking ? "Reading view remade." : "Reading view ready.")
                : remaking ? "Couldn’t make the reading view again; the current one is kept." : "No open full text found for this paper."
        } else {
            status = "Reading views: \(ok) of \(ids.count) \(remaking ? "remade" : "made")."
                + (failed.isEmpty ? "" : remaking ? " \(failed.count) couldn’t be made (a reading view they had is kept)." : " No open full text for \(failed.count).")
        }
        // the result stays a moment (a full bar, not a spinner), then the status bar goes
        progress = 1
        let shown = status
        try? await Task.sleep(for: .seconds(8))
        if status == shown { status = nil; progress = nil }
    }

    /// The library's DOIs and arXiv numbers ("arxiv:<id>"), lower-cased: for the citation card.
    func libraryIDs() -> [String] {
        lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added).flatMap { p -> [String] in
            var out: [String] = []
            if !p.meta.doi.isEmpty { out.append(p.meta.doi.lowercased()) }
            if !p.meta.arxiv.isEmpty { out.append("arxiv:" + p.meta.arxiv.lowercased()) }
            return out
        }
    }

    func makeReadingViews() async {
        guard !converting else { return }
        converting = true
        defer { converting = false; progress = nil }
        let all = lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
        let weekAgo = Date().timeIntervalSince1970 - 7 * 86400
        let crash = ConversionGuard.shared
        let todo = all.filter { !$0.hasEpub && ($0.hasPdf || !$0.meta.pmcid.isEmpty || !$0.meta.doi.isEmpty || !$0.meta.arxiv.isEmpty) }
            .filter { $0.hasPdf || UserDefaults.standard.double(forKey: "noFullText.\($0.id)") < weekAgo }
            // making it stopped the app: only by hand (the paper says so, with Make Reading View)
            .filter { !crash.stoppedApp($0.id) }
            // papers with a PDF first (no network needed), then PubMed Central papers, then the rest
            .sorted { ($0.hasPdf ? 0 : 1, !$0.meta.pmcid.isEmpty ? 0 : 1) < ($1.hasPdf ? 0 : 1, !$1.meta.pmcid.isEmpty ? 0 : 1) }
        NSLog("Lunta: reading views to make: %d (of %d papers)", todo.count, all.count)
        guard !todo.isEmpty else { return }
        var done = 0, ok = 0
        // being made with others when the app stopped: first, one at a time, so that if one of them
        // stops it again, that one is known (and is then left out)
        let suspects = crash.suspects
        let alone = todo.filter { suspects.contains($0.id) }
        if !alone.isEmpty { NSLog("Lunta: reading views made one at a time first: %d", alone.count) }
        for p in alone {
            if await makeReadingView(p.id) { ok += 1 }
            done += 1
            status = "Making reading views: \(done) of \(todo.count) (\(ok) ready)"
            progress = Double(done) / Double(todo.count)
        }
        let rest = todo.filter { !suspects.contains($0.id) }
        await withTaskGroup(of: Bool.self) { group in
            var it = rest.makeIterator()
            for _ in 0..<6 { if let p = it.next() { group.addTask { await self.makeReadingView(p.id) } } }
            for await success in group {
                done += 1
                if success { ok += 1 }
                status = "Making reading views: \(done) of \(todo.count) (\(ok) ready)"
                progress = Double(done) / Double(todo.count)
                if done % 10 == 0 { reload() }
                if let p = it.next() { group.addTask { await self.makeReadingView(p.id) } }
            }
        }
        reload()
        status = "Reading views: \(ok) more ready. The rest have no open version yet: save their PDF with the browser extension or drop it on the window."
    }
}

/// The cloud on a file's pill in the lists: in Google Drive, not on this device.
enum PaperRowCloud {
    static let icon = "icloud.and.arrow.down"
}

extension FileKind {
    /// The file's name in the paper's folder (the core's `FileKind::file_name`).
    var fileName: String {
        switch self {
        case .pdf: return "paper.pdf"
        case .epub: return "book.epub"
        case .fulltext: return "fulltext.txt"
        case .audio: return "narration.m4a"
        case .audioIndex: return "narration.json"
        }
    }
}

extension PaperMeta {
    static var empty: PaperMeta {
        PaperMeta(title: "", authors: [], date: "", journal: "", volume: "", issue: "", pages: "", publisher: "",
                  doi: "", pmid: "", pmcid: "", arxiv: "", url: "", abstractText: "", keywords: [], license: "")
    }

    var authorLine: String {
        switch authors.count {
        case 0: return ""
        case 1: return authors[0]
        case 2: return "\(authors[0]) & \(authors[1])"
        default: return "\(authors[0]) et al."
        }
    }

    var year: String { String(date.prefix(4)) }
}

extension Error {
    /// The error as a person should read it: the core's message itself, not its Swift type.
    var readable: String {
        if let c = self as? CoreError {
            switch c {
            case .Io(let m), .Db(let m), .Network(let m), .NotFound(let m), .Invalid(let m): return m
            }
        }
        return localizedDescription
    }
}
