import SwiftUI
import PDFKit
import LuntaCore

// The iPad reader's panels beside the paper, when the reader is wide enough (its own width, not the
// window's: beside the library's columns it can be much narrower than the window):
// - the navigator, on the left: the reading view's contents, or the PDF's pages and its own outline,
//   shown and hidden with the bar's button;
// - Highlights & Notes or References, on the right, next to the text instead of a sheet over it, so
//   a highlight or a reference can be picked while the text stays in view.
// In a narrower reader Contents, Highlights & Notes and References open as sheets, as on the iPhone.
// What is shown is the window's (scene storage), so two windows can each have their own.

/// The panel on the right of the text.
enum ReaderSidePanel: String {
    case highlights, references
}

/// The navigator's two views of a PDF.
enum PDFNavigatorTab: String, CaseIterable {
    case pages = "Pages", contents = "Contents"
}

/// The panels' sizes, and when they fit beside the text.
enum ReaderPanels {
    /// The text (or the PDF's page) keeps at least this much room beside the panels.
    static let minText: CGFloat = 500
    /// The navigator's width in a reader this wide.
    static func navigatorWidth(_ reader: CGFloat) -> CGFloat { min(320, max(240, (reader * 0.22).rounded())) }
    /// The right-hand panel's width in a reader this wide.
    static func sideWidth(_ reader: CGFloat) -> CGFloat { min(400, max(320, (reader * 0.28).rounded())) }
    /// Two PDF pages side by side need about this much room (each a readable page on an iPad).
    static let spreadWidth: CGFloat = 900
}

/// A panel's top: its title and a close button.
struct ReaderPanelHeader<Accessory: View>: View {
    let title: String
    let closeLabel: String
    let close: () -> Void
    @ViewBuilder var accessory: Accessory

    var body: some View {
        HStack(spacing: 8) {
            Text(title).font(.headline).lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 4)
            accessory
            Button(action: close) {
                Image(systemName: "xmark.circle.fill").symbolRenderingMode(.hierarchical).font(.title3)
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(closeLabel)
            .hoverEffect()
        }
        .padding(.leading, 16).padding(.trailing, 4)
        .frame(minHeight: 48)
    }
}

extension ReaderPanelHeader where Accessory == EmptyView {
    init(title: String, closeLabel: String, close: @escaping () -> Void) {
        self.init(title: title, closeLabel: closeLabel, close: close) { EmptyView() }
    }
}

/// The navigator beside a PDF: its pages (thumbnails that follow the page shown, and move it), and
/// the PDF's own outline when it has one.
struct PDFNavigator: View {
    @ObservedObject var highlighter: PDFHighlighter
    @Binding var tabRaw: String
    let close: () -> Void

    var body: some View {
        let items = PDFOutlineItem.items(highlighter.document)
        let tab: PDFNavigatorTab = items.isEmpty ? .pages : (PDFNavigatorTab(rawValue: tabRaw) ?? .pages)
        VStack(spacing: 0) {
            ReaderPanelHeader(title: items.isEmpty ? "Pages" : tab.rawValue, closeLabel: "Hide Pages", close: close)
            if !items.isEmpty {
                Picker("Show", selection: Binding(get: { tab }, set: { tabRaw = $0.rawValue })) {
                    ForEach(PDFNavigatorTab.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented).labelsHidden()
                .padding(.horizontal, 12).padding(.bottom, 8)
            }
            Divider()
            switch tab {
            case .pages:
                if let view = highlighter.view, highlighter.document != nil {
                    PDFThumbnailsIOS(pdfView: view)
                        .accessibilityIdentifier("reader.pdfPages")
                } else {
                    ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            case .contents:
                List(items) { item in
                    Button { item.go(in: highlighter.view) } label: {
                        Text(item.label).lineLimit(3)
                            .font(item.level == 0 ? .body.weight(.medium) : .callout)
                            .foregroundStyle(item.level == 0 ? .primary : .secondary)
                            .padding(.leading, CGFloat(item.level) * 12)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                .listStyle(.plain)
            }
        }
        .background(Color(uiColor: .secondarySystemBackground))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("reader.navigator")
    }
}

/// Page thumbnails that follow (and move) the PDF view, in a column.
struct PDFThumbnailsIOS: UIViewRepresentable {
    let pdfView: PDFView

    func makeUIView(context: Context) -> Fitted {
        let t = Fitted()
        t.pdfView = pdfView
        t.layoutMode = .vertical
        t.backgroundColor = .clear
        t.contentInset = UIEdgeInsets(top: 12, left: 0, bottom: 12, right: 0)
        return t
    }

    func updateUIView(_ t: Fitted, context: Context) {
        if t.pdfView !== pdfView { t.pdfView = pdfView }
    }

    /// Thumbnails as wide as the panel lets them be, in a page's shape (A4 or Letter).
    final class Fitted: PDFThumbnailView {
        override func layoutSubviews() {
            super.layoutSubviews()
            guard bounds.width > 0 else { return }
            let w = max(80, bounds.width - 64).rounded()
            let size = CGSize(width: w, height: (w * 1.3).rounded())
            if thumbnailSize != size { thumbnailSize = size }
        }
    }
}

/// The navigator beside the reading view: the paper's contents.
struct ContentsNavigator: View {
    let book: EpubBook
    let current: String?
    let go: (String) -> Void
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            ReaderPanelHeader(title: "Contents", closeLabel: "Hide Contents", close: close)
            Divider()
            ContentsList(book: book, current: current, go: go)
        }
        .background(Color(uiColor: .secondarySystemBackground))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("reader.navigator")
    }
}

/// Highlights & Notes or References beside the text.
struct ReaderSidePanelView<Content: View>: View {
    let panel: ReaderSidePanel
    let close: () -> Void
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 0) {
            ReaderPanelHeader(title: panel == .highlights ? "Highlights & Notes" : "References",
                              closeLabel: panel == .highlights ? "Hide Highlights & Notes" : "Hide References", close: close)
            Divider()
            content
        }
        .background(Color(uiColor: .systemBackground))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(panel == .highlights ? "reader.highlightsPanel" : "reader.referencesPanel")
    }
}
