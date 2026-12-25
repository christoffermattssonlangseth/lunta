import SwiftUI
import PDFKit
import PencilKit
import Combine

// Pencil drawings on the PDF's pages (iPad: drawn with the Apple Pencil in Markup mode; the Mac
// shows them, read-only). They are never written into the PDF: each page's drawing is its own
// small file in the paper's folder, papers/<id>/ink-page-<n>.drawing (n counted from 1; the
// PencilKit data format), so two devices drawing on different pages never touch the same file,
// and iCloud (and the Drive bridge, which syncs every papers/<id>/<file>) carries them like the
// paper's other files. Strokes are kept in page space: points of the page as shown (cropped,
// rotated), origin top left, so they land in the same place at any zoom and on any screen.

#if os(macOS)
typealias InkPlatformView = NSView
#else
typealias InkPlatformView = UIView
#endif

// InkFiles (reading, writing, merging the files) and InkRevisions are in InkFiles.swift.

extension InkFiles {
    /// The size of a page as shown (crop box, rotation applied): the space the strokes are kept in.
    static func pageSize(_ page: PDFPage) -> CGSize {
        let b = page.bounds(for: .cropBox).size
        return page.rotation % 180 == 0 ? b : CGSize(width: b.height, height: b.width)
    }
}

/// The drawings of the PDF shown: loads them, gives each page an overlay (a canvas to draw on, on
/// iPad; a picture of the drawing on the Mac), saves changes a moment after the last stroke and
/// picks up drawings changed on another device.
@MainActor
final class PDFInk: NSObject, ObservableObject, PDFPageOverlayViewProvider {
    /// Markup mode (iPad): the Pencil draws on the pages and the tool picker shows.
    @Published var markup = false { didSet { if markup != oldValue { applyMarkup() } } }
    #if DEBUG
    /// UI tests (InkStrokeTests): `-inkAnyInput` lets a finger draw (the simulator has no Pencil), and
    /// the Markup button's accessibility value says how many strokes page 1 has (and page 2, once it has any).
    static let anyInput = ProcessInfo.processInfo.arguments.contains("-inkAnyInput")
    @Published private(set) var testStrokes = 0
    @Published private(set) var testStrokes2 = 0
    #endif

    /// The paper's folder (where the PDF is).
    private(set) var folder: URL?
    weak var pdfView: PDFView?
    /// Page index → its drawing in page space, as last loaded or drawn.
    private var drawings: [Int: PKDrawing] = [:]
    /// Page index → the modification date of its file as last read or written here.
    private var stamps: [Int: Date] = [:]
    /// Which pages have strokes not yet in their files: those pages keep what is on screen
    /// whatever a read of the file brings back (it is older).
    private var revisions = InkRevisions()
    /// Whether the files' drawings have been read since the paper opened. Strokes drawn on a page
    /// before that were drawn over a page shown empty: they are added to its file's strokes.
    private var loadedFiles = false
    private var drawnBeforeLoad = Set<Int>()
    private var pending: [Int: DispatchWorkItem] = [:]
    /// A save to try again after a write failed.
    private var retry: DispatchWorkItem?
    private var overlays: [Int: InkOverlay] = [:]
    private var poll: Timer?
    private nonisolated static let writer = DispatchQueue(label: "lunta.ink", qos: .utility)
    #if os(iOS)
    private let toolPicker = PKToolPicker()
    private var responder: InkResponder?
    private var background: NSObjectProtocol?
    private var foreground: NSObjectProtocol?
    #endif

