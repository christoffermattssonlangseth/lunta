import SwiftUI
import ImageIO
import LuntaCore

// Find a Paper by Its Figure: the figures and tables of a folder (a tag, the papers listed, the
// whole library) as a grid of thumbnails, and a search of their captions. The core reads the
// reading views' figures into this device's index (core/src/figures.rs); the images are the
// reading view's own. Tap a figure: its paper opens at it, in the figure viewer (a table: the
// reading view scrolled to it).

/// The papers whose figures to show, and what to call them ("“Thesis”", "the library").
struct FiguresRequest: Identifiable {
    let id = UUID()
    let ids: [String]
    let scope: String
}

@MainActor
final class FiguresUI: ObservableObject {
    static let shared = FiguresUI()
    @Published var request: FiguresRequest?

    func open(_ ids: [String], scope: String) {
        request = FiguresRequest(ids: ids, scope: scope)
    }
}

extension LibraryModel {
    /// Figures of the papers the list shows (a folder, a tag, a search, the library).
    func figuresOfList() {
        FiguresUI.shared.open(papers.map(\.id), scope: outlineScope)
    }
}

/// A figure Open in Paper asked for: shown once its paper's reading view is ready.
struct FigureTarget {
    let label: String
    let image: String
    let isTable: Bool
}

extension HighlightJump {
    @MainActor private static var figures: [String: FigureTarget] = [:]

    /// Show this figure in its paper (the figure grid): the reader that has it open shows it now,
    /// one that opens shows it once loaded.
    @MainActor static func request(paper: String, figure: FigureTarget) {
        figures[paper] = figure
        NotificationCenter.default.post(name: .luntaShowHighlight, object: paper)
    }

    @MainActor static func hasFigure(_ paper: String) -> Bool { figures[paper] != nil }
    @MainActor static func takeFigure(_ paper: String) -> FigureTarget? { figures.removeValue(forKey: paper) }
}

/// "Figure 3", "Fig. 3" and "FIGURE 3." are one figure (as core figmark::label_key).
private func figureLabelKey(_ s: String) -> String {
    let k = String(s.lowercased().filter { $0.isLetter || $0.isNumber })
    return k.replacingOccurrences(of: "figures", with: "fig").replacingOccurrences(of: "figure", with: "fig").replacingOccurrences(of: "figs", with: "fig")
}

extension ReaderController {
    /// Opens the figure viewer at this figure of the page (by its image, else its label); a table,
    /// or a figure the viewer doesn't have, is scrolled to in the text. Tried again for a moment
    /// while the page is still listing its figures.
    func showFigure(_ t: FigureTarget) {
        Task { @MainActor in
            if !t.isTable {
                for _ in 0..<6 where figures.isEmpty { try? await Task.sleep(for: .milliseconds(300)) }
                let name = (t.image as NSString).lastPathComponent
                let i = figures.firstIndex(where: { f in !name.isEmpty && f.images.contains { $0.lastPathComponent == name } })
                    ?? figures.firstIndex(where: { !t.label.isEmpty && figureLabelKey($0.label) == figureLabelKey(t.label) })
                if let i, var f = await figure(at: i) ?? figures[safe: i] {
                    if f.set.isEmpty { f.set = figures }
                    if !name.isEmpty, let k = f.images.firstIndex(where: { $0.lastPathComponent == name }) { f.start = k }
                    onFigure?(f)
                    return
                }
            }
            scrollToCaption(t.label)
        }
    }

    /// The text at the caption that starts with this label ("Table 2").
    private func scrollToCaption(_ label: String) {
        guard !label.isEmpty, let data = try? JSONEncoder().encode(label), let json = String(data: data, encoding: .utf8) else { return }
        webView?.evaluateJavaScript("""
        (function(l){
          function k(s){ return (s || '').toLowerCase().replace(/[^a-z0-9]/g, ''); }
          var want = k(l), els = document.querySelectorAll('figcaption, .caption, table > caption');
          for (var i = 0; i < els.length; i++) {
            if (k(els[i].textContent).indexOf(want) !== 0) continue;
            var b = els[i].closest('.table-wrap, figure, table') || els[i];
            if (window.luntaMarkJump) luntaMarkJump();
            b.scrollIntoView({ behavior: window.__luntaReduceMotion ? 'instant' : 'smooth', block: 'start' });
            return true;
          }
          return false;
        })(\(json))
        """)
    }
}

