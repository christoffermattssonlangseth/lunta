import SwiftUI
import LuntaCore

/// Find PDF found no PDF it may download, but the paper is free to read on a site that doesn't
/// let apps download its PDFs (PubMed Central): the site to open, and how to bring the PDF in.
/// Shown on the paper's page until it has a PDF.
struct FreeToReadNote: View {
    @EnvironmentObject var model: LibraryModel
    let paper: Paper

    var body: some View {
        if !paper.hasPdf, let at = model.freeToRead[paper.id], let url = URL(string: at.url) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Free to read on \(at.label), but \(at.label) doesn’t let apps download its PDFs.")
                    .font(.callout)
                    .fixedSize(horizontal: false, vertical: true)
                Button { Self.open(url) } label: { Label("Open on \(at.label)", systemImage: "safari") }
                    .buttonStyle(.bordered).tint(.luntaTeal)
                Text(Self.howToAdd)
                    .font(.caption).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 10).fill(Color.luntaTeal.opacity(0.08)))
        }
    }

    #if os(macOS)
    static let howToAdd = "Download the PDF there, then drag it onto this paper (or use Add PDF…)."
    static func open(_ url: URL) { NSWorkspace.shared.open(url) }
    #else
    static let howToAdd = "Download the PDF there, then Share › Lunta, or add it from Files here."
    static func open(_ url: URL) { UIApplication.shared.open(url) }
    #endif
}
