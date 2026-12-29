import Foundation
import WebKit
import PDFKit

// Where you stopped reading, synced between devices. Kept out of the op log (it changes all the
// time): each device writes its own small file, positions/<device>.json, in the library folder,
// and a reader opens at the newest position from any device. A position is a character offset
// into the page's text, which is the same on every device whatever the screen size. The PDF's
// page is kept beside it (`page`, `pageY`, `pageAt`), for "Continue on page 12 (from your Mac,
// 2 hours ago)".
//
// The fields added in 1.4.4 are optional: older apps (and the Windows and Linux app's
// positions.rs) read a newer file as before, ignoring them, and a file without them reads here.

// ReadingSpot, FoundSpot and DeviceModel are in ReadingSpot.swift (Foundation only, tested on
// their own: apple/position-tests).

extension FoundSpot {
    /// "your Mac", "your other iPad"…, nil when saved on this device (`whereSaved(here:model:)`).
    @MainActor var savedOn: String? { whereSaved(here: ReadingPositions.deviceLabel, model: ReadingPositions.deviceModel) }
}

@MainActor
final class ReadingPositions {
    static let shared = ReadingPositions()
    private var mine: [String: ReadingSpot]?
    private var root: URL?
    /// When the place a reader opened at was saved (by any device): a save near that place must
    /// still go out, with a fresh time, or the older place would keep winning on the other device.
    private var restoredAt: [String: Date] = [:]
    /// Writes one after another, so an older snapshot never lands after a newer one.
    private nonisolated static let writer = DispatchQueue(label: "lunta.positions", qos: .utility)

    #if os(macOS)
    static let deviceLabel = "Mac"
    #else
    static let deviceLabel = UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
    #endif
    /// This device's model, for telling two of a kind apart (`ReadingSpot.model`).
    static let deviceModel: String? = DeviceModel.name

    private func folder(_ root: URL) -> URL { root.appendingPathComponent("positions", isDirectory: true) }

    private func own(_ root: URL) -> [String: ReadingSpot] {
        if mine == nil || self.root != root { mine = Self.read(folder(root).appendingPathComponent("\(LibraryModel.deviceID).json")); self.root = root }
        return mine ?? [:]
    }

    /// Saves the place. Small moves are skipped (it saves every few seconds) unless `force`
    /// (closing the paper, leaving the app); `wait` writes it before returning (the app may be
    /// about to be closed).
    func save(_ paper: String, offset: Int, root: URL, force: Bool = false, wait: Bool = false) {
        var all = own(root)
        if !force, let old = all[paper], abs(old.offset - offset) < 40, old.at >= (restoredAt[paper] ?? .distantPast) { return }
        if let old = all[paper], old.offset == offset, old.at >= (restoredAt[paper] ?? .distantPast), Date().timeIntervalSince(old.at) < 2 { return }
        posLog("save \(offset)\(force ? " (forced)" : "")")
        // (the PDF's page kept)
        var spot = all[paper] ?? ReadingSpot(offset: offset, at: Date(), device: Self.deviceLabel)
        spot.offset = offset
        spot.at = Date()
        spot.device = Self.deviceLabel
        spot.model = Self.deviceModel
        all[paper] = spot
        store(all, root: root, wait: wait)
    }

    /// Saves the PDF's page (0 is the first) and how far down it the screen's top is (`y`, 0 to
    /// 1), the reading view's place kept. The same page again, a little lower or higher, is
    /// skipped unless `force` (closing the PDF: the page becomes the newest again).
    func savePage(_ paper: String, page: Int, y: Double? = nil, root: URL, force: Bool = false, wait: Bool = false) {
        var all = own(root)
        if !force, let old = all[paper], old.page == page, abs((old.pageY ?? 0) - (y ?? 0)) < 0.1 { return }
        posLog("save page \(page) at \(y ?? 0)\(force ? " (forced)" : "")")
        // only the page read so far: a place that older apps (and the reading view) pass over
        var spot = all[paper] ?? ReadingSpot(offset: 0, at: .distantPast, device: Self.deviceLabel)
        spot.page = page
        spot.pageY = y.map { min(1, max(0, $0)) }
        spot.pageAt = Date()
        spot.device = Self.deviceLabel
        spot.model = Self.deviceModel
        all[paper] = spot
        store(all, root: root, wait: wait)
    }

