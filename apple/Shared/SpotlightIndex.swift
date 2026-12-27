import Foundation
import SwiftUI
import CoreSpotlight
import UniformTypeIdentifiers
import LuntaCore

// The library in Spotlight (and the iPhone's and iPad's search): a paper can be found from the
// system's search by its title, authors, journal or year, and choosing it opens it in Lunta
// (PaperActivity.swift). Only those four are given to Spotlight, never abstracts, notes or
// highlights: the system's index is shared with Siri suggestions and other parts of the system,
// and what you write in a paper is yours. Nothing leaves the device for it.
//
// The index is kept in step with `LibraryModel.reload()`. Indexing every paper on every reload
// would be wasteful (reload runs after each change), so what was given to Spotlight is remembered
// as a fingerprint per paper (a small file in Application Support), and only papers that were
// added or whose details changed are indexed again, and those deleted (or moved to Recently
// Deleted) are taken out. The work runs off the main thread, a moment after the last reload of a
// run of changes, in batches.

enum SpotlightIndex {
    /// Settings: Show Papers in Spotlight (on unless turned off).
    static let key = "showInSpotlight"
    static let title = "Show Papers in Spotlight"
    static let explanation = "Find papers by title, author, journal or year from Spotlight. Notes, highlights and abstracts are never added."
    /// Every paper's item is in this domain, so the whole index can be told apart and removed.
    static let domain = "com.cmlangseth.margins.papers"

    static var enabled: Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? true }

    /// What Spotlight is given for one paper.
    struct Entry: Sendable {
        var id: String
        var title: String
        var authors: [String]
        var journal: String
        var year: String

        init(_ p: Paper) {
            id = p.id
            title = p.meta.title
            authors = p.meta.authors
            journal = p.meta.journal
            year = p.meta.year
        }

        /// Changes when anything given to Spotlight does (FNV-1a: the same in every launch,
        /// unlike Swift's own hashes).
        var fingerprint: String {
            var h: UInt64 = 0xcbf29ce484222325
            for b in [title, authors.joined(separator: "\u{1F}"), journal, year].joined(separator: "\u{1E}").utf8 {
                h ^= UInt64(b)
                h = h &* 0x100000001b3
            }
            return String(h, radix: 16)
        }

        var item: CSSearchableItem {
            let a = CSSearchableItemAttributeSet(contentType: UTType.text)
            let shown = title.isEmpty ? "Untitled" : title
            a.title = shown
            a.displayName = shown
            if !authors.isEmpty { a.authorNames = authors }
            // the line under the title: "Kukanja et al. · Nature · 2024"
            let byline: String
            switch authors.count {
            case 0: byline = ""
            case 1: byline = authors[0]
            case 2: byline = "\(authors[0]) & \(authors[1])"
            default: byline = "\(authors[0]) et al."
            }
            a.contentDescription = [byline, journal, year].filter { !$0.isEmpty }.joined(separator: " · ")
            a.keywords = [journal, year].filter { !$0.isEmpty }
            let item = CSSearchableItem(uniqueIdentifier: id, domainIdentifier: SpotlightIndex.domain, attributeSet: a)
            // (items expire after a month unless told otherwise: the paper is there until it's deleted)
            item.expirationDate = .distantFuture
            return item
        }
    }

    /// The setting was turned on or off: index the library afresh, or take all of it out of Spotlight.
    @MainActor static func settingChanged(_ on: Bool) {
        if on {
            ModelHolder.shared.model?.publishSpotlight()
        } else {
            pending?.cancel()
            pending = nil
            Task { await SpotlightIndexer.shared.removeAll() }
        }
    }

    /// The update waiting for a run of reloads to end.
    @MainActor fileprivate static var pending: Task<Void, Never>?
}

