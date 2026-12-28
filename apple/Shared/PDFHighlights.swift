import SwiftUI
import PDFKit
import Combine
import LuntaCore

extension PDFTextPlacer.Passage {
    /// A highlight's passage.
    init(_ a: Annotation) {
        self.init(quote: a.quote, prefix: a.prefix, suffix: a.suffix, spans: a.spans,
                  // where it was made, as PDFHighlighter.selection() counts (a reading view's offset is another text's)
                  near: a.location == "pdf" ? Int(a.position) : nil)
    }
}

#if os(macOS)
private typealias PlatformColor = NSColor
#else
private typealias PlatformColor = UIColor
#endif

/// Highlights in the PDF view. They are the same highlights as in the reading view: each is stored
/// with its text (quote, and a little text before and after), so one made in either view shows in
/// both. In the PDF they are drawn on top of the pages and never written into the file.
@MainActor
final class PDFHighlighter: ObservableObject {
    @Published var hasSelection = false
    /// The document shown, for views that follow the PDF view (page thumbnails, its outline).
    @Published private(set) var document: PDFDocument?
    weak var view: PDFView?
    /// Pencil drawings on the pages (see PencilInk.swift).
    let ink = PDFInk()
    var onTap: (String) -> Void = { _ in }
    private var observers: [NSObjectProtocol] = []
    /// Finds highlights in the document's text (the pages' text it has read, kept).
    private var placer: PDFTextPlacer?
    /// Forgets the text read from the pages (another document).
    private func forgetText() { placer = nil }

