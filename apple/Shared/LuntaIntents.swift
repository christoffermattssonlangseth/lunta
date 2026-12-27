import AppIntents
import Foundation
import LuntaCore

// Lunta's actions in Shortcuts (and Siri, Spotlight's actions, the Action button): Add Paper,
// Find Papers, Copy Citation, Get Highlights and Open Paper, on the Mac, iPhone and iPad.
//
// An action can run when Lunta isn't open. Then the system starts the app for it, on the iPhone
// and iPad in the background, without a window, so the library can't come through a view: the
// actions wait for the app's one ModelHolder (`ModelHolder.shared`, LuntaApp.swift and
// LuntaiOSApp.swift) to open it, as it does at every launch, for up to half a minute. Opening the
// app in front for each of them (openAppWhenRun) would work too, but would pull you out of
// whatever you were doing to copy a citation; only Open Paper does. A library that can't be opened
// without you (the first launch's question where to keep it, a folder that isn't there) gives an
// error that says to open Lunta.
//
// The widget's paper picker (Widget/PaperWidget.swift) has an entity of its own, answered from the
// small file the app leaves it; these are answered from the library itself.

// MARK: - The library, for an action

enum LuntaIntentError: Error, CustomLocalizedStringResourceConvertible {
    case libraryNotOpen
    case paperNotFound
    case notAdded(String)

    var localizedStringResource: LocalizedStringResource {
        switch self {
        case .libraryNotOpen: return "Lunta couldn't open your library. Open Lunta, then try again."
        case .paperNotFound: return "That paper isn't in your Lunta library."
        case .notAdded(let s): return "Lunta couldn't add “\(s)”."
        }
    }
}

@MainActor
enum IntentLibrary {
    /// The open library, waiting for it if the app is still opening it (it may have been started
    /// for this action).
    static func model() async throws -> LibraryModel {
        let holder = ModelHolder.shared
        for _ in 0..<120 {
            if let m = holder.model { return m }
            // waiting for you (where to keep the library) or failed: no use waiting
            if holder.asking != nil || holder.error != nil { break }
            #if os(macOS)
            if holder.folderUnavailable != nil { break }
            #endif
            try? await Task.sleep(for: .milliseconds(250))
        }
        throw LuntaIntentError.libraryNotOpen
    }

    /// (Papers kept away from AI aren't there for Shortcuts and Siri, which Apple Intelligence
    /// drives: not found, not searched, not suggested.)
    static func paper(_ id: String) async throws -> Paper {
        guard let p = try await model().paper(id), !p.keepFromAi else { throw LuntaIntentError.paperNotFound }
        return p
    }

    static func entities(_ ids: [String]) async throws -> [PaperAppEntity] {
        let m = try await model()
        return ids.compactMap { m.paper($0) }.filter { !$0.keepFromAi }.map(PaperAppEntity.init)
    }

    /// The library's search (titles, authors, journals, and the rest it searches), best first.
    static func search(_ text: String, limit: Int = 50) async throws -> [PaperAppEntity] {
        let q = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let m = try await model()
        guard !q.isEmpty else { return suggested(m) }
        let lib = m.lib
        let hits = (try? await Task.detached(priority: .userInitiated) { try lib.search(query: q, limit: UInt32(limit)) }.value) ?? []
        return hits.filter { !$0.paper.keepFromAi }.map { PaperAppEntity($0.paper) }
    }

    /// Before anything is typed: the newest papers.
    static func suggested(_ m: LibraryModel) -> [PaperAppEntity] {
        m.lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
            .filter { !$0.keepFromAi }.prefix(30).map(PaperAppEntity.init)
    }
}

// MARK: - A paper

struct PaperAppEntity: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Paper")
    static let defaultQuery = PaperAppEntityQuery()

    var id: String
    @Property(title: "Title") var title: String
    @Property(title: "Authors") var authors: String
    @Property(title: "Year") var year: String
    /// "Kukanja et al. · 2024", under the title.
    var byline: String

    var displayRepresentation: DisplayRepresentation {
        byline.isEmpty ? DisplayRepresentation(title: "\(title)")
                       : DisplayRepresentation(title: "\(title)", subtitle: "\(byline)")
    }

    init(_ p: Paper) {
        // (the plain stored properties first, then the @Property ones, which go through self)
        id = p.id
        byline = [p.meta.authorLine, p.meta.year].filter { !$0.isEmpty }.joined(separator: " · ")
        let t = p.meta.title
        title = t.isEmpty ? "Untitled" : t
        authors = p.meta.authors.joined(separator: ", ")
        year = p.meta.year
    }
}