    private func store(_ all: [String: ReadingSpot], root: URL, wait: Bool) {
        mine = all
        let dir = folder(root)
        let data = try? JSONEncoder().encode(all)
        let write = {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            try? data?.write(to: dir.appendingPathComponent("\(LibraryModel.deviceID).json"), options: .atomic)
        }
        if wait { Self.writer.sync(execute: write) } else { Self.writer.async(execute: write) }
    }

    /// `done` on the main thread once every save asked for so far is written (the writes go one
    /// after another).
    static func whenWritten(_ done: @escaping @MainActor () -> Void) {
        writer.async { DispatchQueue.main.async { MainActor.assumeIsolated { done() } } }
    }

    /// The reader went to this place (saved at `spot.at`).
    func restored(_ paper: String, _ spot: ReadingSpot) { restoredAt[paper] = spot.at }

    /// The most recent position from any device.
    func latest(_ paper: String, root: URL) async -> ReadingSpot? {
        await find(paper, root: root)?.spot
    }

    /// The most recent reading-view place from any device, and where it was saved.
    func find(_ paper: String, root: URL) async -> FoundSpot? {
        await newest(paper, root: root, reading: true)
    }

    /// The PDF's most recent page from any device, and where it was read.
    func findPage(_ paper: String, root: URL) async -> FoundSpot? {
        await newest(paper, root: root, reading: false)
    }

    /// When a spot was saved: its reading view's place (`reading`) or its PDF's page.
    nonisolated private static func time(_ s: ReadingSpot, reading: Bool) -> Date? {
        if reading { return s.at > .distantPast ? s.at : nil }
        return s.page == nil ? nil : s.pageAt
    }

    private struct Newest: Sendable {
        var spot: ReadingSpot?
        var mine = false
        /// Devices per kind, from their files (this one's not counted).
        var kinds: [String: Int] = [:]
    }

    private func newest(_ paper: String, root: URL, reading: Bool) async -> FoundSpot? {
        let dir = folder(root)
        let ownName = "\(LibraryModel.deviceID).json"
        let fromFiles = await Task.detached(priority: .userInitiated) { () -> Newest in
            let fm = FileManager.default
            guard let files = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) else { return Newest() }
            // other devices' files: placeholders not downloaded yet, or local copies that iCloud
            // knows are out of date (the other device read further). Ask for all of them at once
            // and wait for them together, briefly.
            let urls = Set(files.compactMap { f -> URL? in
                let u = f.pathExtension == "icloud" && f.lastPathComponent.hasPrefix(".") ? CloudLibrary.realURL(forPlaceholder: f.path) : f
                return u.pathExtension == "json" ? u : nil
            }).sorted { $0.path < $1.path }
            let others = urls.filter { $0.lastPathComponent != ownName }
            others.forEach(CloudLibrary.startDownload)
            let deadline = Date().addingTimeInterval(2)
            while Date() < deadline, others.contains(where: { !Self.isCurrent($0) }) {
                try? await Task.sleep(for: .milliseconds(150))
            }
            var found = Newest()
            var bestAt = Date.distantPast
            for u in urls where CloudLibrary.isDownloaded(u) {     // (a dataless file would block the read)
                let all = Self.read(u)
                let mine = u.lastPathComponent == ownName
                // the device's kind: as its newest spot says (an iPad's older ones say "iPhone")
                if !mine, let kind = all.values.max(by: { max($0.at, $0.pageAt ?? .distantPast) < max($1.at, $1.pageAt ?? .distantPast) })?.device {
                    found.kinds[kind, default: 0] += 1
                }
                if let s = all[paper], let t = Self.time(s, reading: reading), t > bestAt {
                    (found.spot, found.mine, bestAt) = (s, mine, t)
                }
            }
            return found
        }.value
        let kinds = fromFiles.kinds.merging([Self.deviceLabel: 1]) { $0 + $1 }
        let filesAt = fromFiles.spot.flatMap { Self.time($0, reading: reading) } ?? .distantPast
        // this device's own place, which may still be on its way to the file
        if let m = own(root)[paper], let t = Self.time(m, reading: reading), t > filesAt {
            return FoundSpot(spot: m, mine: true, ofKind: kinds[m.device] ?? 1)
        }
        guard let s = fromFiles.spot else { return nil }
        return FoundSpot(spot: s, mine: fromFiles.mine, ofKind: kinds[s.device] ?? 1)
    }

    /// True when the file is here and is iCloud's newest version (or isn't in iCloud).
    nonisolated private static func isCurrent(_ url: URL) -> Bool {
        var u = URL(fileURLWithPath: url.path)
        u.removeAllCachedResourceValues()
        guard FileManager.default.fileExists(atPath: u.path) else { return false }
        guard let v = try? u.resourceValues(forKeys: [.isUbiquitousItemKey, .ubiquitousItemDownloadingStatusKey]),
              v.isUbiquitousItem == true else { return true }
        return v.ubiquitousItemDownloadingStatus == .current
    }

    nonisolated static func read(_ url: URL) -> [String: ReadingSpot] {
        guard let d = try? Data(contentsOf: url) else { return [:] }
        return (try? JSONDecoder().decode([String: ReadingSpot].self, from: d)) ?? [:]
    }
}