    func attach(_ v: PDFView) {
        view = v
        forgetText(); drawn = nil
        // attach runs while SwiftUI makes the view: publish afterwards
        DispatchQueue.main.async { [weak self, weak v] in self?.document = v?.document }
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = [
            NotificationCenter.default.addObserver(forName: .PDFViewSelectionChanged, object: v, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    let s = self?.view?.currentSelection?.string?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                    self?.hasSelection = !s.isEmpty
                }
            },
            NotificationCenter.default.addObserver(forName: .PDFViewDocumentChanged, object: v, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.forgetText(); self?.drawn = nil; self?.document = self?.view?.document }
            },
        ]
    }

    /// Right-click ▸ Change Color (Mac): the highlight's current colour (nil: unknown), and the change.
    var currentColor: (String) -> HighlightColor? = { _ in nil }
    var onRecolor: (String, HighlightColor) -> Void = { _, _ in }
    /// Right-click ▸ Translate (Mac): the selected text and where it is in the view (top left 0, 0).
    var onTranslate: ((String, CGRect?) -> Void)?

    /// The highlight drawn at a point in the view (its id).
    func highlightID(at point: CGPoint) -> String? {
        guard let v = view, let page = v.page(for: point, nearest: false) else { return nil }
        let p = v.convert(point, to: page)
        guard let hit = page.annotations.last(where: { ($0.userName ?? "").hasPrefix("lunta:") && $0.bounds.insetBy(dx: -2, dy: -2).contains(p) }),
              let name = hit.userName else { return nil }
        return String(name.dropFirst(6))
    }

    /// Taps and clicks on a highlight open it.
    func handleTap(at point: CGPoint) -> Bool {
        guard let v = view, let id = highlightID(at: point), v.currentSelection?.string?.isEmpty ?? true else { return false }
        onTap(id)
        return true
    }

    // MARK: drawing

    /// Highlights of the paper that aren't drawn on the PDF: neither their spans nor their quote
    /// are in this PDF's text. Highlights & Notes lists them as not found.
    @Published private(set) var missing: Set<String> = []

    /// The document and highlights last drawn: the library publishes for any change anywhere in
    /// it (another paper's tag, a sync), and redrawing every page's highlights each time made
    /// marking up a long PDF stutter. Only a change to this paper's highlights redraws.
    private var drawn: (doc: ObjectIdentifier, anns: [Annotation], hidden: Set<String>)?

    /// The keys of other apps' marks in the PDF imported as highlights (Import Highlights from PDF,
    /// PDFMarks.swift): the PDF's own drawing of them is hidden, as Lunta draws their highlights
    /// (or they were deleted since).
    var importedMarks: () -> Set<String> = { [] }

    func apply(_ anns: [Annotation]) {
        guard let doc = view?.document else { return }
        let hidden = importedMarks()
        if let d = drawn, d.doc == ObjectIdentifier(doc), d.anns == anns, d.hidden == hidden { return }
        // (no pages yet: drawn once they are there)
        drawn = doc.pageCount > 0 ? (ObjectIdentifier(doc), anns, hidden) : nil
        for i in 0..<doc.pageCount {
            guard let page = doc.page(at: i) else { continue }
            for a in page.annotations where (a.userName ?? "").hasPrefix("lunta:") { page.removeAnnotation(a) }
            if !hidden.isEmpty {
                for m in PDFMarkReader.marks(on: page, index: i, of: doc) {
                    let a = m.annotation, show = !hidden.contains(m.key)
                    if a.shouldDisplay != show { a.shouldDisplay = show }
                    if !show, let popup = a.popup { popup.shouldDisplay = false }
                }
            }
        }
        var lost = Set<String>()
        // (a region marked on a figure, an explanation, a passage of the summary card: the reading
        // view's; a note on the whole paper has no passage)
        for a in anns where !a.isFigureMark && !a.isExplanation && !a.isInSummary && !a.isPaperNote {
            let parts = place(a, in: doc)
            if parts.isEmpty { lost.insert(a.id) }
            let color = PlatformColor(HighlightColor(rawValue: a.color)?.color ?? HighlightColor.yellow.color).withAlphaComponent(0.45)
            for (page, range) in parts {
                guard let sel = page.selection(for: range) else { continue }
                for line in sel.selectionsByLine() {
                    let b = line.bounds(for: page)
                    guard b.width > 0.5, b.height > 0.5 else { continue }
                    let h = PDFAnnotation(bounds: b, forType: .highlight, withProperties: nil)
                    h.color = color
                    h.userName = "lunta:" + a.id
                    if !a.note.isEmpty { h.contents = a.note }
                    page.addAnnotation(h)
                }
            }
        }
        if lost != missing { missing = lost }
    }

    /// Scrolls to a highlight (from the list of highlights).
    func show(_ a: Annotation) {
        guard !a.isFigureMark, !a.isExplanation, let v = view, let doc = v.document else { return }
        let sels = place(a, in: doc).compactMap { $0.0.selection(for: $0.1) }
        guard let sel = sels.first else { return }
        for s in sels.dropFirst() { sel.add(s) }
        v.go(to: sel)
        v.setCurrentSelection(sel, animate: true)
    }

    /// Where a highlight is drawn: a part on each page it covers (a page and the range in its text).
    /// Empty: not in this PDF. (PDFTextPlacer, PDFPlacement.swift, finds it; it keeps the pages'
    /// text it read for the next highlight of the same document.)
    func place(_ a: Annotation, in doc: PDFDocument) -> [(PDFPage, NSRange)] {
        if placer?.document !== doc { placer = PDFTextPlacer(doc) }
        return placer!.place(PDFTextPlacer.Passage(a))
    }

    nonisolated static func normalize(_ s: NSString) -> (norm: NSString, map: [Int]) { PDFTextPlacer.normalize(s) }

    // MARK: making highlights

    /// The selected text, with a little text before and after it, as the reading view stores it,
    /// and where it is on each page it covers (`spans`: the PDF draws it there again).
    func selection() -> PageSelection? {
        guard let v = view, let doc = v.document, let sel = v.currentSelection,
              let raw = sel.string, !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        // the parts of the selection, page by page in the document's order
        var spans: [(page: PDFPage, index: Int, range: NSRange)] = []
        for page in sel.pages {
            let pi = doc.index(for: page)
            for k in 0..<sel.numberOfTextRanges(on: page) {
                let r = sel.range(at: k, on: page)
                if r.location != NSNotFound, r.length > 0 { spans.append((page, pi, r)) }
            }
        }
        spans.sort { ($0.index, $0.range.location) < ($1.index, $1.range.location) }
        guard let page0 = sel.pages.first else { return nil }
        let first = spans.first ?? (page0, doc.index(for: page0), sel.range(at: 0, on: page0))
        let last = spans.last ?? first
        // stored readably (spaces kept), with words broken across lines joined
        func clean(_ s: String) -> String {
            s.replacingOccurrences(of: #"[-\u00AD][ \t]*[\r\n]+\s*(?=\p{Ll})"#, with: "", options: .regularExpression)
             .replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
        }
        // the text before it on its first page, after it on its last
        var prefix = "", suffix = ""
        let firstString = (first.page.string ?? "") as NSString, lastString = (last.page.string ?? "") as NSString
        let r = first.range
        if r.location != NSNotFound, r.location <= firstString.length {
            let p0 = max(0, r.location - 60)
            prefix = clean(firstString.substring(with: NSRange(location: p0, length: r.location - p0)))
        }
        if last.range.location != NSNotFound, last.range.location + last.range.length <= lastString.length {
            let e = last.range.location + last.range.length
            suffix = clean(lastString.substring(with: NSRange(location: e, length: min(60, lastString.length - e))))
        }
        // roughly where it falls in the paper's text (orders it among the paper's highlights, and
        // tells two places with the same words apart when its spans don't hold)
        var start = 0
        // (a page PDFKit can't place is NSNotFound, Int.max: no pages before it are counted)
        for i in 0..<(first.index == NSNotFound ? 0 : first.index) { start += doc.page(at: i)?.string?.count ?? 0 }
        if r.location != NSNotFound { start += r.location }
        let json = (try? JSONSerialization.data(withJSONObject: spans.map { [$0.index, $0.range.location, $0.range.length] }))
            .flatMap { String(data: $0, encoding: .utf8) }
        return PageSelection(quote: clean(raw).trimmingCharacters(in: .whitespaces),
                             prefix: String(prefix.suffix(40)), suffix: String(suffix.prefix(40)), start: start,
                             spans: spans.isEmpty ? nil : json)
    }

    func clearSelection() {
        view?.clearSelection()
        hasSelection = false
    }

    #if DEBUG
    /// UI tests (`-pdfSelectAcrossPages`, NoteDraftTests): once, the end of the first page and the
    /// start of the second selected, as a finger would drag over the page break.
    private static var selectedAcross = false
    func selectAcrossPagesForTest() {
        guard ProcessInfo.processInfo.arguments.contains("-pdfSelectAcrossPages"), !Self.selectedAcross,
              let v = view, let doc = v.document, doc.pageCount > 1, let p0 = doc.page(at: 0), let p1 = doc.page(at: 1),
              let n0 = p0.string?.utf16.count, n0 > 20,
              let sel = doc.selection(from: p0, atCharacterIndex: n0 - 16, to: p1, atCharacterIndex: 13) else { return }
        Self.selectedAcross = true
        v.setCurrentSelection(sel, animate: false)
        hasSelection = true
    }

    /// UI tests (`-pdfMarksProbe`): the highlights drawn on the pages, "<id>=<page>,<page>;…" (pages from 0).
    func drawnForTest() -> String {
        guard let doc = view?.document else { return "" }
        var pages: [String: [Int]] = [:]
        for i in 0..<doc.pageCount {
            for a in doc.page(at: i)?.annotations ?? [] {
                guard let n = a.userName, n.hasPrefix("lunta:") else { continue }
                let id = String(n.dropFirst(6))
                if pages[id]?.last != i { pages[id, default: []].append(i) }
            }
        }
        return pages.keys.sorted().map { "\($0)=" + pages[$0]!.map(String.init).joined(separator: ",") }.joined(separator: ";")
    }
    #endif
}

