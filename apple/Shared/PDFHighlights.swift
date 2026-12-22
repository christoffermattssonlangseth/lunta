import SwiftUI
import PDFKit
import Combine
import LuntaCore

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
    private var pageText: [Int: (norm: NSString, map: [Int])] = [:]

    func attach(_ v: PDFView) {
        view = v
        pageText = [:]
        drawn = nil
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
                MainActor.assumeIsolated { self?.pageText = [:]; self?.drawn = nil; self?.document = self?.view?.document }
            },
        ]
    }

    /// Right-click ▸ Change Color (Mac): the highlight's current colour (nil: unknown), and the change.
    var currentColor: (String) -> HighlightColor? = { _ in nil }
    var onRecolor: (String, HighlightColor) -> Void = { _, _ in }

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

    /// The document and highlights last drawn: the library publishes for any change anywhere in
    /// it (another paper's tag, a sync), and redrawing every page's highlights each time made
    /// marking up a long PDF stutter. Only a change to this paper's highlights redraws.
    private var drawn: (doc: ObjectIdentifier, anns: [Annotation])?

    func apply(_ anns: [Annotation]) {
        guard let doc = view?.document else { return }
        if let d = drawn, d.doc == ObjectIdentifier(doc), d.anns == anns { return }
        // (no pages yet: drawn once they are there)
        drawn = doc.pageCount > 0 ? (ObjectIdentifier(doc), anns) : nil
        for i in 0..<doc.pageCount {
            guard let page = doc.page(at: i) else { continue }
            for a in page.annotations where (a.userName ?? "").hasPrefix("lunta:") { page.removeAnnotation(a) }
        }
        for a in anns where !a.isFigureMark && !a.isExplanation {   // (a region marked on a figure, an explanation: the reading view's)
            guard let (page, range) = locate(a, in: doc), let sel = page.selection(for: range) else { continue }
            let color = PlatformColor(HighlightColor(rawValue: a.color)?.color ?? HighlightColor.yellow.color).withAlphaComponent(0.45)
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

    /// Scrolls to a highlight (from the list of highlights).
    func show(_ a: Annotation) {
        guard !a.isFigureMark, !a.isExplanation, let v = view, let doc = v.document, let (page, range) = locate(a, in: doc),
              let sel = page.selection(for: range) else { return }
        v.go(to: sel)
        v.setCurrentSelection(sel, animate: true)
    }

    private func text(_ doc: PDFDocument, _ i: Int) -> (norm: NSString, map: [Int])? {
        if let t = pageText[i] { return t }
        guard let s = doc.page(at: i)?.string else { return nil }
        let t = Self.normalize(s as NSString)
        pageText[i] = t
        return t
    }

    /// The page and the range in its text where a highlight's quote is (the occurrence whose
    /// preceding text matches best).
    private func locate(_ a: Annotation, in doc: PDFDocument) -> (PDFPage, NSRange)? {
        var quote = Self.normalize(a.quote as NSString).norm as String
        quote = quote.trimmingCharacters(in: .whitespaces)
        guard quote.count >= 3 else { return nil }
        let before = String((Self.normalize(a.prefix as NSString).norm as String).suffix(16)).lowercased()
        // a long quote may run onto the next page: look for its start
        let candidates = quote.count > 140 ? [quote, String(quote.prefix(100))] : [quote]
        for q in candidates {
            var best: (Int, NSRange, Int)?   // page, range in normalized text, score
            for i in 0..<doc.pageCount {
                guard let t = text(doc, i) else { continue }
                var from = 0
                while from < t.norm.length {
                    let r = t.norm.range(of: q, options: [.caseInsensitive], range: NSRange(location: from, length: t.norm.length - from))
                    if r.location == NSNotFound { break }
                    var score = 1
                    if !before.isEmpty {
                        let start = max(0, r.location - before.count - 2)
                        let pre = t.norm.substring(with: NSRange(location: start, length: r.location - start)).lowercased()
                        if pre.hasSuffix(before) { score += 2 }
                    }
                    if best == nil || score > best!.2 { best = (i, r, score) }
                    from = r.location + max(1, r.length)
                }
            }
            if let (i, r, _) = best, let t = text(doc, i), let page = doc.page(at: i) {
                let start = t.map[r.location]
                let end = t.map[r.location + r.length - 1] + 1
                return (page, NSRange(location: start, length: end - start))
            }
        }
        return nil
    }

    /// The text with all whitespace left out (the reading view and the PDF space things differently:
    /// "( Figure 4C )" vs "(Figure 4C)"), words broken across lines ("tran-\nscription") joined,
    /// ligatures spelled out and look-alike characters folded (µ/μ, curly quotes, dashes). `map`
    /// gives, for each unit of the result, its index in the original text.
    nonisolated static func normalize(_ s: NSString) -> (norm: NSString, map: [Int]) {
        var out: [unichar] = [], map: [Int] = []
        out.reserveCapacity(s.length); map.reserveCapacity(s.length)
        let ligatures: [unichar: String] = [0xFB00: "ff", 0xFB01: "fi", 0xFB02: "fl", 0xFB03: "ffi", 0xFB04: "ffl"]
        let fold: [unichar: unichar] = [0x00B5: 0x03BC, 0x2018: 39, 0x2019: 39, 0x201C: 34, 0x201D: 34,
                                        0x2010: 45, 0x2011: 45, 0x2012: 45, 0x2013: 45, 0x2014: 45, 0x2212: 45]
        let n = s.length
        var i = 0
        func isSpace(_ c: unichar) -> Bool { c == 32 || c == 9 || c == 10 || c == 13 || c == 0xA0 || c == 0x2028 }
        while i < n {
            let c = s.character(at: i)
            if c == 0x2D || c == 0xAD {   // a hyphen at the end of a line followed by a lowercase letter
                var j = i + 1, newline = false
                while j < n, isSpace(s.character(at: j)) { if s.character(at: j) == 10 || s.character(at: j) == 13 { newline = true }; j += 1 }
                if newline, j < n, let u = UnicodeScalar(s.character(at: j)), CharacterSet.lowercaseLetters.contains(u) {
                    i = j
                    continue
                }
            }
            if isSpace(c) || c == 0x200B {
                i += 1
                continue
            }
            if let lig = ligatures[c] {
                for u in lig.utf16 { out.append(u); map.append(i) }
            } else {
                out.append(fold[c] ?? c); map.append(i)
            }
            i += 1
        }
        return (NSString(characters: out, length: out.count), map)
    }

    // MARK: making highlights

    /// The selected text, with a little text before and after it, as the reading view stores it.
    func selection() -> PageSelection? {
        guard let v = view, let doc = v.document, let sel = v.currentSelection, let page = sel.pages.first,
              let raw = sel.string, !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        let pageString = (page.string ?? "") as NSString
        let r = sel.range(at: 0, on: page)
        // stored readably (spaces kept), with words broken across lines joined
        func clean(_ s: String) -> String {
            s.replacingOccurrences(of: #"[-\u00AD][ \t]*[\r\n]+\s*(?=\p{Ll})"#, with: "", options: .regularExpression)
             .replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
        }
        var prefix = "", suffix = ""
        if r.location != NSNotFound, r.location <= pageString.length {
            let p0 = max(0, r.location - 60)
            prefix = clean(pageString.substring(with: NSRange(location: p0, length: r.location - p0)))
            let e = min(pageString.length, r.location + r.length)
            suffix = clean(pageString.substring(with: NSRange(location: e, length: min(60, pageString.length - e))))
        }
        // roughly where it falls in the paper's text (the reading view uses it to break ties)
        var start = 0
        let pi = doc.index(for: page)
        // (a page PDFKit can't place is NSNotFound, Int.max: no pages before it are counted)
        for i in 0..<(pi == NSNotFound ? 0 : pi) { start += doc.page(at: i)?.string?.count ?? 0 }
        if r.location != NSNotFound { start += r.location }
        return PageSelection(quote: clean(raw).trimmingCharacters(in: .whitespaces),
                             prefix: String(prefix.suffix(40)), suffix: String(suffix.prefix(40)), start: start)
    }

    func clearSelection() {
        view?.clearSelection()
        hasSelection = false
    }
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

    /// Right-click on a highlight: Change Color for it.
    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = super.menu(for: event)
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
    /// A Pencil stroke has selected a passage (PDFPencil.swift): highlight it.
    var onPencilStroke: () -> Void = {}
    func makeUIView(context: Context) -> PDFView {
        let v = CitingPDFView()
        v.readerUndo = context.environment.undoManager
        v.autoScales = true
        v.displayMode = .singlePageContinuous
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
        v.readerUndo = context.environment.undoManager
        v.pencil?.onStroke = onPencilStroke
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

/// The PDF with its highlights, a bar for highlighting the selected text, and tapping a highlight
/// to edit it.
struct PDFReader: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.highlightUndo) private var undo
    let url: URL
    let paperID: String
    @ObservedObject var highlighter: PDFHighlighter
    var onEdit: (Annotation) -> Void
    @StateObject private var citations = PDFCitations()
    #if os(macOS)
    /// The current highlight colour while highlight mode is on.
    let highlightModeColor: HighlightColor?
    let onExitHighlightMode: () -> Void
    @Environment(\.openWindow) private var openWindow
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
                    NotificationCenter.default.post(name: .luntaReadPaper, object: id)
                    #endif
                })
                .environmentObject(model)
                #if os(iOS)
                .presentationCompactAdaptation(.popover)
                #endif
            }
            .overlay(alignment: .bottom) {
                if showsHighlightBar {
                    PDFHighlightBar { color, note in highlight(color, note: note) }
                        .padding(.bottom, 18)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(.easeOut(duration: 0.15), value: showsHighlightBar)
            .onAppear {
                highlighter.onTap = { id in if let a = model.annotations(paperID).first(where: { $0.id == id }) { onEdit(a) } }
                highlighter.currentColor = { id in model.annotations(paperID).first { $0.id == id }.flatMap { HighlightColor(rawValue: $0.color) } }
                highlighter.onRecolor = { [weak highlighter] id, c in
                    guard let a = model.annotations(paperID).first(where: { $0.id == id }) else { return }
                    model.recolorHighlight(a, to: c, undo: undo)
                    highlighter?.apply(model.annotations(paperID))
                }
                // after the document has loaded its pages
                DispatchQueue.main.async { highlighter.apply(model.annotations(paperID)) }
            }
            .onReceive(model.objectWillChange.debounce(for: .milliseconds(250), scheduler: RunLoop.main)) { _ in
                highlighter.apply(model.annotations(paperID))
            }
            .onDisappear { highlighter.ink.detach() }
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
        return HighlightablePDFView(url: url, highlighter: highlighter, citations: citations) {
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
        let a = model.addHighlight(paperID, sel, color: color, location: "pdf", undo: undo)
        highlighter.clearSelection()
        highlighter.apply(model.annotations(paperID))
        if note, let a { onEdit(a) }
        return true
    }
}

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
                .buttonStyle(.plain)
                .accessibilityLabel("Highlight \(c.name)")
                .help("Highlight (\(c.name.lowercased()))")
            }
            Divider().frame(height: 22)
            Button { action(HighlightColor(rawValue: remembered) ?? .yellow, true) } label: { Label("Note", systemImage: "note.text") }
                .buttonStyle(.plain).font(.callout.weight(.medium))
                .help("Highlight and add a note")
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .background(.regularMaterial, in: Capsule())
        .shadow(color: .black.opacity(0.15), radius: 8, y: 2)
    }
}
