import SwiftUI
import ImageIO

// The figure panel: on an iPad read full screen in landscape (and a 13-inch one in portrait) and in a
// wide reader window on the Mac, the reading view can show the figures beside the text. The panel
// shows the figure the text on screen is about (figureJS's luntaFigures.follow: the mentions in the
// paragraphs on screen, those near the middle counting most, and the figures placed there), with the
// panel the text names marked in its legend ("(B) …"). Tapping a mention in the text pins its figure
// (again: unpinned); tapping the image opens the figure viewer. Not on the iPhone, nor for a paper
// without figures. On or off in the reader's ⋯ menu (iPad) or toolbar (Mac), remembered.

/// The figure the panel shows: the page's figure (as `luntaFigures.data` gives it), the panel the
/// text names, where that panel is described in the legend, and whether it is pinned.
struct FollowedFigure: Equatable {
    var figure: ReaderFigure
    /// The parts of `figure.shown` describing the panel (UTF-16 offsets, as the page counts them).
    var ranges: [NSRange]
    var pinned: Bool
    /// The page's figures.
    var count: Int

    init(_ d: [String: Any]) {
        figure = ReaderFigure(d)
        pinned = d["pinned"] as? Bool ?? false
        count = d["count"] as? Int ?? 0
        ranges = (d["ranges"] as? [[Int]] ?? []).compactMap { r in
            r.count == 2 && r[1] > r[0] ? NSRange(location: r[0], length: r[1] - r[0]) : nil
        }
    }

    static func == (a: FollowedFigure, b: FollowedFigure) -> Bool {
        a.figure.index == b.figure.index && a.figure.panel == b.figure.panel && a.pinned == b.pinned
            && a.ranges == b.ranges && a.figure.shown == b.figure.shown && a.figure.images == b.figure.images
    }

    /// The legend in pieces, each marked if it describes the panel.
    var legend: [(text: String, panel: Bool, title: Int)] {
        let s = figure.shown as NSString, n = s.length
        var out: [(text: String, panel: Bool, title: Int)] = [], at = 0
        let titleEnd = (figure.title as NSString).length
        func piece(_ a: Int, _ b: Int, _ panel: Bool) {
            guard b > a else { return }
            let t = s.substring(with: NSRange(location: a, length: b - a))
            guard !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
            // (the title's characters in this piece, after its leading spaces are trimmed)
            let lead = (t as NSString).length - t.drop(while: { $0.isWhitespace }).utf16.count
            out.append((text: t.trimmingCharacters(in: .whitespacesAndNewlines), panel: panel, title: max(0, min(titleEnd, b) - a - lead)))
        }
        for r in ranges.sorted(by: { $0.location < $1.location }) where r.location >= at && NSMaxRange(r) <= n {
            piece(at, r.location, false)
            piece(r.location, NSMaxRange(r), true)
            at = NSMaxRange(r)
        }
        piece(at, n, false)
        return out
    }
}

enum FigurePanelSetting {
    static let key = "readerFigurePanel"
    /// The reader needs this much room (points) for the panel beside the text.
    static let minWidth: CGFloat = 900
    /// The panel's width in a reader this wide.
    static func width(_ reader: CGFloat) -> CGFloat { min(440, max(320, (reader * 0.36).rounded())) }
}

extension ReaderController {
    /// Shows or hides the figure panel: the page sends the figure to show while it is on.
    func setFigurePanel(_ on: Bool) {
        figurePanelOn = on
        if !on, followed != nil { followed = nil }
        webView?.evaluateJavaScript("window.luntaFigures && luntaFigures.follow && luntaFigures.follow(\(on))")
    }

    /// Pins the figure shown in the panel (or follows the text again).
    func pinFigure(_ pin: Bool) {
        guard let f = followed else { return }
        let panel = f.figure.panel.filter { $0.isLetter }
        webView?.evaluateJavaScript(pin ? "window.luntaFigures && luntaFigures.pin(\(f.figure.index), '\(panel)')"
                                        : "window.luntaFigures && luntaFigures.unpin()")
    }

    /// The panel's figure in the figure viewer (zoom, its legend, marks), with the paper's other figures.
    func openFollowed() {
        guard let f = followed else { return }
        Task {
            var full = await figure(at: f.figure.index) ?? f.figure
            full.panel = f.figure.panel
            onFigure?(full)
        }
    }
}

/// The panel beside the reading view (see the top of this file).
struct FigurePanel: View {
    @ObservedObject var controller: ReaderController
    let theme: ReaderTheme
    @Environment(\.colorScheme) private var systemScheme

    private var scheme: ColorScheme { theme.scheme ?? systemScheme }
    private var background: Color {
        if let page = theme.page { return page }
        #if os(iOS)
        return Color(uiColor: .systemBackground)
        #else
        return Color(nsColor: .textBackgroundColor)
        #endif
    }
    private var ink: Color { theme == .automatic ? .primary : theme.text }