    /// Called before the PDF view gets its document (overlays are asked for as pages appear).
    func attach(_ v: PDFView, folder: URL) {
        #if os(iOS)
        guard UIDevice.current.userInterfaceIdiom == .pad else { return }   // iPhone: no Pencil, PDF as before
        #endif
        if v !== pdfView {
            #if os(iOS)
            releaseOverlays()
            #endif
            pdfView = v
            overlays = [:]
            #if os(iOS)
            toolPicker.colorUserInterfaceStyle = .light   // the pages are white
            responder?.removeFromSuperview()
            let r = InkResponder(frame: .zero)
            v.addSubview(r)
            responder = r
            #endif
        }
        v.pageOverlayViewProvider = self
        Self.live.add(self)
        if folder != self.folder {
            flush()
            self.folder = folder
            drawings = [:]; stamps = [:]; revisions = InkRevisions()
            loadedFiles = false; drawnBeforeLoad = []
            retry?.cancel(); retry = nil
            loadAll()
        }
        if poll == nil {
            poll = Timer.scheduledTimer(withTimeInterval: 3, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.checkForChanges() }
            }
        }
        #if os(iOS)
        if background == nil {
            background = NotificationCenter.default.addObserver(forName: UIApplication.willResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.flush() }
            }
        }
        if foreground == nil {
            // back from the background: a save iOS cut short (or that failed) is tried again
            foreground = NotificationCenter.default.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.flush() }
            }
        }
        #endif
        #if DEBUG
        inkTest()
        #endif
    }

    /// The PDF view went away (back to the reading view, the reader closed).
    func detach() {
        markup = false
        flush()
        poll?.invalidate(); poll = nil
        #if os(iOS)
        releaseOverlays()
        if let b = background { NotificationCenter.default.removeObserver(b); background = nil }
        if let f = foreground { NotificationCenter.default.removeObserver(f); foreground = nil }
        #endif
    }

    #if os(iOS)
    /// The tool picker lets go of the overlays and the responder (the PDF view goes or changes).
    private func releaseOverlays() {
        for o in overlays.values {
            toolPicker.setVisible(false, forFirstResponder: o)
            toolPicker.removeObserver(o)
            _ = o.resignFirstResponder()
        }
        overlays = [:]
        if let r = responder {
            toolPicker.setVisible(false, forFirstResponder: r)
            r.resignFirstResponder()
        }
    }
    #endif

    private func url(_ page: Int) -> URL? { folder?.appendingPathComponent(InkFiles.name(page: page)) }

    // MARK: the drawings as they are now (Annotated PDF)

    /// The PDFInks of the readers open now (each window's reader has its own).
    private static let live = NSHashTable<PDFInk>.weakObjects()

    /// Every page's drawing in a paper's folder as it is now: what an open reader shows (with
    /// strokes not yet in their files: they are saved a moment after the last one), and the files
    /// for the other pages. Files still in iCloud are downloaded first (for a while: a page that
    /// doesn't come is left out). Page index → drawing; pages without strokes are left out.
    static func current(folder: URL) async -> [Int: PKDrawing] {
        let path = folder.standardizedFileURL.path
        var shown: [Int: PKDrawing] = [:]
        var drawnOnly: [Int: PKDrawing] = [:]   // drawn before the files were read: added to them
        for ink in live.allObjects where ink.folder?.standardizedFileURL.path == path {
            for (i, d) in ink.drawings {
                if !ink.loadedFiles { drawnOnly[i] = d; continue }
                // two windows with the paper: the one with this page's latest strokes unsaved wins
                if shown[i] == nil || ink.revisions.isUnsaved(i) { shown[i] = d }
            }
        }
        let have = Set(shown.keys)
        var files: [Int: PKDrawing] = await Task.detached(priority: .userInitiated) {
            var out: [Int: PKDrawing] = [:]
            let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
            for n in names {
                guard let (i, _) = InkFiles.page(of: n), !have.contains(i), out[i] == nil else { continue }
                let u = folder.appendingPathComponent(InkFiles.name(page: i))
                guard await CloudLibrary.download(u, timeout: 20) else { continue }
                if let d = InkFiles.read(u) { out[i] = d }
            }
            return out
        }.value
        for (i, d) in drawnOnly { files[i] = InkFiles.merged(files[i] ?? PKDrawing(), adding: d) }
        return files.merging(shown) { _, now in now }.filter { !$0.value.strokes.isEmpty }
    }

    // MARK: loading and watching

    /// Every page's drawing that is on this device; the others are asked for from iCloud.
    private func loadAll() {
        guard let folder else { return }
        let snapshot = revisions.drawn
        Task.detached(priority: .userInitiated) { [weak self] in
            let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
            var found: [Int: (PKDrawing, Date?)] = [:]
            for n in names {
                guard let (i, placeholder) = InkFiles.page(of: n) else { continue }
                let u = folder.appendingPathComponent(InkFiles.name(page: i))
                if placeholder || !CloudLibrary.isDownloaded(u) { CloudLibrary.startDownload(u); continue }
                if CloudLibrary.isStale(u) { CloudLibrary.startDownload(u) }
                _ = InkFiles.resolveConflicts(u)
                if let d = InkFiles.read(u) { found[i] = (d, InkFiles.modified(u)) }
            }
            await self?.loaded(found, removed: [], from: folder, snapshot: snapshot, first: true)
        }
    }

    /// Drawings written by another device (iCloud, the Drive bridge): reloads pages whose file
    /// changed and that have nothing unsaved here.
    private func checkForChanges() {
        guard let folder, loadedFiles else { return }
        let known = stamps
        let snapshot = revisions.drawn
        // pages being drawn on, or whose strokes are on their way to the file
        let busy = Set(pending.keys).union(revisions.unsaved)
        Task.detached(priority: .utility) { [weak self] in
            let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
            var seen = Set<Int>()
            var changed: [Int: (PKDrawing, Date?)] = [:]
            for n in names {
                guard let (i, placeholder) = InkFiles.page(of: n) else { continue }
                seen.insert(i)
                let u = folder.appendingPathComponent(InkFiles.name(page: i))
                if placeholder || !CloudLibrary.isDownloaded(u) || CloudLibrary.isStale(u) { CloudLibrary.startDownload(u); continue }
                guard !busy.contains(i) else { continue }
                _ = InkFiles.resolveConflicts(u)
                guard let at = InkFiles.modified(u), at != known[i] else { continue }
                if let d = InkFiles.read(u) { changed[i] = (d, at) }
            }
            let removed = Set(known.keys).subtracting(seen).subtracting(busy)
            guard !changed.isEmpty || !removed.isEmpty else { return }
            await self?.loaded(changed, removed: removed, from: folder, snapshot: snapshot, first: false)
        }
    }

    /// Shows drawings read from the files, on pages where nothing was drawn here since the read
    /// began (`snapshot`: the revisions then) and nothing drawn is unsaved: the read is older than
    /// those pages' strokes on screen. `first`: the read when the paper opened.
    private func loaded(_ found: [Int: (PKDrawing, Date?)], removed: Set<Int>, from folder: URL,
                        snapshot: [Int: Int], first: Bool) {
        guard self.folder == folder else { return }
        for (i, (d, at)) in found {
            if pending[i] == nil, revisions.accepts(i, readStartedAt: snapshot) {
                drawings[i] = d; stamps[i] = at
                overlays[i]?.show(d)
            } else if first, drawnBeforeLoad.contains(i) {
                // drawn on before its file was read: the page was shown without the file's
                // strokes, so saving it as drawn would lose them. Both, saved as one.
                let both = InkFiles.merged(d, adding: drawings[i] ?? PKDrawing())
                overlays[i]?.show(both)
                changed(i, both)
            }
        }
        for i in removed where pending[i] == nil && revisions.accepts(i, readStartedAt: snapshot) {
            drawings[i] = nil; stamps[i] = nil
            overlays[i]?.show(PKDrawing())
        }
        if first { loadedFiles = true; drawnBeforeLoad = [] }
    }

    // MARK: saving

    /// A page's drawing changed here: saved once the strokes pause.
    fileprivate func changed(_ page: Int, _ d: PKDrawing) {
        drawings[page] = d
        revisions.changed(page)
        if !loadedFiles { drawnBeforeLoad.insert(page) }
        #if DEBUG
        if Self.anyInput, page == 0 { testStrokes = d.strokes.count }
        if Self.anyInput, page == 1 { testStrokes2 = d.strokes.count }
        #endif
        pending[page]?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.save(page) }
        pending[page] = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8, execute: work)
    }

    /// Writes the page's drawing as it is now. The page counts as unsaved (a read of its file
    /// can't replace it) until the write has finished; if it fails, or iOS ends the background
    /// time first, the drawing stays here, unsaved, and is written again.
    private func save(_ page: Int) {
        pending[page] = nil
        guard let folder, let u = url(page) else { return }
        let d = drawings[page] ?? PKDrawing()
        let rev = revisions.writeStarted(page)
        #if os(iOS)
        // the app may be going to the background: iOS gives the write time to finish. If the
        // time runs out first (iCloud holding the file), the assertion is ended as iOS asks,
        // the page stays unsaved, and it is written again when the app is back.
        let task = InkBackgroundTask(name: "Saving a drawing")
        #endif
        Self.writer.async { [weak self] in
            // tried a few times here as well: the paper may be closed (this object gone, with
            // its retries) by the time a write fails
            var ok = InkFiles.write(d, to: u)
            for _ in 0..<2 where !ok {
                Thread.sleep(forTimeInterval: 2)
                ok = InkFiles.write(d, to: u)
            }
            let at = ok ? InkFiles.modified(u) : nil
            DispatchQueue.main.async {
                #if os(iOS)
                task.end()
                #endif
                guard let self, self.folder == folder else { return }
                self.revisions.writeEnded(page, revision: rev, ok: ok)
                if ok, !self.revisions.isUnsaved(page) { self.stamps[page] = at }
                if !ok { self.retryLater() }
            }
        }
    }

    /// After a failed write: the unsaved pages again in a while.
    private func retryLater() {
        guard retry == nil else { return }
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.retry = nil
            self.flush()
        }
        retry = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 5, execute: work)
    }

    /// Saves what's waiting now (leaving the PDF, the app going to or coming back from the
    /// background), and pages whose last write failed or was cut short. The writes go on in the
    /// background: waiting for them here (an iCloud file can be busy) would freeze the screen,
    /// and iOS ends an app whose main thread doesn't answer.
    func flush() {
        for (i, w) in pending { w.cancel(); save(i) }
        for i in revisions.needingWrite where pending[i] == nil { save(i) }
    }

    #if os(iOS)
    /// A stroke drawn over the edge of its page, onto the page above or below: the parts over
    /// another page are drawn on that page too (each page keeps its own drawing, so a stroke over
    /// the break was cut off where its page ended). The part over the gap between the pages, on no
    /// page, is left out. The stroke itself stays on its first page, which shows only its own part.
    fileprivate func carryOver(_ stroke: PKStroke, from o: InkOverlay) {
        guard let v = pdfView, let doc = v.document else { return }
        let points = Array(stroke.path)
        let inside = o.bounds.insetBy(dx: -0.5, dy: -0.5)
        guard points.contains(where: { !inside.contains($0.location.applying(stroke.transform)) }) else { return }
        var parts: [Int: [[PKStrokePoint]]] = [:]
        var run: [PKStrokePoint] = [], runPage = -1
        func close() {
            if runPage >= 0, !run.isEmpty { parts[runPage, default: []].append(run) }
            run = []; runPage = -1
        }
        for pt in points {
            let local = pt.location.applying(stroke.transform)
            if inside.contains(local) { close(); continue }
            let inView = o.convert(local, to: v)
            guard let page = v.page(for: inView, nearest: false) else { close(); continue }
            let i = doc.index(for: page)
            guard i != o.page, let other = overlays[i] else { close(); continue }
            if i != runPage { close(); runPage = i }
            let there = v.convert(inView, to: other)
            run.append(PKStrokePoint(location: there, timeOffset: pt.timeOffset, size: pt.size, opacity: pt.opacity,
                                     force: pt.force, azimuth: pt.azimuth, altitude: pt.altitude, secondaryScale: pt.secondaryScale))
        }
        close()
        for (i, runs) in parts {
            guard let other = overlays[i] else { continue }
            let strokes = runs.filter { $0.count >= 2 }.map {
                PKStroke(ink: stroke.ink, path: PKStrokePath(controlPoints: $0, creationDate: stroke.path.creationDate),
                         transform: .identity, mask: nil, randomSeed: stroke.randomSeed)
            }
            if !strokes.isEmpty { other.add(strokes) }
        }
    }

    /// Strokes gone from a page (undone, erased): their parts on the other pages go too.
    fileprivate func uncarry(_ keys: Set<String>, from o: InkOverlay) {
        for (i, other) in overlays where i != o.page { other.remove(keys: keys) }
    }
    #endif

    // MARK: PDFPageOverlayViewProvider

    nonisolated func pdfView(_ view: PDFView, overlayViewFor page: PDFPage) -> InkPlatformView? {
        MainActor.assumeIsolated {
            guard folder != nil, let doc = view.document else { return nil }
            let i = doc.index(for: page)
            // a page of another document (the PDF was just replaced): no overlay
            guard i != NSNotFound, i >= 0, i < doc.pageCount else { return nil }
            let o = InkOverlay(page: i, size: InkFiles.pageSize(page), owner: self)
            o.show(drawings[i] ?? PKDrawing())
            #if os(iOS)
            prepare(o)
            #endif
            overlays[i] = o
            return o
        }
    }

    nonisolated func pdfView(_ pdfView: PDFView, willEndDisplayingOverlayView overlayView: InkPlatformView, for page: PDFPage) {
        MainActor.assumeIsolated {
            guard let o = overlayView as? InkOverlay else { return }
            if overlays[o.page] === o { overlays[o.page] = nil }
            #if os(iOS)
            // a page scrolled away with the tool picker (it had been made first responder): the picker
            // went with it, Markup still on; the responder takes it back
            let had = o.isFirstResponder
            toolPicker.setVisible(false, forFirstResponder: o)
            toolPicker.removeObserver(o)
            if had { pickerFollows() }
            #endif
        }
    }

    // MARK: markup (iPad)

    #if os(iOS)
    /// The tool chosen in the picker (PKToolPickerItem.tool is iOS 26; before it, each kind of item has its own).
    private var pickedTool: PKTool? {
        let item = toolPicker.selectedToolItem
        if #available(iOS 26.0, *) { return item.tool }
        if let i = item as? PKToolPickerInkingItem { return i.inkingTool }
        if let e = item as? PKToolPickerEraserItem { return e.eraserTool }
        if let l = item as? PKToolPickerLassoItem { return l.lassoTool }
        return nil
    }

    private func prepare(_ o: InkOverlay) {
        toolPicker.addObserver(o)
        toolPicker.setVisible(markup, forFirstResponder: o)
        if let t = pickedTool { o.tool = t }
        o.isUserInteractionEnabled = markup
    }

    /// Markup is on but the tool picker isn't showing (a sheet's text field took the first responder and
    /// let it go as it closed, or the canvas holding it went away): the responder takes it back, so the
    /// picker is there for the canvas being drawn on. Only while nothing else holds it.
    fileprivate func pickerFollows() {
        guard markup, !toolPicker.isVisible, let r = responder, r.window != nil else { return }
        if let t = pickedTool { overlays.values.forEach { $0.tool = t } }
        toolPicker.setVisible(true, forFirstResponder: r)
        r.becomeFirstResponder()
    }

    private func applyMarkup() {
        pdfView?.isInMarkupMode = markup
        for o in overlays.values {
            o.isUserInteractionEnabled = markup
            toolPicker.setVisible(markup, forFirstResponder: o)
            if markup, let t = pickedTool { o.tool = t }
        }
        guard let r = responder else { return }
        if markup {
            guard r.window != nil else { return }   // the PDF view isn't on screen (any more)
            toolPicker.setVisible(true, forFirstResponder: r)
            r.becomeFirstResponder()
        } else {
            toolPicker.setVisible(false, forFirstResponder: r)
            // whichever of them has the tool picker
            r.resignFirstResponder()
            overlays.values.forEach { _ = $0.resignFirstResponder() }
            flush()
        }
    }
    #else
    private func applyMarkup() {}
    #endif
}