/// The sheet: the scope's figures as a grid, or those whose caption matches the search.
struct FiguresView: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    let request: FiguresRequest

    @State private var query = ""
    @State private var all: [PaperFigure] = []
    @State private var hits: [FigureHit]?
    @State private var loading = true
    @State private var tablesToo = true

    /// A grid of more than this many is cut (searching narrows it).
    private let most = 600

    var body: some View {
        NavigationStack {
            content
                .navigationTitle("Figures")
                #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
                #endif
                .searchable(text: $query, prompt: "Search Captions")
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                    ToolbarItem(placement: .primaryAction) {
                        Toggle(isOn: $tablesToo) { Label("Show Tables", systemImage: "tablecells") }
                            .help("Show tables too")
                    }
                }
        }
        #if os(macOS)
        .frame(minWidth: 720, idealWidth: 900, minHeight: 520, idealHeight: 680)
        #endif
        .task { await loadAll() }
        .task(id: query) { await search() }
    }

    /// A figure in the grid, with the search's snippet of its caption.
    private struct Item: Identifiable {
        let figure: PaperFigure
        let snippet: String?
        var id: String { figure.key }
    }

    private var shown: [Item] {
        let list = hits.map { $0.map { Item(figure: $0.figure, snippet: $0.snippet) } } ?? all.map { Item(figure: $0, snippet: nil) }
        return Array(list.filter { tablesToo || $0.figure.kind == .figure }.prefix(most))
    }

    @ViewBuilder private var content: some View {
        let items = shown
        if loading && items.isEmpty {
            ProgressView("Reading the figures of \(request.scope)…").frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if items.isEmpty {
            ContentUnavailableView(hits != nil ? "No Captions Match" : "No Figures",
                                   systemImage: "photo.on.rectangle.angled",
                                   description: Text(hits != nil ? "No figure or table caption in \(request.scope) has “\(query)”."
                                                     : "None of the papers in \(request.scope) has a reading view with figures on this device."))
        } else {
            ScrollView {
                Text(summary(items.count)).font(.footnote).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal).padding(.top, 8)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 170, maximum: 260), spacing: 14)], alignment: .leading, spacing: 18) {
                    ForEach(items) { item in
                        Button { open(item.figure) } label: {
                            FigureCard(figure: item.figure, snippet: item.snippet, paper: paperLine(item.figure.paperId))
                        }
                        .buttonStyle(.plain)
                        .help("Open the paper at \(item.figure.label)")
                    }
                }
                .padding()
            }
        }
    }

    private func summary(_ n: Int) -> String {
        let what = n == 1 ? "1 figure" : "\(n) figures"
        let cut = (hits?.count ?? all.count) > most ? " (the first \(most); search to narrow)" : ""
        return hits != nil ? "\(what) with “\(query)” in \(request.scope)\(cut)" : "\(what) in \(request.scope)\(cut)"
    }

    private func paperLine(_ id: String) -> String {
        guard let p = model.paper(id) else { return "" }
        let first = p.meta.authors.first.map { familyName(name: $0) } ?? ""
        let who = p.meta.authors.count > 2 ? "\(first) et al." : p.meta.authors.count == 2 ? "\(first) & \(familyName(name: p.meta.authors[1]))" : first
        let by = [who, p.meta.year].filter { !$0.isEmpty }.joined(separator: " ")
        return by.isEmpty ? p.meta.title : "\(by) · \(p.meta.title)"
    }

    private func loadAll() async {
        let lib = model.lib, ids = request.ids
        let figs = await Task.detached { (try? lib.paperFigures(ids: ids)) ?? [] }.value
        all = figs
        loading = false
    }

    private func search() async {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { hits = nil; return }
        try? await Task.sleep(for: .milliseconds(200))   // typing
        if Task.isCancelled { return }
        let lib = model.lib, ids = request.ids
        let found = await Task.detached { (try? lib.searchFigures(query: q, limit: 400, ids: ids)) ?? [] }.value
        if !Task.isCancelled { hits = found }
    }

    private func open(_ f: PaperFigure) {
        let target = FigureTarget(label: f.label, image: f.image, isTable: f.kind == .table)
        #if os(macOS)
        HighlightJump.request(paper: f.paperId, figure: target)
        openWindow(value: f.paperId)
        #else
        dismiss()
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(400))
            ReadPaper.post(f.paperId)
            HighlightJump.request(paper: f.paperId, figure: target)
        }
        #endif
    }
}

