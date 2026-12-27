import SwiftUI
import LuntaCore

// Both LuntaCore and Paper2EpubKit define a PaperMeta; in the app it means the library's.
typealias PaperMeta = LuntaCore.PaperMeta

@main
struct LuntaiOSApp: App {
    /// (the one holder, also what Shortcuts' actions wait for the library from: LuntaIntents.swift)
    @StateObject private var holder = ModelHolder.shared
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        // the library (iPad: more than one, from the app switcher or a paper's Open in New Window's ⌘N)
        WindowGroup(id: "library") {
            LuntaWindow(holder: holder) { RootScreen() }
        }
        // the menu bar (iPad) and the keyboard: in the window in front, on its reader or its list
        .commands { LuntaIOSCommands() }
        .onChange(of: phase) { _, p in
            if p == .active, let m = holder.model {
                m.refresh(); m.freshenReadingViews(); Task { await m.importShared() }
                DriveLibrarySync.shared.cameToFront()   // a library in Google Drive: sync unless it just did
            }
            if p == .background { MorningNotice.schedule() }
        }
        .backgroundTask(.appRefresh(MorningNotice.taskID)) { await MorningNotice.refresh() }

        // iPad: a paper in a window of its own (Open in New Window), beside the library or another paper.
        // Its paper is what iPadOS keeps to bring the window back.
        WindowGroup("Paper", id: PaperWindow.group, for: PaperWindow.self) { $paper in
            LuntaWindow(holder: holder) {
                if let paper { PaperWindowScreen(paperID: paper.id) }
            }
        }
        // links (the widget, Safari) go to a library window, not a paper's
        .handlesExternalEvents(matching: [])
    }

    init() {
        MorningNotice.shared.install()
    }
}

/// The library, in whatever shape the device wants it (iPadLibrary.swift). In a DEBUG build
/// `-widgetPreview` shows the Home Screen widget's sizes instead, for the layout check.
struct RootScreen: View {
    @EnvironmentObject var model: LibraryModel

    var body: some View {
        Group {
            #if DEBUG
            if ProcessInfo.processInfo.arguments.contains("-widgetPreview") { WidgetPreviewScreen() } else { AdaptiveLibrary() }
            #else
            AdaptiveLibrary()
            #endif
        }
        // a PDF just added with highlights from another app: offered (PDFMarks.swift)
        .modifier(PDFMarksOfferAlert(model: model))
    }
}

/// A window's content once the library is open (the first launch's questions and the library's
/// progress until then), in the app's tint and appearance. Each window is its own scene, with its
/// own id (SceneRouter).
struct LuntaWindow<Content: View>: View {
    @ObservedObject var holder: ModelHolder
    @ViewBuilder var content: () -> Content
    @State private var scene = UUID()
    /// What the menu bar's commands act on in this window (SceneCommands.swift). Not observed here:
    /// only its undo manager, once the window is known, goes into the environment.
    @State private var commands = SceneCommands()
    @State private var libraryUndo: UndoManager?
    @AppStorage(AppAppearance.key) private var appearance = AppAppearance.system.rawValue