    var body: some View {
        GeometryReader { geo in
            VStack(alignment: .leading, spacing: 0) {
                if let f = controller.followed {
                    header(f)
                    picture(f).frame(maxHeight: geo.size.height * 0.48)
                    legend(f)
                } else {
                    Text("The figure the text is about shows here.")
                        .font(.callout).foregroundStyle(.secondary)
                        .padding(20)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .foregroundStyle(ink)
        .background(background)
        .overlay(alignment: .leading) { Rectangle().fill(Color.secondary.opacity(0.25)).frame(width: 1).ignoresSafeArea() }
        .environment(\.colorScheme, scheme)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Figure panel")
        .accessibilityIdentifier("reader.figurePanel")
    }

    private func header(_ f: FollowedFigure) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(f.figure.label.isEmpty ? "Figure" : f.figure.label)
                    .font(.headline)
                    .lineLimit(1)
                Text(status(f))
                    .font(.caption).foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .accessibilityIdentifier("figurePanel.label")
            Spacer(minLength: 4)
            Button { controller.pinFigure(!f.pinned) } label: {
                Image(systemName: f.pinned ? "pin.fill" : "pin")
                    .font(.body)
                    .foregroundStyle(f.pinned ? Color.accentColor : Color.secondary)
                    .frame(minWidth: 32, minHeight: 32)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain).pointerCue()
            .help(f.pinned ? "Unpin: follow the text again" : "Pin this figure while reading on")
            .accessibilityLabel(f.pinned ? "Unpin Figure" : "Pin Figure")
            .accessibilityHint(f.pinned ? "The panel follows the text again" : "Keeps this figure in the panel while you read on")
            .accessibilityIdentifier("figurePanel.pin")
        }
        .padding(.horizontal, 16).padding(.top, 12).padding(.bottom, 8)
    }

    /// "Panel B · Pinned", "Following the text", "2 of 5"
    private func status(_ f: FollowedFigure) -> String {
        [f.figure.panel.isEmpty ? nil : "Panel \(f.figure.panel)",
         f.pinned ? "Pinned" : "Following the text",
         f.count > 1 ? "\(f.figure.index + 1) of \(f.count)" : nil].compactMap { $0 }.joined(separator: " · ")
    }

    private func picture(_ f: FollowedFigure) -> some View {
        Button { controller.openFollowed() } label: {
            ZStack(alignment: .bottomTrailing) {
                PanelImage(url: f.figure.images.first)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color.white)
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Color.secondary.opacity(0.25)))
                Image(systemName: "arrow.up.left.and.arrow.down.right")
                    .font(.caption.weight(.semibold))
                    .padding(6)
                    .background(.regularMaterial, in: Circle())
                    .padding(6)
                    .accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).pointerCue()
        .padding(.horizontal, 16)
        .help("Open the figure (zoom, marks)")
        .accessibilityLabel("\(f.figure.label.isEmpty ? "Figure" : f.figure.label), image" + (f.figure.images.count > 1 ? ", 1 of \(f.figure.images.count)" : ""))
        .accessibilityHint("Opens the figure full screen")
        .accessibilityIdentifier("figurePanel.image")
    }

    private func legend(_ f: FollowedFigure) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    if f.figure.images.count > 1 {
                        Text("\(f.figure.images.count) images: tap the figure to see them all")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    ForEach(Array(f.legend.enumerated()), id: \.offset) { i, p in
                        piece(p.text, title: p.title)
                            .font(.callout)
                            .lineSpacing(2)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(p.panel ? 8 : 0)
                            .background {
                                if p.panel {
                                    RoundedRectangle(cornerRadius: 6).fill(Color.accentColor.opacity(scheme == .dark ? 0.22 : 0.12))
                                        .overlay(alignment: .leading) { Rectangle().fill(Color.accentColor).frame(width: 3) }
                                        .clipShape(RoundedRectangle(cornerRadius: 6))
                                }
                            }
                            .accessibilityLabel(p.panel ? "Panel \(f.figure.panel): \(p.text)" : p.text)
                            .id(p.panel ? "panel-\(i)" : "text-\(i)")
                    }
                }
                .padding(.horizontal, 16).padding(.vertical, 12)
            }
            .scrollBounceBehavior(.basedOnSize)
            .onChange(of: f, initial: true) { _, now in
                // to the panel's part of the legend (else its start)
                let first = now.legend.firstIndex { $0.panel }
                withAnimation(.easeInOut(duration: 0.25)) {
                    proxy.scrollTo(first.map { "panel-\($0)" } ?? "text-0", anchor: .top)
                }
            }
        }
    }

    /// A piece of the legend, its first `title` characters (the figure's title) in bold.
    private func piece(_ text: String, title: Int) -> Text {
        let ns = text as NSString
        guard title > 0 else { return Text(text) }
        let t = min(title, ns.length)
        var bold = AttributedString(ns.substring(to: t))
        bold.inlinePresentationIntent = .stronglyEmphasized
        return Text(bold + AttributedString(ns.substring(from: t)))
    }
}

/// The panel's image, made to the panel's size off the main thread.
private struct PanelImage: View {
    let url: URL?
    @State private var image: CGImage?

    var body: some View {
        ZStack {
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit().padding(6) }
            else if url == nil { Image(systemName: "photo").font(.largeTitle).foregroundStyle(.gray) }
            else { ProgressView() }
        }
        .task(id: url) {
            image = nil
            guard let url else { return }
            image = await Task.detached(priority: .userInitiated) { () -> CGImage? in
                guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
                let opts: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                             kCGImageSourceThumbnailMaxPixelSize: 1600,
                                             kCGImageSourceCreateThumbnailWithTransform: true]
                return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
            }.value
        }
    }
}