extension PaperFigure {
    var key: String { "\(paperId)#\(order)" }
}

/// One figure in the grid: its thumbnail (a table's symbol), label, caption (or the search's
/// snippet, its words in bold) and paper.
private struct FigureCard: View {
    @EnvironmentObject var model: LibraryModel
    let figure: PaperFigure
    let snippet: String?
    let paper: String
    @State private var thumb: CGImage?
    @State private var tried = false

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            ZStack {
                RoundedRectangle(cornerRadius: 8).fill(Color.secondary.opacity(0.08))
                if let thumb {
                    Image(decorative: thumb, scale: 1).resizable().scaledToFit().padding(6)
                } else if tried || figure.image.isEmpty {
                    Image(systemName: figure.kind == .table ? "tablecells" : "photo").font(.title).foregroundStyle(.secondary)
                } else {
                    ProgressView().controlSize(.small)
                }
            }
            .frame(height: 140)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            Text(figure.label).font(.subheadline.weight(.semibold)).foregroundStyle(Color.luntaTeal).lineLimit(1)
            captionText.font(.caption).lineLimit(3).foregroundStyle(.primary)
            Text(paper).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .task(id: figure.key) { await load() }
    }

    /// The snippet with its [matched] words in bold, else the caption.
    private var captionText: Text {
        guard let s = snippet, !s.isEmpty else { return Text(figure.caption) }
        var out = AttributedString()
        var rest = Substring(s)
        while let open = rest.firstIndex(of: "["), let close = rest[open...].firstIndex(of: "]") {
            out += AttributedString(String(rest[..<open]))
            var hit = AttributedString(String(rest[rest.index(after: open)..<close]))
            hit.inlinePresentationIntent = .stronglyEmphasized
            out += hit
            rest = rest[rest.index(after: close)...]
        }
        out += AttributedString(String(rest))
        return Text(out)
    }

    private func load() async {
        guard thumb == nil, !figure.image.isEmpty else { tried = true; return }
        let lib = model.lib, f = figure
        thumb = await Task.detached { () -> CGImage? in
            guard let path = lib.figureImagePath(paper: f.paperId, image: f.image),
                  let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil) else { return nil }
            let opts: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                         kCGImageSourceThumbnailMaxPixelSize: 480,
                                         kCGImageSourceCreateThumbnailWithTransform: true]
            return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
        }.value
        tried = true
    }
}

/// The figures sheet, on the library window (Mac) and the library (iPhone, iPad).
struct FiguresSheet: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var ui = FiguresUI.shared
    #if os(iOS)
    @Environment(\.luntaScene) private var scene
    #endif

    func body(content: Content) -> some View {
        #if os(iOS)
        content.sheet(item: $ui.request.inScene("figures", scene, id: { AnyHashable($0.id) })) { r in FiguresView(request: r).environmentObject(model) }
        #else
        content.sheet(item: $ui.request) { r in FiguresView(request: r).environmentObject(model) }
        #endif
    }
}

extension View {
    func figuresSheet() -> some View { modifier(FiguresSheet()) }
}
