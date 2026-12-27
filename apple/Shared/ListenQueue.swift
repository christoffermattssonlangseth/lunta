import SwiftUI
import WebKit

/// The listening queue: papers to read aloud one after another (Listen Next, Listen Later in a
/// paper's menu). When the paper being read ends, the next in the queue is opened in the
/// background and read from its start, in its language's voice (the natural voice where the
/// reader would use it). The queue is this device's own (kept in its settings, not synced).
@MainActor
final class ListenQueue: ObservableObject {
    static let shared = ListenQueue()

    /// Papers to read after the one playing, first first.
    @Published private(set) var ids: [String] = UserDefaults.standard.stringArray(forKey: "listenQueue") ?? [] {
        didSet { UserDefaults.standard.set(ids, forKey: "listenQueue") }
    }
    /// Opening the next paper to read it.
    @Published private(set) var starting: String?
    /// The next paper's paragraphs, read while the app is in front (a web view in the background may not run).
    private var prepared: (id: String, items: [NarrationItem], language: String?)?

    private var model: LibraryModel? { NowPlaying.shared.model }

    /// Papers that can be read aloud (they have a reading view).
    func listenable(_ ids: [String]) -> [String] {
        ids.filter { model?.paper($0)?.hasEpub == true }
    }

    /// Read these next, right after the paper playing (in this order). Nothing playing: the first starts now.
    func listenNext(_ ids: [String]) {
        let add = listenable(ids)
        guard !add.isEmpty else { return }
        self.ids.removeAll { add.contains($0) }
        self.ids.insert(contentsOf: add, at: 0)
        startIfIdle()
        prepareNext()
    }

    /// Read these after the rest of the queue. Nothing playing: the first starts now.
    func listenLater(_ ids: [String]) {
        let add = listenable(ids).filter { !self.ids.contains($0) }
        guard !add.isEmpty else { return }
        self.ids.append(contentsOf: add)
        startIfIdle()
        prepareNext()
    }

    func remove(_ id: String) { ids.removeAll { $0 == id } }
    func clear() { ids = []; prepared = nil }
    func move(from: IndexSet, to: Int) { ids.move(fromOffsets: from, toOffset: to) }

    private func startIfIdle() {
        guard Narrator.active == nil, starting == nil else { return }
        playNext()
    }

    /// The paper playing ended (NowPlaying.paperEnded), or nothing plays: the queue's next paper.
    func playNext() {
        guard starting == nil else { return }
        while let id = ids.first {
            ids.removeFirst()
            guard model?.paper(id) != nil else { continue }   // deleted meanwhile
            starting = id
            Task {
                let ok = await start(id)
                starting = nil
                if !ok { playNext() } else { prepareNext() }
            }
            return
        }
    }

    /// Reads the next paper's paragraphs ahead of time.
    func prepareNext() {
        guard let id = ids.first, prepared?.id != id else { return }
        Task {
            guard let got = await items(of: id), ids.first == id else { return }
            prepared = (id, got.items, got.language)
        }
    }

    private func items(of id: String) async -> (items: [NarrationItem], language: String?)? {
        guard let model, let p = model.paper(id), p.hasEpub, await model.ensureLocal(id, .epub) != nil else { return nil }
        let lib = model.lib
        guard let book = try? await Task.detached(operation: { try lib.openEpub(id: id) }).value else { return nil }
        let got = await PageTextExtractor.read(URL(fileURLWithPath: book.combined), readAccess: URL(fileURLWithPath: book.dir))
        return got.items.isEmpty ? nil : got
    }

    /// Opens a paper without a reader and reads it aloud from its start, as its reader would
    /// (its reader, opened while it plays, takes the narration over).
    private func start(_ id: String) async -> Bool {
        guard let model, let p = model.paper(id) else { return false }
        let got: (items: [NarrationItem], language: String?)
        if let pre = prepared, pre.id == id { got = (pre.items, pre.language); prepared = nil }
        else if let read = await items(of: id) { got = read }
        else { return false }
        let n = Narrator()
        let title = p.meta.title
        n.setLanguage(got.language)
        if n.language != "en" {
            n.load(got.items, title: title)
        } else if await model.loadNeuralNarration(id, into: n, pageItems: got.items) {
            // a natural-voice narration rendered on the Mac
        } else {
            #if os(macOS)
            if KokoroLive.shared.installed {
                n.loadLive(got.items, title: title) { item in await KokoroLive.shared.clip(Narrator.spoken(item), kind: item.kind) }
            } else {
                n.load(got.items, title: title)
            }
            #else
            if PhoneVoice.shared.downloaded {
                n.loadLive(got.items, title: title) { item in await PhoneVoice.shared.clip(Narrator.spoken(item), kind: item.kind) }
            } else {
                n.load(got.items, title: title)
            }
            #endif
        }
        n.paperID = id
        // a reader of the paper already open would have its own narrator: it isn't told, and its
        // player shows the Now Playing bar for this one
        Narrator.active?.stop()
        n.play(from: 0)
        return true
    }
}