#if os(macOS)
private final class ClickablePDFView: PDFView {
    var onClick: ((CGPoint) -> Bool)?
    var onSelectionFinished: (() -> Bool)?
    var onExitHighlightMode: (() -> Void)?
    /// A click on a link within the PDF (its destination, the link's bounds and page): true when
    /// it was handled (the citation card) and the PDF shouldn't jump.
    var onLink: ((PDFDestination, CGRect, PDFPage) -> Bool)?
    private var swallowUp = false
    weak var highlighter: PDFHighlighter?

    /// Right-click on a highlight: Change Color for it. On selected text: Translate.
    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = addTranslate(to: super.menu(for: event))
        guard let h = highlighter, let id = MainActor.assumeIsolated({ h.highlightID(at: convert(event.locationInWindow, from: nil)) }) else { return menu }
        let menu2 = menu ?? NSMenu()
        let current = MainActor.assumeIsolated { h.currentColor(id) }
        let sub = NSMenu()
        for c in HighlightColor.allCases {
            let i = NSMenuItem(title: c.name, action: #selector(recolor(_:)), keyEquivalent: "")
            i.target = self; i.representedObject = [id, c.rawValue]
            i.image = MainActor.assumeIsolated { ColorSwatch.image(c) }
            i.state = current == c ? .on : .off
            sub.addItem(i)
        }
        let item = NSMenuItem(title: "Change Highlight Color", action: nil, keyEquivalent: "")
        item.submenu = sub
        menu2.insertItem(.separator(), at: 0)
        menu2.insertItem(item, at: 0)
        return menu2
    }

