import AppIntents
import SwiftUI
import WidgetKit

// A paper on the Home Screen: you choose which one when you add the widget (touch and hold it to
// change), and tapping it opens that paper in Lunta. The paper to put next to your desk for a
// week, the one for Thursday's journal club.
//
// The widget never opens the library: it reads the small file the app leaves in the App Group
// (WidgetLibrary.swift), and the app asks it to draw again when anything it shows has changed.

// MARK: - Choosing the paper

/// A paper as the widget's settings offer it.
struct PaperEntity: AppEntity, Identifiable {
    var id: String
    var title: String
    var byline: String

    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Paper")
    static let defaultQuery = PaperEntityQuery()

    var displayRepresentation: DisplayRepresentation {
        byline.isEmpty ? DisplayRepresentation(title: "\(title)")
                       : DisplayRepresentation(title: "\(title)", subtitle: "\(byline)")
    }

    init(_ p: WidgetLibrary.Entry) {
        id = p.id
        title = p.title.isEmpty ? "Untitled" : p.title
        byline = p.byline
    }
}

/// The papers the settings list and search: from the app's file, so no library is opened here.
struct PaperEntityQuery: EntityStringQuery {
    func entities(for identifiers: [String]) async throws -> [PaperEntity] {
        let all = WidgetLibrary.read()?.papers ?? []
        return identifiers.compactMap { id in all.first { $0.id == id }.map(PaperEntity.init) }
    }

    /// Typing in the paper picker: titles, authors and journals.
    func entities(matching string: String) async throws -> [PaperEntity] {
        let q = string.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return try await suggestedEntities() }
        return (WidgetLibrary.read()?.papers ?? [])
            .filter { "\($0.title) \($0.authors) \($0.journal)".lowercased().contains(q) }
            .prefix(50).map(PaperEntity.init)
    }

    /// The list before you type: the papers to read soon first, then starred, then the newest.
    func suggestedEntities() async throws -> [PaperEntity] {
        let all = WidgetLibrary.read()?.papers ?? []
        func rank(_ p: WidgetLibrary.Entry) -> Int { p.mustRead ? 0 : (p.starred ? 1 : 2) }
        return all.enumerated()
            .sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }
            .prefix(30).map { PaperEntity($0.element) }
    }
}

struct PaperWidgetIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Paper"
    static let description = IntentDescription("A paper from your library, a tap away.")

    @Parameter(title: "Paper")
    var paper: PaperEntity?
}

// MARK: - The timeline

struct PaperWidgetProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> PaperWidgetEntry {
        PaperWidgetEntry(paper: WidgetLibrary.Entry(
            id: "", title: "Regulatory T cells in the inflamed spinal cord", authors: "Author et al.",
            year: "2026", journal: "Journal", notes: 4, read: false, starred: false, mustRead: true,
            readable: true, blurb: "", blurbIsSummary: false))
    }

    func snapshot(for configuration: PaperWidgetIntent, in context: Context) async -> PaperWidgetEntry {
        .of(configuration.paper?.id)
    }

    /// One entry that stands until something changes: the app reloads the widgets when it does,
    /// so there is nothing to wake up for.
    func timeline(for configuration: PaperWidgetIntent, in context: Context) async -> Timeline<PaperWidgetEntry> {
        Timeline(entries: [.of(configuration.paper?.id)], policy: .never)
    }
}

struct PaperWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "com.cmlangseth.margins.paper", intent: PaperWidgetIntent.self, provider: PaperWidgetProvider()) {
            PaperWidgetView(entry: $0)
        }
        .configurationDisplayName("Paper")
        .description("One paper from your library, a tap away.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryRectangular])
    }
}