@MainActor
extension LibraryModel {
    /// Brings Spotlight's copy of the library up to date, a moment after the last of a run of
    /// changes. Called from `reload()`.
    func publishSpotlight() {
        guard SpotlightIndex.enabled else { return }
        // a scratch or test library (-testLibrary, the UI tests' fixture) stays out of Spotlight
        if LibraryModel.testLibrary != nil || LibraryModel.uiTesting { return }
        SpotlightIndex.pending?.cancel()
        SpotlightIndex.pending = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled, let self, SpotlightIndex.enabled else { return }
            // papers kept away from AI stay out (Spotlight feeds Siri and Apple Intelligence); one
            // turned on is taken out as a deleted one is
            let entries = self.lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
                .filter { !$0.keepFromAi }
                .map(SpotlightIndex.Entry.init)
            await SpotlightIndexer.shared.update(entries)
        }
    }
}

/// Does the indexing, one update at a time, off the main thread.
actor SpotlightIndexer {
    static let shared = SpotlightIndexer()
    private let batch = 200

    /// paper id → fingerprint of what Spotlight has; nil until read.
    private var indexed: [String: String]?

    private var file: URL? {
        guard let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return nil }
        // (the Mac app isn't sandboxed: its own folder in Application Support)
        let bundle = Bundle.main.bundleIdentifier ?? "com.cmlangseth.margins"
        return dir.appendingPathComponent(bundle, isDirectory: true).appendingPathComponent("spotlight-index.json")
    }

    private func readIndexed() -> [String: String]? {
        guard let file, let data = try? Data(contentsOf: file) else { return nil }
        return try? JSONDecoder().decode([String: String].self, from: data)
    }

    private func writeIndexed(_ map: [String: String]?) {
        guard let file else { return }
        if let map, let data = try? JSONEncoder().encode(map) {
            try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? data.write(to: file, options: .atomic)
        } else {
            try? FileManager.default.removeItem(at: file)
        }
    }

    /// Indexes what was added or changed since the last update, and removes what is gone.
    func update(_ entries: [SpotlightIndex.Entry]) async {
        guard SpotlightIndex.enabled, CSSearchableIndex.isIndexingAvailable() else { return }
        let index = CSSearchableIndex.default()
        if indexed == nil { indexed = readIndexed() }
        var before = indexed ?? [:]
        if indexed == nil {
            // nothing remembered (the first time, or the file was lost): start from an empty index,
            // so no paper deleted meanwhile is left behind in Spotlight
            do { try await index.deleteSearchableItems(withDomainIdentifiers: [SpotlightIndex.domain]) } catch { return }
            before = [:]
        }
        var now: [String: String] = [:]
        var changed: [SpotlightIndex.Entry] = []
        for e in entries {
            let f = e.fingerprint
            now[e.id] = f
            if before[e.id] != f { changed.append(e) }
        }
        let gone = before.keys.filter { now[$0] == nil }
        if changed.isEmpty, gone.isEmpty, indexed != nil { return }
        do {
            var start = 0
            while start < changed.count {
                let end = min(start + batch, changed.count)
                try await index.indexSearchableItems(changed[start..<end].map(\.item))
                start = end
                // (turned off meanwhile: removeAll, queued behind this, clears what was done)
                if !SpotlightIndex.enabled { break }
            }
            if !gone.isEmpty { try await index.deleteSearchableItems(withIdentifiers: Array(gone)) }
        } catch {
            // tried again from the start next time
            NSLog("Lunta: Spotlight index: %@", error.localizedDescription)
            indexed = nil
            writeIndexed(nil)
            return
        }
        indexed = now
        writeIndexed(now)
    }

    /// Show Papers in Spotlight turned off: everything Lunta put in Spotlight is removed.
    func removeAll() async {
        try? await CSSearchableIndex.default().deleteAllSearchableItems()
        indexed = nil
        writeIndexed(nil)
    }
}

/// Settings: Show Papers in Spotlight (the Mac's Settings window, the iPhone's and iPad's library).
struct SpotlightSettingToggle: View {
    @AppStorage(SpotlightIndex.key) private var on = true
    var body: some View {
        Toggle(SpotlightIndex.title, isOn: $on)
            .onChange(of: on) { _, v in SpotlightIndex.settingChanged(v) }
    }
}