    @objc private func recolor(_ sender: NSMenuItem) {
        guard let p = sender.representedObject as? [String], p.count == 2, let c = HighlightColor(rawValue: p[1]) else { return }
        MainActor.assumeIsolated { highlighter?.onRecolor(p[0], c) }
    }

    /// Translate for the selected text, on the device (Translate.swift); the system's own item goes.
    private func addTranslate(to menu: NSMenu?) -> NSMenu? {
        let text = currentSelection?.string?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard !text.isEmpty, MainActor.assumeIsolated({ highlighter?.onTranslate != nil }) else { return menu }
        let m = menu ?? NSMenu()
        removeSystemTranslate(from: m)
        let item = NSMenuItem(title: "Translate", action: #selector(translateSelection), keyEquivalent: "")
        item.target = self; item.identifier = luntaTranslateItem
        m.insertItem(.separator(), at: 0)
        m.insertItem(item, at: 0)
        return m
    }

    @objc private func translateSelection() {
        guard let sel = currentSelection, let text = sel.string else { return }
        var rect: CGRect?
        if let page = sel.pages.first {
            let r = convert(sel.bounds(for: page), from: page).intersection(bounds)
            if !r.isNull, !r.isEmpty { rect = isFlipped ? r : CGRect(x: r.minX, y: bounds.height - r.maxY, width: r.width, height: r.height) }
        }
        MainActor.assumeIsolated { highlighter?.onTranslate?(text, rect) }
    }

    private var trackingSelection = false
    private var selectionChanged = false
    private var keyMonitor: Any?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor); self.keyMonitor = nil }
        guard window != nil else { return }
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            // Handle Escape even with the native PDF view focused. Let the find field handle its own Escape.
            guard let window = self?.window, event.window === window, event.keyCode == 53,
                  event.modifierFlags.isDisjoint(with: [.command, .shift, .option, .control]),
                  let exit = self?.onExitHighlightMode else { return event }
            if let text = window.firstResponder as? NSTextView, text.isEditable { return event }
            exit()
            return nil
        }
    }

    deinit { if let keyMonitor { NSEvent.removeMonitor(keyMonitor) } }

    override func mouseDown(with event: NSEvent) {
        trackingSelection = false
        selectionChanged = false
        let p = convert(event.locationInWindow, from: nil)
        if event.clickCount == 1, let onLink, let page = page(for: p, nearest: false),
           let a = page.link(at: convert(p, to: page)),
           let dest = a.destination ?? (a.action as? PDFActionGoTo)?.destination,
           onLink(dest, a.bounds, page) {
            swallowUp = true
            return
        }
        trackingSelection = onSelectionFinished != nil
        super.mouseDown(with: event)
        // PDFKit can track text selection through mouse-up inside mouseDown.
        if trackingSelection, NSEvent.pressedMouseButtons & 1 == 0 { _ = finishSelection() }
    }

    override func mouseUp(with event: NSEvent) {
        if swallowUp { swallowUp = false; return }
        super.mouseUp(with: event)
        if finishSelection() { return }
        if event.clickCount == 1 { _ = onClick?(convert(event.locationInWindow, from: nil)) }
    }

    @objc func trackSelectionChange(_ notification: Notification) {
        if trackingSelection { selectionChanged = true }
    }

    private func finishSelection() -> Bool {
        guard trackingSelection else { return false }
        trackingSelection = false
        return selectionChanged && (onSelectionFinished?() ?? false)
    }
}

private struct HighlightablePDFView: NSViewRepresentable {
    let url: URL
    let highlighter: PDFHighlighter
    var citations: PDFCitations?
    var onSelectionFinished: (() -> Bool)?
    var onExitHighlightMode: (() -> Void)?

