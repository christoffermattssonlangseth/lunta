import SwiftUI
import LuntaCore

/// Said above the search results while the search index is still being made after opening a
/// large library (issue #7): results may be missing papers until it is done.
struct PreparingSearchNote: View {
    @EnvironmentObject var model: LibraryModel

    var body: some View {
        if let p = model.searchProgress, !model.query.trimmingCharacters(in: .whitespaces).isEmpty, model.source != .discover {
            HStack(spacing: 8) {
                ProgressView(value: Double(p.done), total: Double(max(p.total, 1)))
                    .progressViewStyle(.circular).controlSize(.small)
                Text("Preparing search… \(p.done.formatted()) of \(p.total.formatted()) papers. Some results may be missing until it's done.")
                    .font(.callout).foregroundStyle(Color.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12).padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.secondary.opacity(0.08))
            .accessibilityElement(children: .combine)
        }
    }
}