    var body: some View {
        Group {
            if let model = holder.model {
                content().environmentObject(model)
                    .environment(\.sceneCommands, commands)
                    .environment(\.libraryUndo, libraryUndo)
                    .onAppear { commands.model = model }
                    .alert(FoundInICloud.title, isPresented: $holder.foundInICloud.inScene("foundInICloud", scene)) {
                        Button(FoundInICloud.switchButton) { holder.showStorage = true }
                        Button("OK", role: .cancel) {}
                    } message: { Text(FoundInICloud.message) }
                    .sheet(isPresented: $holder.showStorage.inScene("showStorage", scene)) { LibraryStorageSheet().environmentObject(model) }
                    .sheet(isPresented: Binding(get: { holder.showsOtherDevices }, set: { holder.showsOtherDevices = $0 }).inScene("otherDevices", scene)) {
                        if let o = holder.otherDevices { OtherDevicesView(plan: o.plan, storage: o.storage).environmentObject(model) }
                    }
            } else if let ask = holder.asking {
                StorageChoiceView(recommended: ask.recommended, iCloudAvailable: ask.iCloudAvailable) { holder.choose($0, plan: $1) }
            } else if let error = holder.error {
                ContentUnavailableView("Can't open the library", systemImage: "exclamationmark.triangle", description: Text(error))
            } else {
                VStack(spacing: 14) {
                    ProgressView()
                    Text(holder.progress).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
                .padding()
            }
        }
        .luntaScene(scene)
        .focusedSceneObject(commands)
        .background(SceneCommandsProbe(commands: commands).frame(width: 0, height: 0).accessibilityHidden(true))
        .background(SceneKeyCommands(commands: commands))
        .onReceive(commands.$libraryUndo) { libraryUndo = $0 }
        #if DEBUG
        .overlay(alignment: .topLeading) { SceneCommandsTestProbe(commands: commands) }
        #endif
        .tint(.luntaTeal)
        .preferredColorScheme((AppAppearance(rawValue: appearance) ?? .system).scheme)
        // lunta://safari (the Safari extension's "Open Lunta"), lunta://open?id=…: do what
        // Safari sent (also done whenever the app becomes active)
        // lunta://open?id=… (the Home Screen widget): the library screen opens that paper, in this window
        .onOpenURL { url in
            // lunta://styrman-paired?code=…: Styrman allowed the Agent panel (StyrmanClient.swift)
            if StyrmanClient.shared.handleCallback(url) { return }
            OpenFromOutside.shared.handle(url, scene: scene)
            if let m = holder.model { Task { await m.importShared() } }
        }
        // a Spotlight result, or a paper handed off from the Mac or another iPhone or iPad: opened as
        // the widget's are (PaperActivity.swift). Any library window may take it (nil: a paper's own
        // window can't open another paper).
        .continuesPaperActivities { id in OpenFromOutside.shared.open(id, scene: nil) }
        // a link is this window's to open, rather than a new window's
        .handlesExternalEvents(preferring: ["*"], allowing: ["*"])
    }
}

/// The first-launch question's settings (StorageChoiceView).
struct StorageAsk: Equatable {
    var recommended: LibraryStorage
    var iCloudAvailable: Bool
}

/// Library Storage (where the library lives, moving it), from the library's list or the
/// found-in-iCloud alert.
struct LibraryStorageSheet: View {
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var mover = LibraryMover.shared
    var body: some View {
        NavigationStack {
            LibraryStorageView()
                .navigationTitle("Library Storage")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { mover.clear(); dismiss() }.disabled(mover.working) } }
        }
        .interactiveDismissDisabled(mover.working)
    }
}

@MainActor
final class ModelHolder: ObservableObject {
    /// The app's one holder: the App's, and what Shortcuts' actions wait for the library from (an
    /// action run in the background can start the app without a window, so not through a view).
    static let shared = ModelHolder()
    @Published var model: LibraryModel?
    @Published var error: String?
    @Published var progress = "Opening library…"
    /// No library on this device yet: where should it live? (StorageDecision.swift)
    @Published var asking: StorageAsk?
    /// A new device found the library in iCloud and opened it: say so once.
    @Published var foundInICloud = false
    /// The first launch's devices, once the library is open: "On your other devices".
    @Published var otherDevices: (plan: DevicePlan, storage: LibraryStorage)?
    var showsOtherDevices: Bool {
        get { otherDevices != nil }
        set { if !newValue { otherDevices = nil } }
    }
    @Published var showStorage = false

    init() {
        LibraryMover.shared.reopen = { [weak self] _ in Task { await self?.reopen() } }
        #if DEBUG
        if LibraryModel.uiTesting {
            // UI tests: the first launch's question, if asked for, then the fixture's library
            if ProcessInfo.processInfo.arguments.contains("-uiTestOnboarding") {
                asking = StorageAsk(recommended: .iCloud, iCloudAvailable: true)
            } else {
                Task { await openFixture() }
            }
            return
        }
        #endif
        Task {
            let (decision, iCloud) = await LibraryLocation.startupDecision { line in Task { @MainActor in self.progress = line } }
            switch decision {
            case .ask(let recommended):
                asking = StorageAsk(recommended: recommended, iCloudAvailable: iCloud)
                return   // choose(_:) opens the library
            case .openFoundInICloud:
                LibraryStorage.stored = .iCloud
                foundInICloud = true
            case .open, .lookInICloud, .folderUnavailable:
                break   // (a chosen folder is the Mac's: never stored here)
            }
            await open()
        }
    }