    func makeNSView(context: Context) -> ClickablePDFView {
        let v = ClickablePDFView()
        v.highlighter = highlighter
        v.autoScales = true
        v.displayMode = .singlePageContinuous
        highlighter.ink.attach(v, folder: url.deletingLastPathComponent())   // (before the document)
        v.document = PDFDocument(url: url)
        v.onClick = { [weak highlighter, weak citations] p in
            MainActor.assumeIsolated { (highlighter?.handleTap(at: p) ?? false) || (citations?.showCitation(at: p) ?? false) }
        }
        v.onLink = { [weak citations] dest, rect, page in
            MainActor.assumeIsolated { citations?.showLink(dest, at: rect, on: page) ?? false }
        }
        v.onSelectionFinished = onSelectionFinished
        v.onExitHighlightMode = onExitHighlightMode
        NotificationCenter.default.addObserver(v, selector: #selector(ClickablePDFView.trackSelectionChange(_:)),
                                               name: .PDFViewSelectionChanged, object: v)
        highlighter.attach(v)
        citations?.attach(v)
        return v
    }
    func updateNSView(_ v: ClickablePDFView, context: Context) {
        v.onSelectionFinished = onSelectionFinished
        v.onExitHighlightMode = onExitHighlightMode
        if v.document?.documentURL != url {
            highlighter.ink.attach(v, folder: url.deletingLastPathComponent())
            v.document = PDFDocument(url: url)
        }
    }
}
#else
private struct HighlightablePDFView: UIViewRepresentable {
    let url: URL
    let highlighter: PDFHighlighter
    var citations: PDFCitations?
    /// Two pages side by side, scrolling (a wide reader on the iPad), or one.
    var spread = false
    /// A Pencil stroke has selected a passage (PDFPencil.swift): highlight it.
    var onPencilStroke: () -> Void = {}
    func makeUIView(context: Context) -> PDFView {
        let v = CitingPDFView()
        v.readerUndo = context.environment.highlightUndo ?? context.environment.undoManager   // (the reader's own)
        v.autoScales = true
        v.displayMode = spread ? .twoUpContinuous : .singlePageContinuous
        highlighter.ink.attach(v, folder: url.deletingLastPathComponent())   // (before the document)
        v.document = PDFDocument(url: url)
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tapped(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = context.coordinator
        v.addGestureRecognizer(tap)
        context.coordinator.highlighter = highlighter
        context.coordinator.citations = citations
        // a tapped link into the reference list: the card at the link instead of the jump
        v.onLink = { [weak v, weak citations] dest, point in
            MainActor.assumeIsolated {
                guard let v, let citations, let page = v.page(for: point, nearest: false),
                      let a = page.link(at: v.convert(point, to: page)) else { return false }
                return citations.showLink(dest, at: a.bounds, on: page)
            }
        }
        highlighter.attach(v)
        citations?.attach(v)
        if UIDevice.current.userInterfaceIdiom == .pad {
            let pencil = PDFPencil(v, ink: highlighter.ink)
            pencil.onStroke = onPencilStroke
            v.pencil = pencil
        }
        return v
    }
    func updateUIView(_ v: PDFView, context: Context) {
        guard let v = v as? CitingPDFView else { return }
        v.readerUndo = context.environment.highlightUndo ?? context.environment.undoManager   // (the reader's own)
        v.pencil?.onStroke = onPencilStroke
        let mode: PDFDisplayMode = spread ? .twoUpContinuous : .singlePageContinuous
        if v.displayMode != mode {
            // the page being read stays in view (PDFKit would otherwise keep the offset, another page
            // in the new layout), and the pages are fitted to the width again
            let page = v.currentPage
            v.displayMode = mode
            v.autoScales = true
            if let page { v.go(to: page) }
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator() }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        weak var highlighter: PDFHighlighter?
        weak var citations: PDFCitations?
        @MainActor @objc func tapped(_ g: UITapGestureRecognizer) {
            guard let v = g.view else { return }
            let p = g.location(in: v)
            if highlighter?.handleTap(at: p) == true { return }
            _ = citations?.showCitation(at: p)
        }
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            if let v = g.view as? CitingPDFView { v.lastTouch = (touch.location(in: v), Date()) }
            return true
        }
    }
}
#endif

/// A PDF's own outline (its bookmarks), flattened for a list: the Mac's PDF sidebar and the iPad's
/// navigator beside the PDF.
struct PDFOutlineItem: Identifiable {
    let id: Int
    let label: String
    /// 0 for the top level.
    let level: Int
    let outline: PDFOutline

