import Foundation
import PencilKit

// The Pencil drawings' files (PencilInk.swift draws and shows them): reading, writing and merging
// iCloud's conflict versions, and the bookkeeping of which pages have strokes not yet safely in
// their file. Kept apart from the views so pdf-tests/ can compile and test them on their own.

/// Reading and writing the drawing files.
enum InkFiles {
    static func name(page: Int) -> String { "ink-page-\(page + 1).drawing" }

    /// The page index of a drawing file, or of its iCloud placeholder (".ink-page-3.drawing.icloud").
    static func page(of fileName: String) -> (index: Int, placeholder: Bool)? {
        var n = fileName
        let placeholder = n.hasPrefix(".") && n.hasSuffix(".icloud")
        if placeholder { n = String(n.dropFirst().dropLast(".icloud".count)) }
        guard n.hasPrefix("ink-page-"), n.hasSuffix(".drawing"),
              let k = Int(n.dropFirst("ink-page-".count).dropLast(".drawing".count)), k >= 1 else { return nil }
        return (k - 1, placeholder)
    }

    static func modified(_ url: URL) -> Date? {
        var u = URL(fileURLWithPath: url.path)
        u.removeAllCachedResourceValues()
        return try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
    }

    /// A coordinated read (iCloud may be writing a newer version at the same moment). Nil when the
    /// file isn't there or can't be read as a drawing.
    nonisolated static func read(_ url: URL) -> PKDrawing? {
        var err: NSError?
        var out: PKDrawing?
        NSFileCoordinator().coordinate(readingItemAt: url, options: [], error: &err) { u in
            if let d = try? Data(contentsOf: u) { out = try? PKDrawing(data: d) }
        }
        return out
    }

    /// A coordinated write; an empty drawing removes the file. True once the file holds the
    /// drawing: false leaves the page to be saved again (the strokes are still in memory).
    @discardableResult
    nonisolated static func write(_ drawing: PKDrawing, to url: URL) -> Bool {
        var err: NSError?
        var failure: Error?
        if drawing.strokes.isEmpty {
            guard FileManager.default.fileExists(atPath: url.path) else { return true }
            NSFileCoordinator().coordinate(writingItemAt: url, options: .forDeleting, error: &err) { u in
                do { try FileManager.default.removeItem(at: u) }
                catch where !FileManager.default.fileExists(atPath: u.path) {}   // gone already
                catch { failure = error }
            }
        } else {
            let data = drawing.dataRepresentation()
            var wrote = false
            NSFileCoordinator().coordinate(writingItemAt: url, options: .forReplacing, error: &err) { u in
                do { try data.write(to: u, options: .atomic); wrote = true } catch { failure = error }
            }
            // the coordinator can fail without running the block (and without an error to say why)
            if err == nil, failure == nil, !wrote { failure = CocoaError(.fileWriteUnknown) }
        }
        if let e = err ?? failure.map({ $0 as NSError }) {
            NSLog("Lunta: couldn't save drawing %@: %@", url.lastPathComponent, e.localizedDescription)
            return false
        }
        return true
    }

    /// Identifies a stroke across copies of a drawing (a stroke both versions have counts once).
    nonisolated static func strokeKey(_ s: PKStroke) -> String {
        // an empty stroke's bounds are infinite: Int(.infinity) would trap
        let b = s.renderBounds
        let mx = b.midX.isFinite ? Int(b.midX) : 0, my = b.midY.isFinite ? Int(b.midY) : 0
        return "\(s.path.creationDate.timeIntervalSinceReferenceDate)|\(s.path.count)|\(s.ink.inkType.rawValue)|\(mx)|\(my)"
    }

    /// `base` with the strokes of `other` it doesn't have added after its own.
    nonisolated static func merged(_ base: PKDrawing, adding other: PKDrawing) -> PKDrawing {
        var out = base
        var have = Set(base.strokes.map(strokeKey))
        for st in other.strokes where !have.contains(strokeKey(st)) { out.strokes.append(st); have.insert(strokeKey(st)) }
        return out
    }