    /// The first-launch answer (for Google Drive, after signing in).
    func choose(_ s: LibraryStorage, plan: DevicePlan) {
        if OtherDevicesView.worthShowing(plan, s) { otherDevices = (plan, s) }
        #if DEBUG
        if LibraryModel.uiTesting { asking = nil; Task { await openFixture() }; return }
        #endif
        LibraryStorage.stored = s
        asking = nil
        Task { await open() }
    }

    /// The library moved (Library Storage): open it in its new place. The old model stays on
    /// screen until the new one is ready.
    func reopen() async {
        DriveLibrarySync.shared.stop()
        let (url, cloud) = await Task.detached { CloudLibrary.resolve() }.value
        if cloud { await CloudLibrary.prepareLogs(url) { _ in } }
        do {
            let lib = try await Task.detached { try LibraryModel.openLibrary(root: url) }.value
            await preloadDrive(lib, root: url, cloud: cloud)
            let m = LibraryModel(lib: lib, root: url, inCloud: cloud)
            model = m
            started(m)
        } catch {
            LibraryMover.shared.failedToReopen(error.readable)
        }
    }

    /// A library in Google Drive (synced on demand): which files are in Drive and not here, before
    /// the first listing, so no paper looks as if it had lost its PDF or reading view.
    private func preloadDrive(_ lib: Library, root: URL, cloud: Bool) async {
        guard !cloud, LibraryStorage.stored == .googleDrive else { return }
        DriveLibrarySync.shared.preloaded = await Task.detached { DriveLibrarySync.preload(lib, root: root) }.value
    }

    /// What runs once a library is open.
    private func started(_ model: LibraryModel) {
        // (first: a library in Google Drive fetches files on demand from now on)
        if LibraryStorage.stored == .googleDrive { DriveLibrarySync.shared.start(model) }
        // the citation card in a reader: add the cited paper (or say it's already there); the add is
        // the library's, going on when the card or the reader is closed
        ExternalLinks.onLunta = { url, web in
            Task { @MainActor [weak web] in
                let r = await model.paperForCitation(url)
                web?.citationDone(r.label, for: url)
            }
        }
        Task { await model.importShared() }
        // the share sheet or Safari's extension left something while the app runs: add it now
        InboxArrivals.listen { [weak model] in Task { await model?.importShared() } }
        WatchCenter.shared.start(model)
        model.freshenReadingViews()
    }

    #if DEBUG
    /// UI tests: the fixture's library, made afresh (UITestFixture.swift).
    private func openFixture() async {
        guard let root = LibraryModel.testLibrary else { return }
        progress = "Making the test library…"
        do {
            let url = try await Task.detached { try UITestFixture.build(into: root) }.value
            let lib = try await Task.detached { try LibraryModel.openLibrary(root: url) }.value
            let m = LibraryModel(lib: lib, root: url, inCloud: false)
            UITestFixture.installSlowAdd()
            model = m
            started(m)
        } catch {
            self.error = "UI test fixture: \(error.readable)"
        }
    }
    #endif

