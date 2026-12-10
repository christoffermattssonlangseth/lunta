import Foundation

// What the Home Screen widget knows about the library.
//
// A widget runs in its own little process, woken for a moment at a time, and it can't open the
// library: the library may live in iCloud or in Google Drive, replaying its change log costs
// seconds, and the widget is given a fraction of one. So the app leaves a small file for it in
// the App Group — a line per paper, no abstracts of papers nobody put on a widget — and the
// widget only reads that. Foundation only: it is compiled into the app and into the widget.
//
// The file is rewritten whenever the library changes (LibraryModel.reload), and the widgets are
// asked to draw again when something they show has changed.

enum WidgetLibrary {
    static let group = "group.com.cmlangseth.margins"

    /// One paper, as a widget shows it.
    struct Entry: Codable, Equatable, Identifiable {
        var id: String
        var title: String
        /// "Zavala et al.", for the one line a widget has room for.
        var authors: String
        /// "2026", or empty when the paper has no date.
        var year: String
        var journal: String
        /// Notes and highlights in this paper.
        var notes: Int
        var read: Bool
        var starred: Bool
        var mustRead: Bool
        /// A reading view exists, so tapping the widget can open the paper itself.
        var readable: Bool
        /// The opening of the paper's summary, or of its abstract: what the large widget shows.
        var blurb: String
        /// `true` when `blurb` comes from a summary written into the paper, `false` from the
        /// abstract. The widget says which, so the words are never passed off as the paper's own.
        var blurbIsSummary: Bool

        /// "Zavala et al. · 2026 · bioRxiv", as much of it as there is.
        var byline: String {
            [authors, year, journal].filter { !$0.isEmpty }.joined(separator: " · ")
        }
    }

    struct Snapshot: Codable, Equatable {
        var papers: [Entry]
        var written: Date

        func paper(_ id: String) -> Entry? { papers.first { $0.id == id } }
    }

    /// The file in the App Group container, nil when the group isn't available.
    static var fileURL: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?
            .appendingPathComponent("widget-library.json")
    }

    static func read() -> Snapshot? {
        guard let url = fileURL, let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(Snapshot.self, from: data)
    }

    static func write(_ papers: [Entry]) throws {
        guard let url = fileURL else { return }
        let data = try JSONEncoder().encode(Snapshot(papers: papers, written: Date()))
        try data.write(to: url, options: .atomic)
    }

    /// The first words of a summary or abstract: enough for the large widget, no more. Headings
    /// ("## What the paper asks") are dropped — the widget has no room to show a heading and the
    /// text under it.
    static func blurb(_ text: String, limit: Int = 420) -> String {
        let body = text
            .split(separator: "\n", omittingEmptySubsequences: true)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && !$0.hasPrefix("#") }
            .joined(separator: " ")
        if body.count <= limit { return body }
        // cut at the last sentence that fits, or failing that at a word
        let head = String(body.prefix(limit))
        if let stop = head.range(of: ". ", options: .backwards), head.distance(from: head.startIndex, to: stop.lowerBound) > limit / 2 {
            return String(head[head.startIndex..<stop.lowerBound]) + "."
        }
        if let space = head.range(of: " ", options: .backwards) {
            return String(head[head.startIndex..<space.lowerBound]) + "…"
        }
        return head + "…"
    }
}
