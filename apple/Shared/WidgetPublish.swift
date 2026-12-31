#if os(iOS)
import Foundation
import LuntaCore
import WidgetKit

// Keeping the Home Screen widget's copy of the library up to date (WidgetLibrary.swift).

@MainActor
extension LibraryModel {
    /// Writes what the widgets show, and asks them to draw again when it has changed. Called
    /// from `reload()`, so it runs whenever the library does anything.
    func publishWidgetLibrary() {
        let summaries = lib.paperSummaries()
        // papers kept away from AI aren't offered to widgets (nor shown on the Lock Screen)
        let listed = lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
            .filter { !$0.keepFromAi }
        // the list leaves abstracts out: those of the papers without a summary, in one call
        let abstracts = lib.abstracts(ids: listed.filter { summaries[$0.id] == nil }.map(\.id))
        let entries = listed
            .map { p -> WidgetLibrary.Entry in
                let summary = summaries[p.id]
                return WidgetLibrary.Entry(
                    id: p.id,
                    title: p.meta.title,
                    authors: p.meta.authorLine,
                    year: p.meta.year,
                    journal: p.meta.journal,
                    notes: Int(p.annotationCount),
                    read: p.read,
                    starred: p.starred,
                    mustRead: p.mustRead,
                    readable: p.hasEpub,
                    blurb: WidgetLibrary.blurb(summary ?? abstracts[p.id] ?? ""),
                    blurbIsSummary: summary != nil)
            }
        guard entries != Self.lastWidgetLibrary else { return }
        Self.lastWidgetLibrary = entries
        Task.detached(priority: .utility) {
            try? WidgetLibrary.write(entries)
            WidgetCenter.shared.reloadAllTimelines()
        }
    }

    private static var lastWidgetLibrary: [WidgetLibrary.Entry] = []
}
#endif