struct PaperAppEntityQuery: EntityStringQuery {
    func entities(for identifiers: [String]) async throws -> [PaperAppEntity] {
        try await IntentLibrary.entities(identifiers)
    }

    func entities(matching string: String) async throws -> [PaperAppEntity] {
        try await IntentLibrary.search(string)
    }

    func suggestedEntities() async throws -> [PaperAppEntity] {
        try await IntentLibrary.search("")
    }
}

// MARK: - Actions

struct AddPaperIntent: AppIntent {
    static let title: LocalizedStringResource = "Add Paper"
    static let description = IntentDescription("Adds a paper to your Lunta library by its DOI, PubMed ID, arXiv ID or link. Its PDF and reading view follow, as when you add it in Lunta.")

    @Parameter(title: "DOI, PubMed ID, arXiv ID or Link")
    var input: String

    static var parameterSummary: some ParameterSummary { Summary("Add \(\.$input) to Lunta") }

    @MainActor
    func perform() async throws -> some IntentResult & ReturnsValue<PaperAppEntity> & ProvidesDialog {
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        let model = try await IntentLibrary.model()
        // the app's own Add: in the library at once, its details, PDF and reading view after
        guard let id = await model.startAdd(text) else { throw LuntaIntentError.notAdded(text) }
        // its details, for the answer: a few seconds as a rule. The PDF and reading view aren't
        // waited for; if the app is closed before they're in, the add goes on at the next launch
        // (LibraryModel.resumeAdds).
        for _ in 0..<60 {
            guard let s = model.preparing[id], s.hasPrefix("Finding the details") || s.hasPrefix("Finding the paper") || s.hasPrefix("Reading ")
            else { break }
            try? await Task.sleep(for: .milliseconds(250))
        }
        guard let p = model.paper(id) else { throw LuntaIntentError.notAdded(text) }
        let entity = PaperAppEntity(p)
        return .result(value: entity, dialog: "Added “\(entity.title)” to Lunta.")
    }
}

struct FindPapersIntent: AppIntent {
    static let title: LocalizedStringResource = "Find Papers"
    static let description = IntentDescription("Searches your Lunta library and gives the papers found, best first.")

    @Parameter(title: "Search")
    var text: String

    static var parameterSummary: some ParameterSummary { Summary("Find papers matching \(\.$text)") }

    @MainActor
    func perform() async throws -> some IntentResult & ReturnsValue<[PaperAppEntity]> {
        .result(value: try await IntentLibrary.search(text))
    }
}

/// Copy Citation's styles: those Copy Citation and the Cite menu offer first.
enum CitationStyleAppEnum: String, AppEnum {
    case apa, vancouver, nature, harvard, chicago, mla, ieee

    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Citation Style")
    static let caseDisplayRepresentations: [CitationStyleAppEnum: DisplayRepresentation] = [
        .apa: "APA", .vancouver: "Vancouver", .nature: "Nature", .harvard: "Harvard",
        .chicago: "Chicago", .mla: "MLA", .ieee: "IEEE",
    ]

    var style: CitationStyle {
        switch self {
        case .apa: return .apa
        case .vancouver: return .vancouver
        case .nature: return .nature
        case .harvard: return .harvard
        case .chicago: return .chicago
        case .mla: return .mla
        case .ieee: return .ieee
        }
    }
}

struct CopyCitationIntent: AppIntent {
    static let title: LocalizedStringResource = "Copy Citation"
    static let description = IntentDescription("Gives a paper's reference in a citation style, and copies it.")

    @Parameter(title: "Paper")
    var paper: PaperAppEntity

    @Parameter(title: "Style", default: .apa)
    var style: CitationStyleAppEnum

