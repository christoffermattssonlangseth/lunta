#if DEBUG
import SwiftUI
import WidgetKit

/// The Home Screen widget's sizes, drawn in the app so the layout check can photograph them
/// (`-widgetPreview`): a widget runs in its own process on a real Home Screen, where no UI test
/// can reach it. Never shown to anyone using Lunta — DEBUG only, and only on that argument.
struct WidgetPreviewScreen: View {
    /// What the widget would show for each paper in the library, plus the three empty states.
    private var cases: [(String, PaperWidgetEntry)] {
        // papers that fill the widget (a summary, an abstract, notes) first: those are the ones
        // worth looking at in the check
        let papers = (WidgetLibrary.read()?.papers ?? []).sorted {
            ($0.blurbIsSummary ? 0 : ($0.blurb.isEmpty ? 2 : 1), -$0.notes)
                < ($1.blurbIsSummary ? 0 : ($1.blurb.isEmpty ? 2 : 1), -$1.notes)
        }
        var out: [(String, PaperWidgetEntry)] = papers.prefix(3).map { ($0.title, PaperWidgetEntry(paper: $0)) }
        out.append(("No paper chosen", PaperWidgetEntry(missing: .noChoice)))
        out.append(("No library yet", PaperWidgetEntry(missing: .noLibrary)))
        out.append(("Paper gone", PaperWidgetEntry(missing: .gone)))
        return out
    }

    // the widget sizes on a 6.1" iPhone
    private static let sizes: [(WidgetFamily, CGSize)] = [
        (.systemSmall, CGSize(width: 170, height: 170)),
        (.systemMedium, CGSize(width: 364, height: 170)),
        (.systemLarge, CGSize(width: 364, height: 382)),
        (.accessoryRectangular, CGSize(width: 160, height: 72)),
    ]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                ForEach(Array(cases.enumerated()), id: \.offset) { _, c in
                    VStack(alignment: .leading, spacing: 10) {
                        Text(c.0).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        ForEach(Array(Self.sizes.enumerated()), id: \.offset) { _, s in
                            PaperWidgetView(entry: c.1, shownAs: s.0)
                                .padding(14)
                                .frame(width: s.1.width, height: s.1.height, alignment: .topLeading)
                                .background(RoundedRectangle(cornerRadius: 22, style: .continuous).fill(.background))
                                .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(.quaternary))
                        }
                    }
                }
            }
            .padding()
        }
        .background(Color(.systemGroupedBackground))
        .accessibilityIdentifier("widget-preview")
    }
}
#endif