/// Listen Next and Listen Later, in a paper's menu (one or several papers).
struct ListenMenuItems: View {
    let ids: [String]

    var body: some View {
        let ok = ListenQueue.shared.listenable(ids)
        if !ok.isEmpty {
            Button("Listen Next", systemImage: "text.line.first.and.arrowtriangle.forward") { ListenQueue.shared.listenNext(ok) }
            Button("Listen Later", systemImage: "text.line.last.and.arrowtriangle.forward") { ListenQueue.shared.listenLater(ok) }
        }
    }
}

/// The player's Sleep Timer menu: stop listening in 15–60 minutes or at the end of the paper.
struct SleepTimerMenu: View {
    @ObservedObject private var now = NowPlaying.shared

    var body: some View {
        Menu {
            ForEach([15, 30, 45, 60], id: \.self) { m in
                Button("\(m) Minutes") { now.sleepIn(minutes: m) }
            }
            Button("End of Paper") { now.sleepAtEndOfPaper() }
            if now.sleep != .off {
                Divider()
                Button("Turn Off Timer") { now.cancelSleep() }
            }
        } label: {
            Label(now.sleepLabel.map { "Sleep Timer (\($0))" } ?? "Sleep Timer", systemImage: "moon.zzz")
        }
    }
}

/// The player's Up Next menu: the papers queued, each to remove; Clear.
struct ListenQueueMenu: View {
    @ObservedObject private var queue = ListenQueue.shared
    @ObservedObject private var now = NowPlaying.shared

    var body: some View {
        if !queue.ids.isEmpty {
            Menu {
                ForEach(Array(queue.ids.enumerated()), id: \.element) { i, id in
                    Menu("\(i + 1). \(title(id))") {
                        Button("Play Now") { queue.listenNext([id]); now.narrator?.stop(); queue.playNext() }
                        Button("Remove from Up Next", role: .destructive) { queue.remove(id) }
                    }
                }
                Divider()
                Button("Clear Up Next") { queue.clear() }
            } label: {
                Label("Up Next (\(queue.ids.count))", systemImage: "list.bullet")
            }
        }
    }

    private func title(_ id: String) -> String {
        let t = now.model?.paper(id)?.meta.title ?? "Paper"
        return t.count > 60 ? String(t.prefix(58)) + "…" : t
    }
}

/// Loads a reading-view document in an invisible web view and runs the narration extractor,
/// so rendered narration (and the listening queue) uses exactly the same paragraphs (and ids)
/// as the reader.
@MainActor
final class PageTextExtractor: NSObject, WKNavigationDelegate {
    private var cont: CheckedContinuation<Void, Never>?
    private var webView: WKWebView?

    static func items(of url: URL, readAccess: URL) async -> [NarrationItem] {
        await read(url, readAccess: readAccess).items
    }

    /// The paragraphs and the page's language (`<html lang>`).
    static func read(_ url: URL, readAccess: URL) async -> (items: [NarrationItem], language: String?) {
        let x = PageTextExtractor()
        return await x.run(url, readAccess)
    }

    private func run(_ url: URL, _ readAccess: URL) async -> (items: [NarrationItem], language: String?) {
        let cfg = WKWebViewConfiguration()
        cfg.onlyLuntasScripts()   // the paper's own scripts never run (ReaderLinks.swift)
        cfg.userContentController.addUserScript(WKUserScript(source: ReaderAssets.narrationJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        let v = WKWebView(frame: CGRect(x: 0, y: 0, width: 800, height: 1000), configuration: cfg)
        v.navigationDelegate = self
        webView = v
        await withCheckedContinuation { c in
            cont = c
            v.loadFileURL(url, allowingReadAccessTo: readAccess)
        }
        let language = (try? await v.evaluateJavaScript("document.documentElement.lang || ''")) as? String
        guard let json = try? await v.evaluateJavaScript("luntaNarration(false)") as? String,
              let data = json.data(using: .utf8) else { return ([], language) }
        return ((try? JSONDecoder().decode([NarrationItem].self, from: data)) ?? [], language)
    }

    nonisolated func webView(_ w: WKWebView, didFinish n: WKNavigation!) {
        Task { @MainActor in self.cont?.resume(); self.cont = nil }
    }

    nonisolated func webView(_ w: WKWebView, didFail n: WKNavigation!, withError e: Error) {
        Task { @MainActor in self.cont?.resume(); self.cont = nil }
    }
}