#if os(iOS)
/// Background time for one write, ended once: when the write is done, or when iOS says the time
/// is up (an app that keeps its assertion past that is ended by iOS).
@MainActor
private final class InkBackgroundTask {
    private var id = UIBackgroundTaskIdentifier.invalid

    init(name: String) {
        id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in
            MainActor.assumeIsolated { self?.end() }
        }
    }

    func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}

/// Holds the tool picker on screen in Markup mode (it shows while its responder is first responder).
private final class InkResponder: UIView {
    override var canBecomeFirstResponder: Bool { true }
}

/// A page's canvas: drawn on with the Pencil (fingers keep scrolling and zooming the PDF).
final class InkOverlay: PKCanvasView {
    let page: Int
    /// The page's size in page space.
    let pageSize: CGSize
    private weak var owner: PDFInk?
    /// The drawing in page space.
    private var pageDrawing = PKDrawing()
    /// The strokes on the canvas when the last change was heard (InkOverlay.key): one more at the
    /// end is a stroke just drawn; one gone takes its parts on other pages with it.
    private var strokeKeys: [String] = []

    /// A stroke's identity: its parts carried to other pages have the same one.
    static func key(_ s: PKStroke) -> String { "\(s.randomSeed)/\(s.path.creationDate.timeIntervalSinceReferenceDate)" }
    private var shownWidth: CGFloat = 0
    private var applying = false
    /// The canvas's delegate: a separate object (a scroll view that is its own delegate can loop
    /// on the delegate calls UIKit forwards).
    private let watcher = InkCanvasWatcher()