    private func open() async {
        do {
            let t0 = Date()
            NSLog("Lunta: resolving iCloud container")
            let (url, cloud) = await Task.detached { CloudLibrary.resolve() }.value
            NSLog("Lunta: library at %@ (iCloud: %d) after %.1fs", url.path, cloud ? 1 : 0, Date().timeIntervalSince(t0))
            if cloud {
                await CloudLibrary.prepareLogs(url) { text in Task { @MainActor in self.progress = text } }
                NSLog("Lunta: change logs ready after %.1fs", Date().timeIntervalSince(t0))
            }
            progress = "Opening library…"
            do {
                let m = try await Task.detached { try LibraryModel.openLibrary(root: url) }.value
                await preloadDrive(m, root: url, cloud: cloud)
                NSLog("Lunta: core opened after %.1fs", Date().timeIntervalSince(t0))
                model = LibraryModel(lib: m, root: url, inCloud: cloud)
                NSLog("Lunta: ready after %.1fs, %d papers", Date().timeIntervalSince(t0), model?.counts.all ?? -1)
                if let model { started(model) }
                if ProcessInfo.processInfo.arguments.contains("-testDownload"), let model {
                    // diagnostics: fetch a few reading views from iCloud and report how long it took
                    for p in model.papers.filter(\.hasEpub).prefix(4) {
                        let t = Date()
                        let before = model.needsDownload(p.id, .epub)
                        let url = await model.ensureLocal(p.id, .epub)
                        print("download test: needed=\(before) ok=\(url != nil) \(String(format: "%.1f", Date().timeIntervalSince(t)))s \(p.meta.title.prefix(40))")
                    }
                    print("download test: done"); fflush(stdout)
                }
                if ProcessInfo.processInfo.arguments.contains("-testVoice") {
                    var t = Date()
                    let ok = await PhoneVoice.shared.prepare()
                    print("voice test: prepared=\(ok) \(String(format: "%.1f", Date().timeIntervalSince(t)))s"); fflush(stdout)
                    for text in ["Methods", "CSF lactate was higher in RRMS patients compared to controls. A negative correlation was found between CSF lactate and the progression index, and higher lactate levels were associated with greater disability over the follow-up period."] {
                        t = Date()
                        let u = await PhoneVoice.shared.clip(text, kind: "text")
                        let size = (try? FileManager.default.attributesOfItem(atPath: u?.path ?? "")[.size] as? Int) ?? 0
                        print("voice test: clip ok=\(u != nil) \(size / 48000)s audio in \(String(format: "%.2f", Date().timeIntervalSince(t)))s"); fflush(stdout)
                    }
                }
            } catch {
                NSLog("Lunta: open failed: %@", error.readable)
                self.error = error.readable
            }
        }
    }
}

extension LibraryModel {
    /// Adds what was shared to Lunta from other apps (PDFs and links waiting in the share inbox).
    /// Also does what was sent from Safari (SafariInbox: save, PDF, "Use this page's full text").
    func importShared() async {
        // (asked again while busy: looked at again when done, so nothing that arrived meanwhile waits)
        guard !importingShared else { importSharedAgain = true; return }
        importingShared = true
        defer { importingShared = false }
        repeat {
            importSharedAgain = false
            await importSharedOnce()
        } while importSharedAgain
    }

    private func importSharedOnce() async {
        let safari = await importSafari()
        if safari.show { errorMessage = safari.lines.joined(separator: "\n\n") }
        let items = ShareInbox.pending()
        guard !items.isEmpty else { return }
        var pdfs: [(URL, ShareInbox.Item)] = []
        for item in items {
            switch item.kind {
            case .pdf(let u): pdfs.append((u, item))
            case .link(let s):
                // in the list as soon as its details are known (`add`); the next link meanwhile
                ShareInbox.remove(item)
                Task { await add(s) }
            }
        }
        if !pdfs.isEmpty {
            // copy out of the inbox first: adding may take a while and the inbox file is removed after
            let tmp = FileManager.default.temporaryDirectory
            var urls: [URL] = []
            for (u, item) in pdfs {
                let name = u.lastPathComponent.split(separator: "-", maxSplits: 2).last.map(String.init) ?? u.lastPathComponent
                let dest = tmp.appendingPathComponent(name)
                try? FileManager.default.removeItem(at: dest)
                if (try? FileManager.default.copyItem(at: u, to: dest)) != nil { urls.append(dest) }
                ShareInbox.remove(item)
            }
            _ = await addPDFs(urls)
        }
    }
}

/// The Darwin notification the share and Safari extensions post when they leave something for
/// the app (`ShareInbox.arrived`). Heard while the app runs; a suspended app looks when it
/// becomes active, as before.
enum InboxArrivals {
    @MainActor private static var handler: (() -> Void)?
    @MainActor private static var listening = false

    @MainActor static func listen(_ h: @escaping () -> Void) {
        handler = h
        guard !listening else { return }
        listening = true
        CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), nil, { _, _, _, _, _ in
            DispatchQueue.main.async { MainActor.assumeIsolated { InboxArrivals.handler?() } }
        }, ShareInbox.arrived as CFString, nil, .deliverImmediately)
    }
}
