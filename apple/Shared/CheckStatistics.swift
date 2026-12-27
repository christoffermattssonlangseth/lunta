import LuntaCore
import SwiftUI

/// **Check Statistics** (the reader's ⋯ menu): the p-values the paper reports, recomputed from their
/// test statistics as statcheck does (the core's `check_statistics`: t, F, χ², r and z in APA style,
/// two-tailed, rounding allowed). Each result with its verdict; choosing one finds it in the paper.
/// Nothing leaves the device.
struct CheckStatisticsList: View {
    @EnvironmentObject var model: LibraryModel
    let paperID: String
    /// Show a result in the paper: its text and which of the results with that text it is (from 0).
    let onShow: (String, Int) -> Void
    @State private var results: [StatResult]?

    var body: some View {
        Group {
            if let results {
                if results.isEmpty {
                    ContentUnavailableView {
                        Label("No Statistics Found", systemImage: "function")
                    } description: {
                        Text(model.fileURL(paperID, .fulltext) == nil
                             ? "This paper has no reading view on this device to check."
                             : "No results written as t(df) = x, F(df1, df2) = x, χ²(df) = x, r(df) = x or z = x with a p-value were found in the paper's text.")
                    }
                } else {
                    List {
                        Section {
                            ForEach(Array(results.enumerated()), id: \.offset) { i, r in
                                Button { onShow(r.text, occurrence(i, in: results)) } label: { row(r) }
                                    .buttonStyle(.plain)
                                    .accessibilityIdentifier("statcheck-row-\(i)")
                            }
                        } header: {
                            Text(summary(results))
                        } footer: {
                            Text("Each p-value recomputed from its test statistic (two-tailed for t, r and z), allowing for the rounding of both. A decision error is an inconsistency that changes significance at .05. Tables, and mistakes in the reading view's text (a lost minus sign), can mislead: check against the PDF.")
                        }
                    }
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task {
            let lib = model.lib, id = paperID
            results = await Task.detached { lib.checkStatistics(paperId: id) }.value
        }
    }

    private func row(_ r: StatResult) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Self.badge(r.verdict)
            VStack(alignment: .leading, spacing: 3) {
                Text(r.text.split(whereSeparator: \.isWhitespace).joined(separator: " "))
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.primary)
                Text("\(Self.verdictName(r.verdict)) · recomputed \(Self.pLabel(r.computedP))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
        .padding(.vertical, 2)
    }

    /// Which of the results with the same text this one is (find shows the n-th place of the text).
    private func occurrence(_ i: Int, in all: [StatResult]) -> Int {
        all[..<i].filter { $0.text == all[i].text }.count
    }

    private func summary(_ all: [StatResult]) -> String {
        let bad = all.filter { $0.verdict == .inconsistent }.count
        let errors = all.filter { $0.verdict == .decisionError }.count
        var s = all.count == 1 ? "1 result" : "\(all.count) results"
        if bad + errors == 0 { return s + ", all consistent" }
        if bad > 0 { s += ", \(bad) inconsistent" }
        if errors > 0 { s += errors == 1 ? ", 1 decision error" : ", \(errors) decision errors" }
        return s
    }

    static func verdictName(_ v: StatVerdict) -> String {
        switch v {
        case .consistent: return "Consistent"
        case .consistentOneTailed: return "Consistent if one-tailed"
        case .inconsistent: return "Inconsistent"
        case .decisionError: return "Decision error"
        }
    }

    static func badge(_ v: StatVerdict) -> some View {
        let (symbol, color): (String, Color) = switch v {
        case .consistent: ("checkmark.circle.fill", .green)
        case .consistentOneTailed: ("checkmark.circle", .green)
        case .inconsistent: ("exclamationmark.triangle.fill", .orange)
        case .decisionError: ("xmark.octagon.fill", .red)
        }
        return Image(systemName: symbol).foregroundStyle(color).accessibilityLabel(verdictName(v))
    }

    /// "p = .036", "p < .001" as APA writes them.
    static func pLabel(_ p: Double) -> String {
        if p < 0.001 { return "p < .001" }
        var s = String(format: "%.3f", p)
        if s.hasPrefix("0") { s.removeFirst() }
        return "p = " + s
    }
}