    init(page: Int, size: CGSize, owner: PDFInk) {
        self.page = page
        pageSize = size
        self.owner = owner
        super.init(frame: .zero)
        backgroundColor = .clear
        isOpaque = false
        drawingPolicy = .pencilOnly
        #if DEBUG
        if PDFInk.anyInput { drawingPolicy = .anyInput }   // UI tests: a finger draws as the Pencil does
        #endif
        isScrollEnabled = false
        overrideUserInterfaceStyle = .light   // ink colours as on paper (the page is white)
        isUserInteractionEnabled = false
        watcher.overlay = self
        delegate = watcher
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Canvas points per page point.
    private var scale: CGFloat { pageSize.width > 0 && bounds.width > 0 ? bounds.width / pageSize.width : 1 }

    func show(_ d: PKDrawing) {
        pageDrawing = d
        shownWidth = bounds.width
        applying = true
        drawing = d.transformed(using: CGAffineTransform(scaleX: scale, y: scale))
        strokeKeys = drawing.strokes.map(Self.key)
        applying = false
    }

    /// Parts of a stroke drawn on another page (canvas coordinates), saved with this page's drawing.
    /// They have no Undo of their own: undoing (or erasing) the stroke takes them away (uncarry).
    fileprivate func add(_ strokes: [PKStroke]) {
        var d = drawing
        d.strokes.append(contentsOf: strokes)
        replace(d)
    }

    /// The parts of these strokes (by key) carried here from another page are taken away.
    fileprivate func remove(keys: Set<String>) {
        var d = drawing
        let n = d.strokes.count
        d.strokes.removeAll { keys.contains(Self.key($0)) }
        if d.strokes.count != n { replace(d) }
    }

    private func replace(_ d: PKDrawing) {
        applying = true
        drawing = d
        applying = false
        strokeKeys = d.strokes.map(Self.key)
        let s = scale
        pageDrawing = d.transformed(using: CGAffineTransform(scaleX: 1 / s, y: 1 / s))
        owner?.changed(page, pageDrawing)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        // the page was laid out at a new size (zoom, rotation): the strokes follow it
        if bounds.width > 0, abs(bounds.width - shownWidth) > 0.5 { show(pageDrawing) }
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesBegan(touches, with: event)
        owner?.pickerFollows()
        // the stroke shows as it goes on past the page (over the gap, onto the next page) …
        clipsToBounds = false
    }

    fileprivate func drawingDidChange() {
        guard !applying, bounds.width > 0 else { return }
        // … and once drawn, each page shows its own part (the part over the next page is carried there)
        clipsToBounds = true
        let s = scale
        pageDrawing = drawing.transformed(using: CGAffineTransform(scaleX: 1 / s, y: 1 / s))
        let keys = drawing.strokes.map(Self.key)
        let drawn = keys.count == strokeKeys.count + 1 && Array(keys.dropLast()) == strokeKeys ? drawing.strokes.last : nil
        let gone = Set(strokeKeys).subtracting(keys)
        strokeKeys = keys
        owner?.changed(page, pageDrawing)
        // a stroke drawn (or brought back by Redo) over the page's edge: its parts on the other pages;
        // one undone or erased: its parts there go with it
        if let drawn { owner?.carryOver(drawn, from: self) }
        if !gone.isEmpty { owner?.uncarry(gone, from: self) }
    }
}

/// Hears an overlay's drawing change (the overlay's delegate).
private final class InkCanvasWatcher: NSObject, PKCanvasViewDelegate {
    weak var overlay: InkOverlay?
    func canvasViewDrawingDidChange(_ canvas: PKCanvasView) { overlay?.drawingDidChange() }
}

/// Markup on/off for the PDF view (shown on iPad only; iPhone has no Pencil).
struct PDFMarkupButton: View {
    @ObservedObject var ink: PDFInk
    #if DEBUG
    private var testValue: String {
        guard PDFInk.anyInput else { return "" }
        return "\(ink.testStrokes) strokes on page 1" + (ink.testStrokes2 > 0 ? ", \(ink.testStrokes2) on page 2" : "")
    }
    #else
    private var testValue: String { "" }
    #endif
    var body: some View {
        Button { ink.markup.toggle() } label: {
            Image(systemName: "pencil.tip.crop.circle")
                .symbolVariant(ink.markup ? .fill : .none)
                .foregroundStyle(ink.markup ? Color.white : Color.accentColor)
                .padding(4)
                .background(ink.markup ? Color.accentColor : .clear, in: Circle())
        }
        .accessibilityLabel(ink.markup ? "Markup on" : "Markup off")
        .accessibilityValue(testValue)
        .help("Draw on the pages with Apple Pencil")
    }
}
#else
/// A page's drawing over the Mac's PDF view (read-only: clicks go through to the page).
final class InkOverlay: NSView {
    let page: Int
    let pageSize: CGSize
    private(set) var drawing = PKDrawing()

