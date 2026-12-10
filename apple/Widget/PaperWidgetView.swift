import SwiftUI
import WidgetKit

// What the Home Screen widget looks like. In its own file because the app draws it too: the
// layout check (iOSUITests, `-widgetPreview`) photographs the three sizes, which nothing else
// could do — a widget can't be driven by a UI test.

struct PaperWidgetEntry: TimelineEntry {
    var date = Date()
    /// The paper to show; nil when there is nothing to show and `missing` says why.
    var paper: WidgetLibrary.Entry?
    var missing: Missing?

    enum Missing {
        /// The widget was added but no paper chosen yet (iOS adds it with empty settings).
        case noChoice
        /// Lunta hasn't left its file yet: it has never been opened on this device, or not since
        /// the widget was installed.
        case noLibrary
        /// The chosen paper has been deleted, or the library moved to another one.
        case gone
    }

    /// What to show for the paper chosen in the widget's settings (nil: none chosen yet).
    static func of(_ chosen: String?) -> PaperWidgetEntry {
        guard let snapshot = WidgetLibrary.read() else { return PaperWidgetEntry(missing: .noLibrary) }
        guard let chosen else {
            // nothing chosen: show the paper the settings would have offered first, so a
            // freshly dropped widget isn't empty
            if let first = snapshot.firstSuggestion { return PaperWidgetEntry(paper: first) }
            return PaperWidgetEntry(missing: .noChoice)
        }
        guard let p = snapshot.paper(chosen) else { return PaperWidgetEntry(missing: .gone) }
        return PaperWidgetEntry(paper: p)
    }
}

private extension WidgetLibrary.Snapshot {
    /// The paper the settings would offer first (see `suggestedEntities`).
    var firstSuggestion: WidgetLibrary.Entry? {
        func rank(_ p: WidgetLibrary.Entry) -> Int { p.mustRead ? 0 : (p.starred ? 1 : 2) }
        return papers.enumerated()
            .min { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }?.element
    }
}

// MARK: - What it looks like

struct PaperWidgetView: View {
    @Environment(\.widgetFamily) private var widgetFamily
    let entry: PaperWidgetEntry
    /// The size to draw, when the view isn't in a widget: the layout check's preview screen.
    var shownAs: WidgetFamily?

    private var family: WidgetFamily { shownAs ?? widgetFamily }

    var body: some View {
        content
            .widgetURL(entry.paper.flatMap(Self.link))
            .containerBackground(.background, for: .widget)
    }

    /// Tapping the widget: the app opens this paper (LuntaiOSApp handles lunta://open?id=…).
    static func link(_ p: WidgetLibrary.Entry) -> URL? {
        guard !p.id.isEmpty else { return nil }
        var c = URLComponents()
        c.scheme = "lunta"
        c.host = "open"
        c.queryItems = [URLQueryItem(name: "id", value: p.id)]
        return c.url
    }

    @ViewBuilder private var content: some View {
        if let p = entry.paper {
            switch family {
            case .accessoryRectangular: accessory(p)
            case .systemSmall: small(p)
            case .systemLarge: large(p)
            default: medium(p)
            }
        } else {
            empty
        }
    }

    // MARK: sizes

    private func small(_ p: WidgetLibrary.Entry) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            header(p)
            Text(p.title).font(.system(.subheadline, design: .serif).weight(.semibold))
                .lineLimit(4).minimumScaleFactor(0.85).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Text([p.year, p.journal].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.caption2).foregroundStyle(.secondary).lineLimit(1)
            state(p)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .padding(2)
    }

    private func medium(_ p: WidgetLibrary.Entry) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            header(p)
            Text(p.title).font(.system(.headline, design: .serif))
                .lineLimit(3).minimumScaleFactor(0.9).fixedSize(horizontal: false, vertical: true)
            Text(p.byline).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            Spacer(minLength: 0)
            state(p)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .padding(2)
    }

    private func large(_ p: WidgetLibrary.Entry) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            header(p)
            Text(p.title).font(.system(.headline, design: .serif))
                .lineLimit(4).fixedSize(horizontal: false, vertical: true)
            Text(p.byline).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            if !p.blurb.isEmpty {
                Divider()
                Text(p.blurbIsSummary ? "SUMMARY" : "ABSTRACT")
                    .font(.caption2.weight(.semibold)).foregroundStyle(.secondary).tracking(0.6)
                Text(p.blurb).font(.caption).foregroundStyle(.primary)
                    .lineLimit(9).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
            state(p)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .padding(2)
    }

    /// The Lock Screen and StandBy: no colour, no background, two or three lines of room.
    private func accessory(_ p: WidgetLibrary.Entry) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(p.title).font(.headline).lineLimit(2)
            Text(p.byline).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
    }

    // MARK: pieces

    private func header(_ p: WidgetLibrary.Entry) -> some View {
        HStack(spacing: 4) {
            Image(systemName: "text.book.closed").imageScale(.small)
            Text("Lunta").font(.caption2.weight(.semibold)).tracking(0.4)
            Spacer(minLength: 0)
            if p.mustRead { Image(systemName: "flag.fill").imageScale(.small) }
            else if p.starred { Image(systemName: "star.fill").imageScale(.small) }
        }
        .foregroundStyle(Color.luntaTeal)
    }

    private func state(_ p: WidgetLibrary.Entry) -> some View {
        HStack(spacing: 5) {
            if p.read { Pill(text: "Read", icon: "checkmark") }
            else if p.mustRead { Pill(text: "To read", icon: "flag", color: .luntaCopper) }
            if p.notes > 0 { Pill(text: "\(p.notes) note\(p.notes == 1 ? "" : "s")", icon: "highlighter") }
            Spacer(minLength: 0)
        }
    }

    private var empty: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 4) {
                Image(systemName: "text.book.closed").imageScale(.small)
                Text("Lunta").font(.caption2.weight(.semibold)).tracking(0.4)
            }
            .foregroundStyle(Color.luntaTeal)
            Text(title).font(.system(.subheadline, design: .serif)).fixedSize(horizontal: false, vertical: true)
            Text(detail).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .padding(2)
    }

    private var title: String {
        switch entry.missing {
        case .noLibrary: return "No library yet"
        case .gone: return "That paper has gone"
        default: return "Choose a paper"
        }
    }

    private var detail: String {
        switch entry.missing {
        case .noLibrary: return "Open Lunta once, and this widget can show a paper from your library."
        case .gone: return "It isn't in your library any more. Touch and hold to choose another."
        default: return "Touch and hold this widget, then pick the paper to keep here."
        }
    }
}