    @Parameter(title: "Copy to Clipboard", default: true)
    var copy: Bool

    static var parameterSummary: some ParameterSummary { Summary("Citation of \(\.$paper) in \(\.$style)") }

    @MainActor
    func perform() async throws -> some IntentResult & ReturnsValue<String> {
        let model = try await IntentLibrary.model()
        _ = try await IntentLibrary.paper(paper.id)
        // the same reference as the app's Copy Citation (the core's styles); the core marks
        // italics and bold as Markdown, which the Mac copies as rich text, as its Cite menu does
        let markdown = model.citation(paper.id, style.style)
        let plain = Self.plain(markdown)
        if copy {
            #if os(macOS)
            copyCitation(markdown)   // Mac/JournalStyles.swift: rich text and plain
            #else
            copyText(plain)
            #endif
        }
        return .result(value: plain)
    }

    /// The reference without its Markdown marks (`**bold**`, `*italic*`).
    static func plain(_ markdown: String) -> String {
        markdown.replacingOccurrences(of: #"\*\*(.+?)\*\*"#, with: "$1", options: .regularExpression)
            .replacingOccurrences(of: #"\*(.+?)\*"#, with: "$1", options: .regularExpression)
    }
}

struct GetHighlightsIntent: AppIntent {
    static let title: LocalizedStringResource = "Get Highlights"
    static let description = IntentDescription("Gives a paper's highlights and notes as text (Markdown), in the paper's order.")

    @Parameter(title: "Paper")
    var paper: PaperAppEntity

    static var parameterSummary: some ParameterSummary { Summary("Highlights and notes in \(\.$paper)") }

    @MainActor
    func perform() async throws -> some IntentResult & ReturnsValue<String> {
        let model = try await IntentLibrary.model()
        let p = try await IntentLibrary.paper(paper.id)
        // what the highlights list's Copy All as Markdown gives (Highlights.swift): the paper's
        // summary left out, as there
        let list = model.annotations(p.id).filter { !$0.isPaperSummary }
            .sorted { AnnotationsList.order($0) < AnnotationsList.order($1) }
        return .result(value: list.isEmpty ? "" : AnnotationsList.markdown(list, p))
    }
}

struct OpenPaperIntent: AppIntent {
    static let title: LocalizedStringResource = "Open Paper"
    static let description = IntentDescription("Opens a paper in Lunta.")
    /// (the one action that brings Lunta to the front: opening is the point)
    static let openAppWhenRun = true

    @Parameter(title: "Paper")
    var paper: PaperAppEntity

    static var parameterSummary: some ParameterSummary { Summary("Open \(\.$paper)") }

    @MainActor
    func perform() async throws -> some IntentResult {
        // opened as a Spotlight result is: once the library screen is up (PaperActivity.swift)
        #if os(macOS)
        PaperRequests.shared.ask(paper.id)
        #else
        OpenFromOutside.shared.open(paper.id, scene: nil)
        #endif
        return .result()
    }
}

// MARK: - Suggested in Shortcuts and Siri

struct LuntaShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(intent: AddPaperIntent(),
                    phrases: ["Add a paper to \(.applicationName)", "Save a paper in \(.applicationName)"],
                    shortTitle: "Add Paper", systemImageName: "plus")
        AppShortcut(intent: FindPapersIntent(),
                    phrases: ["Find papers in \(.applicationName)", "Search \(.applicationName)"],
                    shortTitle: "Find Papers", systemImageName: "magnifyingglass")
        AppShortcut(intent: CopyCitationIntent(),
                    phrases: ["Copy a citation from \(.applicationName)", "Cite a paper with \(.applicationName)"],
                    shortTitle: "Copy Citation", systemImageName: "quote.opening")
        AppShortcut(intent: GetHighlightsIntent(),
                    phrases: ["Get highlights from \(.applicationName)"],
                    shortTitle: "Get Highlights", systemImageName: "highlighter")
        AppShortcut(intent: OpenPaperIntent(),
                    phrases: ["Open a paper in \(.applicationName)"],
                    shortTitle: "Open Paper", systemImageName: "doc.text")
    }
}