    init(page: Int, size: CGSize, owner: PDFInk) {
        self.page = page
        pageSize = size
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func show(_ d: PKDrawing) {
        drawing = d
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard !drawing.strokes.isEmpty, pageSize.width > 0, bounds.width > 0 else { return }
        let s = bounds.width / pageSize.width
        let r = drawing.bounds
        let scale = s * (window?.backingScaleFactor ?? 2)
        // ink colours as drawn on the iPad's white page, also in dark mode
        var image: NSImage?
        (NSAppearance(named: .aqua) ?? NSAppearance.currentDrawing()).performAsCurrentDrawingAppearance {
            image = drawing.image(from: r, scale: scale)
        }
        image?.draw(in: CGRect(x: r.minX * s, y: r.minY * s, width: r.width * s, height: r.height * s),
                    from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    }
}
#endif

#if DEBUG
extension PDFInk {
    /// Screenshots: -inkDemo <json> draws strokes on a page, [{"page":0,"ink":"pen|marker|pencil",
    /// "color":"#rrggbb","alpha":1,"width":4,"points":[[x,y],…]}, …] (page points, top left origin).
    func inkDemo(_ args: [String]) {
        guard let i = args.firstIndex(of: "-inkDemo"), args.indices.contains(i + 1),
              let data = args[i + 1].data(using: .utf8),
              let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(3))
            var pages: [Int: [PKStroke]] = [:]
            for s in list {
                let page = s["page"] as? Int ?? 0
                let w = s["width"] as? Double ?? 4
                let hex = (s["color"] as? String ?? "#ff0000").dropFirst()
                let v = Int(hex, radix: 16) ?? 0xff0000
                #if os(macOS)
                let color = NSColor(red: CGFloat((v >> 16) & 255) / 255, green: CGFloat((v >> 8) & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: s["alpha"] as? Double ?? 1)
                #else
                let color = UIColor(red: CGFloat((v >> 16) & 255) / 255, green: CGFloat((v >> 8) & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: s["alpha"] as? Double ?? 1)
                #endif
                let type: PKInk.InkType = s["ink"] as? String == "marker" ? .marker : s["ink"] as? String == "pencil" ? .pencil : .pen
                let pts = (s["points"] as? [[Double]] ?? []).enumerated().map { k, p in
                    PKStrokePoint(location: CGPoint(x: p[0], y: p[1]), timeOffset: Double(k) * 0.02, size: CGSize(width: w, height: w),
                                  opacity: 1, force: 1, azimuth: 0, altitude: .pi / 2)
                }
                pages[page, default: []].append(PKStroke(ink: PKInk(type, color: color), path: PKStrokePath(controlPoints: pts, creationDate: Date())))
            }
            for (page, strokes) in pages {
                let d = PKDrawing(strokes: strokes)
                changed(page, d)
                overlays[page]?.show(d)
            }
        }
    }

    /// Simulator test of saving and loading (the simulator has no Pencil): -inkTest puts a
    /// drawing on page 1, saves it, forgets it, reads the file back and checks that it is the same;
    /// -inkMarkup turns Markup on (for a screenshot of the tool picker).
    func inkTest() {
        let args = ProcessInfo.processInfo.arguments
        inkDemo(args)
        if args.contains("-inkMarkup") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 3) { self.markup = true }
        }
        guard args.contains("-inkTest"), let u = url(0) else { return }
        Task { @MainActor in
            func log(_ s: String) { print("INK " + s); fflush(stdout) }
            try? await Task.sleep(for: .seconds(3))
            let pts = (0..<20).map { k in
                PKStrokePoint(location: CGPoint(x: 72 + Double(k) * 12, y: 120 + sin(Double(k) / 3) * 18), timeOffset: Double(k) * 0.02,
                              size: CGSize(width: 4, height: 4), opacity: 1, force: 1, azimuth: 0, altitude: .pi / 2)
            }
            let stroke = PKStroke(ink: PKInk(.pen, color: .systemRed), path: PKStrokePath(controlPoints: pts, creationDate: Date()))
            let marker = PKStroke(ink: PKInk(.marker, color: .systemYellow),
                                  path: PKStrokePath(controlPoints: [CGPoint(x: 72, y: 200), CGPoint(x: 400, y: 200)].enumerated().map { k, p in
                                      PKStrokePoint(location: p, timeOffset: Double(k), size: CGSize(width: 14, height: 14), opacity: 1, force: 1, azimuth: 0, altitude: .pi / 2)
                                  }, creationDate: Date()))
            let d = PKDrawing(strokes: [stroke, marker])
            let before = drawings[0]?.strokes.count ?? 0
            log("page 1 had \(before) strokes; overlay shown: \(overlays[0] != nil); page size \(pdfView?.document?.page(at: 0).map { InkFiles.pageSize($0) } ?? .zero) overlay bounds \(overlays[0]?.bounds.size ?? .zero)")
            changed(0, d)
            if let o = overlays[0] { o.show(d) }
            try? await Task.sleep(for: .seconds(2))
            let exists = FileManager.default.fileExists(atPath: u.path)
            log("saved \(u.lastPathComponent) exists=\(exists) size=\((try? Data(contentsOf: u).count) ?? -1)")
            drawings = [:]; stamps = [:]
            let back = InkFiles.read(u)
            log("read back strokes=\(back?.strokes.count ?? -1) bounds equal=\(back.map { abs($0.bounds.width - d.bounds.width) < 0.5 && abs($0.bounds.minY - d.bounds.minY) < 0.5 } ?? false)")
            // a change "from another device": a third stroke written to the file directly
            if let back {
                var more = back
                more.strokes.append(PKStroke(ink: PKInk(.pen, color: .systemBlue), path: PKStrokePath(controlPoints: [CGPoint(x: 72, y: 260), CGPoint(x: 300, y: 300)].enumerated().map { k, p in
                    PKStrokePoint(location: p, timeOffset: Double(k), size: CGSize(width: 3, height: 3), opacity: 1, force: 1, azimuth: 0, altitude: .pi / 2)
                }, creationDate: Date())))
                try? await Task.sleep(for: .seconds(1.2))
                InkFiles.write(more, to: u)
                try? await Task.sleep(for: .seconds(4))
                log("after outside change: page 1 strokes=\(drawings[0]?.strokes.count ?? -1) (expect 3); overlay strokes=\(overlays[0]?.drawing.strokes.count ?? -1)")
            }
            if args.contains("-inkClear") {
                changed(0, PKDrawing())
                try? await Task.sleep(for: .seconds(2))
                log("cleared: file exists=\(FileManager.default.fileExists(atPath: u.path)) (expect false)")
            }
        }
    }
}
#endif