extension ReaderAssets {
    static let positionJS = #"""
    (function(){
      // a book read chapter by chapter: this page's text starts here in the whole reading view's
      // text, where the places the app saves and asks for are (see Highlights.swift); 0 for a paper
      function base(){
        var m = document.querySelector('meta[name="lunta-text-base"]');
        return m ? (parseInt(m.getAttribute('content'), 10) || 0) : 0;
      }
      // a text node of the title page's written words, hidden while it shows the library's current
      // details (TitlePage.swift): it is still counted, but it has no box on the screen, so its line is
      // the element that shows it
      function shownFor(n){
        var e = n.parentElement, w = e && e.closest ? e.closest('.m-tp-was') : null;
        return w ? w.parentElement : null;
      }
      function nodes(){
        var out = [], w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, null), n;
        while ((n = w.nextNode())) out.push(n);
        return out;
      }
      // character offset of the first text visible near the top of the screen
      window.luntaReadingOffset = function(){
        var ns = nodes(), pos = 0;
        // pages: the exact character at the start of the page, so the place survives new page sizes
        // scroll: the character in the first line under the top edge (the middle of the line, clear of margins)
        // (a figure or the gap between paragraphs at that point: a little lower, then off-centre,
        // before falling back to the start of the first visible paragraph, which can be far above)
        var origin = window.luntaPageOrigin && window.luntaPageOrigin();
        var w = window.innerWidth, points = origin ? [origin] : [];
        if (!origin) [64, 84, 110, 140, 180, 230].forEach(function(y){ [0.5, 0.3, 0.7].forEach(function(x){ points.push({ x: w * x, y: y }); }); });
        for (var p = 0; p < points.length && document.caretRangeFromPoint; p++) {
          var c = document.caretRangeFromPoint(points[p].x, points[p].y);
          if (!c || c.startContainer.nodeType !== 3 || !c.startContainer.nodeValue.trim()) continue;
          pos = 0;
          for (var j = 0; j < ns.length; j++) { if (ns[j] === c.startContainer) return pos + c.startOffset; pos += ns[j].nodeValue.length; }
        }
        pos = 0;
        for (var i = 0; i < ns.length; i++) {
          var n = ns[i], len = n.nodeValue.length;
          if (n.nodeValue.trim()) {
            var r = document.createRange(); r.selectNodeContents(n);
            var b = r.getBoundingClientRect(), sh = b.height > 0 ? null : shownFor(n);
            if (sh) b = sh.getBoundingClientRect();
            if (b.height > 0 && b.bottom > 40 && b.right > 1 && b.left < window.innerWidth) return pos;
          }
          pos += len;
        }
        return pos;
      };
      window.luntaScrollToOffset = function(off){
        var ns = nodes(), pos = 0;
        for (var i = 0; i < ns.length; i++) {
          var len = ns[i].nodeValue.length;
          if (pos + len > off) {
            var el = ns[i].parentElement; if (!el) return false;
            var sh = shownFor(ns[i]);
            if (window.luntaPaged && window.luntaPaged()) {
              var r = document.createRange(), k = Math.max(0, Math.min(len - 1, off - pos));
              r.setStart(ns[i], k); r.setEnd(ns[i], Math.min(len, k + 1));
              var rs = r.getClientRects();
              return window.luntaShowRect(sh ? sh.getBoundingClientRect() : rs.length ? rs[0] : el.getBoundingClientRect(), false);
            }
            // the line holding that exact character, just under the top edge
            var cr = document.createRange(), ck = Math.max(0, Math.min(len - 1, off - pos));
            cr.setStart(ns[i], ck); cr.setEnd(ns[i], Math.min(len, ck + 1));
            var crs = cr.getClientRects(), box = sh ? sh.getBoundingClientRect() : crs.length ? crs[0] : el.getBoundingClientRect();
            var top = box.top + window.scrollY - 60;
            window.scrollTo({ top: Math.max(0, top), behavior: 'instant' });
            return true;
          }
          pos += len;
        }
        return false;
      };
      // goes to the offset and keeps it there while figures and tables load and push the text down
      // (and, in pages, while the pages are laid out again for the real screen size), until you
      // touch or scroll (or after 6 s)
      // (`at`: in the whole reading view's text, as luntaPlace gives it)
      var held = null;
      window.luntaHoldOffset = function(at){
        if (window.luntaHold) window.luntaHold();
        held = at;
        var off = Math.max(0, at - base());
        var ok = window.luntaScrollToOffset(off);
        // pages: a new layout goes back to this place, not to the page shown before
        if (window.luntaKeepPlace) window.luntaKeepPlace(off);
        var stopped = false, again = function(){ if (!stopped) { window.luntaScrollToOffset(off); if (window.luntaKeepPlace) window.luntaKeepPlace(off); } };
        var ro = window.ResizeObserver ? new ResizeObserver(again) : null;
        if (ro) ro.observe(document.body);
        // pages grow sideways inside a body of fixed size, which ResizeObserver doesn't see
        var root = document.documentElement, size = root.scrollWidth + 'x' + root.scrollHeight;
        var poll = setInterval(function(){ var s = root.scrollWidth + 'x' + root.scrollHeight; if (s !== size) { size = s; again(); } }, 200);
        var imgs = Array.prototype.slice.call(document.images);
        imgs.forEach(function(i){ if (!i.complete) i.addEventListener('load', again); });
        var events = ['touchstart', 'wheel', 'keydown', 'mousedown'];
        var stop = function(){
          if (stopped) return; stopped = true; held = null;
          if (ro) ro.disconnect();
          clearInterval(poll);
          imgs.forEach(function(i){ i.removeEventListener('load', again); });
          events.forEach(function(e){ window.removeEventListener(e, stop, true); });
          if (window.luntaHold === stop) window.luntaHold = null;
        };
        events.forEach(function(e){ window.addEventListener(e, stop, true); });
        setTimeout(stop, 6000);
        window.luntaHold = stop;
        return ok;
      };
      // the place to save: while holding, the place being held (the page may not have settled);
      // in pages, the place the pages are kept at (the page's first word would creep back);
      // otherwise the first text on the screen
      // (in the whole reading view's text: a chapter's place plus where its text starts)
      window.luntaPlace = function(){
        if (held != null) return held;
        var a = window.luntaPageAnchor && window.luntaPageAnchor();
        return (a != null ? a : window.luntaReadingOffset()) + base();
      };
    })();
    """#
}

extension ReaderController {
    func readingOffset() async -> Int? {
        (try? await webView?.evaluateJavaScript("luntaPlace()")) as? Int
    }
    /// Goes to a place (in the whole reading view's text); in a book read chapter by chapter, in
    /// the part that holds it (opened first if it isn't the one shown).
    func scroll(toOffset o: Int) {
        if let ch = chapters, !ch.holds(o) {
            ch.go(ch.part(forOffset: o), then: .offset(o))
            return
        }
        webView?.evaluateJavaScript("luntaHoldOffset(\(o))")
    }
}

import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// Restores and keeps saving the reading position of one paper (used by both readers).
@MainActor
final class PositionKeeper: ObservableObject {
    @Published var note: String?
    private var started = false
    /// Saving starts only once the page is at the saved place (or there was none): before that
    /// the page shows its top, and saving that would wipe the place on every device.
    private var ready = false
    /// The place last measured (after the restore), saved as is when the reader closes or the app
    /// is left: by then the web view may be gone or too slow to answer.
    private var last: Int?
    private var paper: String?
    private var root: URL?
    private weak var controller: ReaderController?
    private var saver: Task<Void, Never>?
    private var quitting: NSObjectProtocol?
    /// Called once the page is at its place (restored, or there was none to restore).
    var onSettled: (() -> Void)?

    init() {
        #if os(macOS)
        quitting = NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.saveLast(wait: true) }
        }
        #endif
    }

    deinit { if let quitting { NotificationCenter.default.removeObserver(quitting) } }

    /// A book read chapter by chapter opens another part (ChapterReader.swift): when it has
    /// loaded, the place is `offset` (in the whole reading view's text), moved to if `scroll`
    /// (otherwise the part opens at its top, or the reader shows an anchor in it).
    func partChanged(to offset: Int, scroll: Bool) {
        started = true
        last = offset
        skipScroll = !scroll
    }
    private var skipScroll = false

    func pageReady(_ paper: String, model: LibraryModel, controller: ReaderController) {
        self.paper = paper; self.root = model.libraryURL; self.controller = controller
        let again = started
        let skip = skipScroll
        skipScroll = false
        started = true
        ready = false
        saver?.cancel()
        saver = Task { [weak self, weak controller] in
            // the page loaded again (its web process was closed, or another chapter of a book
            // opened): back to the place it was at, or to the place given for it
            if again, skip {
                // (the part's top, or what the reader shows in it)
            } else if again, let o = self?.last {
                try? await Task.sleep(for: .milliseconds(350))
                guard !Task.isCancelled else { return }
                controller?.scroll(toOffset: o)
            } else if let found = await ReadingPositions.shared.find(paper, root: model.libraryURL) {
                let spot = found.spot
                guard !Task.isCancelled else { return }
                ReadingPositions.shared.restored(paper, spot)
                if spot.offset > 300 {
                    try? await Task.sleep(for: .milliseconds(350))   // let figures and tables settle first
                    guard !Task.isCancelled else { return }
                    posLog("restore \(spot.offset) from \(spot.device)")
                    controller?.scroll(toOffset: spot.offset)
                    self?.show(found.savedOn.map { "Continuing where you left off on \($0)" } ?? "Continuing where you left off")
                }
                self?.last = spot.offset
            }
            guard !Task.isCancelled else { return }
            self?.ready = true
            self?.onSettled?()
            await self?.keepSaving()
        }
    }

    /// The place is measured every second (kept for closing and leaving the app) and saved every third.
    private func keepSaving() async {
        var tick = 0
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, let paper, let root, let o = await controller?.readingOffset(), !Task.isCancelled else { continue }
            last = o
            tick += 1
            if tick % 3 == 0 { ReadingPositions.shared.save(paper, offset: o, root: root) }
        }
    }

    /// The reader is showing again after `stop` without loading the page again (a full-screen
    /// figure covered it): carry on saving from where it was.
    func resume() {
        guard started, saver == nil, last != nil else { return }
        ready = true
        saver = Task { [weak self] in await self?.keepSaving() }
    }

    private func show(_ text: String) {
        note = text
        Task { try? await Task.sleep(for: .seconds(3)); withAnimation { note = nil } }
    }

    /// The last place measured, saved right away (`wait`: written before returning).
    private func saveLast(wait: Bool = false) {
        guard ready, let paper, let root, let last else { return }
        ReadingPositions.shared.save(paper, offset: last, root: root, force: true, wait: wait)
    }

    /// Measures the place once more and saves it (the web view is held on to until it answers).
    private func saveFresh(then done: @escaping () -> Void = {}) {
        guard ready, let paper, let root, let v = controller?.webView else { done(); return }
        Task {
            if let o = (try? await v.evaluateJavaScript("luntaPlace()")) as? Int, self.ready || self.saver == nil {
                self.last = o
                ReadingPositions.shared.save(paper, offset: o, root: root, force: true)
            }
            done()
        }
    }

    /// Now (leaving the app: iOS may close it in the background).
    func saveNow(_ paper: String, model: LibraryModel, controller: ReaderController) {
        posLog("leaving the app: ready=\(ready) last=\(last.map(String.init) ?? "-")")
        #if os(iOS)
        // Not waited for here: the scene going inactive (Split View, the app switcher, a call)
        // would hold the main thread until the file is written, behind any write before it. The
        // background time keeps the app running until the writes are done, the fresh place too.
        let app = UIApplication.shared
        var task = UIBackgroundTaskIdentifier.invalid
        task = app.beginBackgroundTask(withName: "Save reading place") { app.endBackgroundTask(task); task = .invalid }
        saveLast()
        saveFresh {
            ReadingPositions.whenWritten { if task != .invalid { app.endBackgroundTask(task); task = .invalid } }
        }
        #else
        saveLast(wait: true)
        saveFresh()
        #endif
    }

    func stop(_ paper: String, model: LibraryModel, controller: ReaderController) {
        saver?.cancel()
        saveLast()
        saveFresh()
        saver = nil
        ready = false
    }
}

struct ResumeNote: View {
    let text: String?
    var body: some View {
        if let text {
            Label(text, systemImage: "bookmark.fill")
                .font(.footnote.weight(.medium))
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(.regularMaterial, in: Capsule())
                .padding(.top, 10)
                .motionTransition(.move(edge: .top).combined(with: .opacity))
        }
    }
}

/// The PDF's page for one paper (ReadingSpot.page): saved as it changes, and the page last read
/// on another device offered when the PDF opens ("Continue on page 12 (from your Mac)"), as the
/// reading view continues at its place. The page last read on this device is gone to when the
/// PDF opens at its first page (an iPad window that shows a page of its own keeps it).
@MainActor
final class PDFPlaceKeeper: ObservableObject {
    struct Offer: Equatable {
        /// 0 is the first.
        var page: Int
        /// How far down the page (ReadingSpot.pageY).
        var y: Double
        /// "your Mac" (FoundSpot.savedOn).
        var from: String
        /// "2 hours ago".
        var ago: String
    }
    @Published var offer: Offer?
    @Published var note: String?
    private weak var view: PDFView?
    private var paper: String?
    private var root: URL?
    private var observer: NSObjectProtocol?
    private var pending: Task<Void, Never>?
    /// Pages are saved once the page to open at is settled: the first page the PDF opens at would
    /// otherwise become the newest, on every device.
    private var ready = false
    private var looked = false
    private var quitting: NSObjectProtocol?

    init() {
        #if os(macOS)
        // (quitting the app may not close the PDF's view first)
        quitting = NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.saveNow() }
        }
        #endif
    }

    private var currentPage: Int? { view.flatMap { v in v.currentPage.flatMap { v.document?.index(for: $0) } } }

    /// How far down the current page the top of the view is (0 to 1); 0 when the top shows the
    /// page before it.
    private var currentY: Double? {
        guard let v = view, let page = v.currentPage, let dest = v.currentDestination else { return nil }
        guard dest.page == page else { return 0 }
        let b = page.bounds(for: v.displayBox)
        guard b.height > 0 else { return nil }
        // (page space: y grows upwards from the page's bottom)
        return min(1, max(0, Double((b.maxY - dest.point.y) / b.height)))
    }

    /// The PDF view is showing the paper's PDF (again: a new view keeps what was looked up).
    func attach(_ v: PDFView, paper: String, root: URL) {
        guard view !== v || self.paper != paper else { return }
        view = v
        self.paper = paper
        self.root = root
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = NotificationCenter.default.addObserver(forName: .PDFViewPageChanged, object: v, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.pageChanged() }
        }
        guard !looked else { return }
        looked = true
        Task { [weak self] in
            let found = await ReadingPositions.shared.findPage(paper, root: root)
            guard let self, self.paper == paper else { return }
            defer { self.ready = true }
            guard let found, let page = found.spot.page, page > 0,
                  let count = self.view?.document?.pageCount, page < count, self.currentPage != page else { return }
            let y = found.spot.pageY ?? 0
            if let from = found.savedOn {
                withAnimation { self.offer = Offer(page: page, y: y, from: from, ago: timeAgo(found.spot.pageAt ?? Date())) }
                let shown = self.offer
                Task { [weak self] in
                    try? await Task.sleep(for: .seconds(12))
                    if let self, self.offer == shown { withAnimation { self.offer = nil } }
                }
            } else if (self.currentPage ?? 0) == 0 {
                posLog("restore page \(page) at \(y)")
                self.go(page, y: y)
                self.show("Continuing on page \(page + 1)")
            }
        }
    }

    /// Goes to a page (0 is the first), `y` of the way down it (0 its top), and takes the offer
    /// away.
    func go(_ page: Int, y: Double = 0) {
        withAnimation { offer = nil }
        guard let v = view, let d = v.document, d.pageCount > 0, let pg = d.page(at: min(max(0, page), d.pageCount - 1)) else { return }
        let b = pg.bounds(for: v.displayBox)
        if y > 0.02, b.height > 0 {
            v.go(to: PDFDestination(page: pg, at: CGPoint(x: kPDFDestinationUnspecifiedValue, y: b.maxY - CGFloat(min(1, y)) * b.height)))
        } else {
            v.go(to: pg)
        }
    }

    func dismissOffer() { withAnimation { offer = nil } }

    private func pageChanged() {
        guard let p = currentPage else { return }
        if offer?.page == p { withAnimation { offer = nil } }
        pending?.cancel()
        pending = Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            self?.save(force: false)
        }
    }

    private func save(force: Bool, wait: Bool = false) {
        guard ready, let paper, let root, let p = currentPage else { return }
        ReadingPositions.shared.savePage(paper, page: p, y: currentY, root: root, force: force, wait: wait)
    }

    /// Leaving the app (iOS may close it in the background): the page and the place on it now, if
    /// they moved (switching apps alone doesn't make an older page the newest everywhere).
    func saveNow() {
        guard ready, view != nil else { return }
        pending?.cancel()
        pending = nil
        #if os(iOS)
        // not waited for (the scene going inactive would hold the main thread): the background
        // time keeps the app running until it is written, as PositionKeeper.saveNow does
        let app = UIApplication.shared
        var task = UIBackgroundTaskIdentifier.invalid
        task = app.beginBackgroundTask(withName: "Save PDF page") { app.endBackgroundTask(task); task = .invalid }
        save(force: false)
        ReadingPositions.whenWritten { if task != .invalid { app.endBackgroundTask(task); task = .invalid } }
        #else
        save(force: false, wait: true)
        #endif
    }

    /// The PDF is closed (or the reader is): its page saved as the newest.
    func stop() {
        pending?.cancel()
        pending = nil
        save(force: true)
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        view = nil
    }

    private func show(_ text: String) {
        note = text
        Task { try? await Task.sleep(for: .seconds(3)); withAnimation { note = nil } }
    }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        if let quitting { NotificationCenter.default.removeObserver(quitting) }
    }
}

/// Over the top of the PDF: "Continue on page 12 (from your Mac, 2 hours ago)", or "Continuing on
/// page 12".
struct PDFPlaceNote: View {
    @ObservedObject var place: PDFPlaceKeeper

    var body: some View {
        VStack(spacing: 0) {
            if let o = place.offer {
                HStack(spacing: 10) {
                    Button { place.go(o.page, y: o.y) } label: {
                        Label("Continue on page \(o.page + 1) (from \(o.from), \(o.ago))", systemImage: "bookmark.fill")
                            .font(.footnote.weight(.medium))
                    }
                    .buttonStyle(.plain)
                    Button { place.dismissOffer() } label: {
                        Image(systemName: "xmark").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Dismiss")
                }
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(.regularMaterial, in: Capsule())
                .padding(.top, 10)
                .motionTransition(.move(edge: .top).combined(with: .opacity))
            } else {
                ResumeNote(text: place.note)
            }
        }
        .animation(.easeOut, value: place.note)
    }
}

func posLog(_ s: String) {
    #if DEBUG
    if ProcessInfo.processInfo.arguments.contains("-posTrace") { print("POS keeper: " + s); fflush(stdout) }
    #endif
}