    /// The document's outline, entries without a label left out (their children kept).
    static func items(_ doc: PDFDocument?) -> [PDFOutlineItem] {
        guard let root = doc?.outlineRoot else { return [] }
        var out: [PDFOutlineItem] = []
        func walk(_ o: PDFOutline, _ level: Int) {
            for i in 0..<o.numberOfChildren {
                guard let c = o.child(at: i) else { continue }
                let label = c.label?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                if !label.isEmpty { out.append(PDFOutlineItem(id: out.count, label: label, level: level, outline: c)) }
                walk(c, level + 1)
            }
        }
        walk(root, 0)
        return out
    }

    /// Shows the entry's place in `view`.
    @MainActor func go(in view: PDFView?) {
        guard let view else { return }
        if let d = outline.destination { view.go(to: d) }
        else if let a = outline.action as? PDFActionGoTo { view.go(to: a.destination) }
    }
}

/// The PDF with its highlights, a bar for highlighting the selected text, and tapping a highlight
/// to edit it.
struct PDFReader: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.highlightUndo) private var undo
    let url: URL
    let paperID: String
    @ObservedObject var highlighter: PDFHighlighter
    var onEdit: (Annotation) -> Void
    /// Note (the bar's): the note editor on a new highlight of the selection, saved by its Save.
    var onNote: (HighlightDraft) -> Void
    /// Two pages side by side (iPad, a wide reader): the reader's choice, kept by its window.
    var spread = false
    @StateObject private var citations = PDFCitations()
    /// The page read, kept and offered on the other devices (ReadingPosition.swift).
    @StateObject private var place = PDFPlaceKeeper()
    @Environment(\.scenePhase) private var phase
    #if os(macOS)
    /// The current highlight colour while highlight mode is on.
    let highlightModeColor: HighlightColor?
    let onExitHighlightMode: () -> Void
    @Environment(\.openWindow) private var openWindow
    #else
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var multipleWindows
    #endif

    #if os(iOS)
    /// iPad: a cited paper that is in the library opens in a window of its own, beside this one.
    private var openBeside: ((String) -> Void)? {
        guard PaperWindow.available(multipleWindows) else { return nil }
        return { [openWindow] id in citations.card = nil; PaperWindow.open(id, openWindow) }
    }
    #else
    private var openBeside: ((String) -> Void)? { nil }
    #endif

    var body: some View {
        pdfView
            // a clicked citation: the reference, in a card at the citation (PDFCitations.swift)
            .popover(item: $citations.card, attachmentAnchor: .rect(.rect(citations.card?.anchor ?? .zero)), arrowEdge: .bottom) { c in
                PDFCitationCard(card: c, goTo: { citations.goToReference(c) }, open: { id in
                    citations.card = nil
                    #if os(macOS)
                    openWindow(value: id)
                    #else
                    ReadPaper.post(id)
                    #endif
                }, openBeside: openBeside)
                .environmentObject(model)
                #if os(iOS)
                .presentationCompactAdaptation(.popover)
                #endif
            }
            .overlay(alignment: .bottom) {
                if showsHighlightBar {
                    PDFHighlightBar { color, note in highlight(color, note: note) }
                        .padding(.bottom, 18)
                        .motionTransition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(.easeOut(duration: 0.15), value: showsHighlightBar)
            // "Continue on page 12 (from your Mac)"
            .overlay(alignment: .top) { PDFPlaceNote(place: place) }
            .onChange(of: highlighter.document, initial: true) { _, d in
                if d != nil, let v = highlighter.view { place.attach(v, paper: paperID, root: model.libraryURL) }
            }
            .onAppear {
                highlighter.importedMarks = { model.importedPDFMarkKeys(paperID) }
                highlighter.onTap = { id in if let a = model.annotations(paperID).first(where: { $0.id == id }) { onEdit(a) } }
                highlighter.currentColor = { id in model.annotations(paperID).first { $0.id == id }.flatMap { HighlightColor(rawValue: $0.color) } }
                highlighter.onRecolor = { [weak highlighter] id, c in
                    guard let a = model.annotations(paperID).first(where: { $0.id == id }) else { return }
                    model.recolorHighlight(a, to: c, undo: undo)
                    highlighter?.apply(model.annotations(paperID))
                }
                // after the document has loaded its pages
                DispatchQueue.main.async {
                    highlighter.apply(model.annotations(paperID))
                    // (shown again after onDisappear, the same document: onChange doesn't come)
                    if highlighter.document != nil, let v = highlighter.view { place.attach(v, paper: paperID, root: model.libraryURL) }
                    #if DEBUG
                    highlighter.selectAcrossPagesForTest()
                    #endif
                }
            }
            .onReceive(model.objectWillChange.debounce(for: .milliseconds(250), scheduler: RunLoop.main)) { _ in
                highlighter.apply(model.annotations(paperID))
            }
            // leaving the app (iOS may close it in the background): the page now
            .onChange(of: phase) { _, p in if p != .active { place.saveNow() } }
            .onDisappear { highlighter.ink.detach(); place.stop() }
            #if DEBUG
            .modifier(PDFMarksProbe(highlighter: highlighter))
            #endif
    }

    private var pdfView: HighlightablePDFView {
        #if os(macOS)
        let onSelectionFinished = highlightModeColor.map { color in
            { highlight(color, note: false) }
        }
        return HighlightablePDFView(url: url, highlighter: highlighter, citations: citations,
                                    onSelectionFinished: onSelectionFinished,
                                    onExitHighlightMode: highlightModeColor == nil ? nil : onExitHighlightMode)
        #else
        return HighlightablePDFView(url: url, highlighter: highlighter, citations: citations, spread: spread) {
            // the colour new highlights get (the highlighter button's, as in the reading view)
            highlight(HighlightColor(rawValue: UserDefaults.standard.string(forKey: "highlightModeColor") ?? "") ?? .yellow, note: false)
        }
        #endif
    }

    private var showsHighlightBar: Bool {
        #if os(macOS)
        if highlightModeColor != nil { return false }
        #endif
        return highlighter.hasSelection
    }

    @discardableResult
    private func highlight(_ color: HighlightColor, note: Bool) -> Bool {
        guard let sel = highlighter.selection() else { return false }
        if note {
            // nothing saved until the editor's Save
            onNote(model.draftHighlight(paperID, sel, color: color, location: "pdf"))
            highlighter.clearSelection()
            return true
        }
        model.addHighlight(paperID, sel, color: color, location: "pdf", undo: undo)
        highlighter.clearSelection()
        highlighter.apply(model.annotations(paperID))
        return true
    }
}

#if DEBUG
/// UI tests (`-pdfMarksProbe`): which pages each highlight is drawn on, in an invisible label
/// (PDFHighlighter.drawnForTest), as the shake probe does (ReaderUndo.swift).
private struct PDFMarksProbe: ViewModifier {
    let highlighter: PDFHighlighter
    @State private var text = "marks:"
    func body(content: Content) -> some View {
        if ProcessInfo.processInfo.arguments.contains("-pdfMarksProbe") {
            content.overlay(alignment: .topLeading) {
                Text(text).font(.system(size: 9)).foregroundStyle(.clear)
                    .accessibilityIdentifier("pdf.marksProbe").accessibilityLabel(text)
                    .allowsHitTesting(false)
            }
            .onReceive(Timer.publish(every: 0.5, on: .main, in: .common).autoconnect()) { _ in
                text = "marks:" + highlighter.drawnForTest()
            }
        } else { content }
    }
}
#endif

/// Highlight colours and Note, shown while text in the PDF is selected.
struct PDFHighlightBar: View {
    let action: (HighlightColor, Bool) -> Void
    /// The colour new highlights get (the toolbar's, the iPad's): ringed here, and a colour chosen here becomes it.
    @AppStorage("highlightModeColor") private var remembered = HighlightColor.yellow.rawValue
    var body: some View {
        HStack(spacing: 12) {
            ForEach(HighlightColor.allCases) { c in
                Button { remembered = c.rawValue; action(c, false) } label: {
                    Circle().fill(c.color).frame(width: 24, height: 24)
                        .overlay(Circle().strokeBorder(.black.opacity(0.12)))
                        .overlay(Circle().strokeBorder(Color.primary, lineWidth: 2).padding(-3).opacity(remembered == c.rawValue ? 1 : 0))
                }
                .buttonStyle(.plain).pointerCue()
                .accessibilityLabel("Highlight \(c.name)")
                .help("Highlight (\(c.name.lowercased()))")
            }
            Divider().frame(height: 22)
            Button { action(HighlightColor(rawValue: remembered) ?? .yellow, true) } label: { Label("Note", systemImage: "note.text") }
                .buttonStyle(.plain).pointerCue().font(.callout.weight(.medium))
                .help("Highlight and add a note")
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .background(.regularMaterial, in: Capsule())
        .shadow(color: .black.opacity(0.15), radius: 8, y: 2)
    }
}