    /// Two devices drew on the same page while apart: iCloud keeps one file and the other as a
    /// conflict version. Their strokes are merged into the file and the versions merged are marked
    /// resolved. Nothing is resolved unless it is safely in the file: if the file can't be read
    /// (merging without it would drop its strokes) or written, every version is kept for the next
    /// try, and a version that can't be read stays unresolved. True when the file changed.
    nonisolated static func resolveConflicts(_ url: URL) -> Bool {
        guard let others = NSFileVersion.unresolvedConflictVersionsOfItem(at: url), !others.isEmpty else { return false }
        return resolve(url, versions: others.map { v in (v.url, { v.isResolved = true }) }) {
            try? NSFileVersion.removeOtherVersionsOfItem(at: url)
        }
    }

    /// The merge behind resolveConflicts, given each version's file and how to mark it resolved
    /// (separate so that the failure cases can be tested without iCloud).
    nonisolated static func resolve(_ url: URL, versions: [(url: URL, markResolved: () -> Void)],
                                    removeOthers: () -> Void) -> Bool {
        guard let current = read(url) else { return false }
        var merged = current
        var done: [() -> Void] = []
        for v in versions {
            guard let data = try? Data(contentsOf: v.url), let d = try? PKDrawing(data: data) else { continue }
            merged = Self.merged(merged, adding: d)
            done.append(v.markResolved)
        }
        guard !done.isEmpty else { return false }
        let changed = merged.strokes.count != current.strokes.count
        if changed, !write(merged, to: url) { return false }
        done.forEach { $0() }
        // only when every version is in the file: removing them all would lose an unread one
        if done.count == versions.count { removeOthers() }
        return changed
    }
}

/// Which pages have strokes drawn here that aren't safely in their files yet. Each change to a
/// page's drawing gets the next revision; a page stays unsaved until a write of its latest
/// revision has finished. A drawing read from a file (another device's change) may replace the
/// page only if the page has nothing unsaved and nothing was drawn on it while the read went on:
/// otherwise the read is older than what is on screen and would wipe the newest strokes.
struct InkRevisions {
    /// Page → the revision of its drawing here (0: as read from its file).
    private(set) var drawn: [Int: Int] = [:]
    /// Page → the newest revision whose write finished.
    private var saved: [Int: Int] = [:]
    /// Page → the revision being written now.
    private var writing: [Int: Int] = [:]

    func revision(_ page: Int) -> Int { drawn[page] ?? 0 }

    /// A change drawn here: its revision.
    @discardableResult
    mutating func changed(_ page: Int) -> Int {
        let r = revision(page) + 1
        drawn[page] = r
        return r
    }

    func isUnsaved(_ page: Int) -> Bool { revision(page) > (saved[page] ?? 0) }
    var unsaved: Set<Int> { Set(drawn.keys.filter(isUnsaved)) }

    /// A write of the page's current revision starts: that revision.
    mutating func writeStarted(_ page: Int) -> Int {
        let r = revision(page)
        writing[page] = r
        return r
    }

    /// A write of revision `r` has ended (`ok`: the file has it). A failed one leaves the page
    /// unsaved, to be written again.
    mutating func writeEnded(_ page: Int, revision r: Int, ok: Bool) {
        if writing[page] == r { writing[page] = nil }
        if ok { saved[page] = max(saved[page] ?? 0, r) }
    }

    /// Whether a write that would save the page's current revision is going on.
    func isWriting(_ page: Int) -> Bool { writing[page].map { $0 >= revision(page) } ?? false }

    /// Unsaved pages that no write is saving (a write failed, or was cut short): to be written again.
    var needingWrite: Set<Int> { unsaved.filter { !isWriting($0) } }

    /// May a read of the page's file, started when `snapshot` were the revisions, be shown?
    func accepts(_ page: Int, readStartedAt snapshot: [Int: Int]) -> Bool {
        !isUnsaved(page) && revision(page) == (snapshot[page] ?? 0)
    }
}
