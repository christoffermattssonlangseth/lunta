import SwiftUI
import UIKit
import Combine
import LuntaCore

// The iPad's menu bar (iPadOS 26; on earlier versions the list of shortcuts shown while ⌘ is held)
// and the keyboard: Add Paper, Import, Find, Undo, Copy Citation, the pages, the Paper menu. Each
// command acts in the window it is given in (several can be open), on the part of it being worked
// in: the reader, or the library's list. They used to be buttons hidden in the views, one shortcut
// each and none in a menu, and ⌘F chose between the paper and the library by the paper selected,
// so with New for You or Discover showing (the reader gone, its paper still selected) ⌘F did nothing.

/// A window's commands: what its library and its reader can do, and which of them is being worked in.
/// One per window (LuntaWindow), given to the menu bar as the window's focused object.
@MainActor
final class SceneCommands: ObservableObject {
    enum Part: String { case library, reader }

    /// Where the user last worked in this window: the reader (the detail column, a paper window) or
    /// the library (its list, sidebar and bars). Set by where a touch, click or Pencil stroke lands
    /// and by where something that can be undone was last done.
    @Published private(set) var lastPart: Part = .library
    /// The reader on screen in this window (none: the library's placeholder, New for You, Discover).
    @Published private(set) var reader: ReaderActions?
    /// The library's list in this window (none in a paper window).
    @Published var library: LibraryActions?
    /// The papers selected in the list.
    @Published var selection: [String] = []
    /// The window's own undo manager, where the library's edits register (LibraryUndo.swift): what
    /// ⌘Z, the three-finger swipe and a shake reach when no reader has the keyboard.
    @Published private(set) var libraryUndo: UndoManager?
    @Published private(set) var undoState = UndoState()
    /// A touch, click or Pencil stroke in the reader (the paper is being read: ReaderView marks it read).
    let readerTouched = PassthroughSubject<Void, Never>()

    weak var model: LibraryModel? {
        didSet {
            guard model !== oldValue else { return }
            // the Paper menu's titles (Mark as Read or Unread, Star or Unstar) follow the library
            modelChanges = model?.objectWillChange.debounce(for: .milliseconds(300), scheduler: RunLoop.main)
                .sink { [weak self] _ in self?.objectWillChange.send() }
        }
    }
    private var modelChanges: AnyCancellable?
    private weak var window: UIWindow?
    /// The view holding the reader's column (iPad library: the detail column), for where a touch lands.
    private weak var readerRegion: UIView?
    private var lastClick: (flags: UIKeyModifierFlags, at: Date) = ([], .distantPast)
    #if DEBUG
    /// UI tests: the last command done, numbered (SceneCommandsTestProbe).
    @Published var lastCommand = "none"
    private var traced = 0
    #endif

    /// (UI tests: a command or key reached the window)
    func trace(_ s: String) {
        #if DEBUG
        traced += 1
        lastCommand = "\(s)#\(traced)"
        #endif
    }
    private var textEditing = false
    private var observers: [NSObjectProtocol] = []

    struct UndoState: Equatable {
        var canUndo = false, canRedo = false
        var undoTitle = "Undo", redoTitle = "Redo"
    }

    init() {
        Self.routeReaderUndo()
        Self.windowsAnswerUndo()
        let center = NotificationCenter.default
        for name in [Notification.Name.NSUndoManagerDidCloseUndoGroup, .NSUndoManagerDidUndoChange, .NSUndoManagerDidRedoChange] {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] n in
                let closed = n.name == .NSUndoManagerDidCloseUndoGroup
                let manager = n.object as? UndoManager
                MainActor.assumeIsolated { self?.undoChanged(manager, registered: closed) }
            })
        }
        // a text field or view being typed in: ⌘Z undoes its typing
        for (begin, end) in [(UITextField.textDidBeginEditingNotification, UITextField.textDidEndEditingNotification),
                             (UITextView.textDidBeginEditingNotification, UITextView.textDidEndEditingNotification)] {
            observers.append(center.addObserver(forName: begin, object: nil, queue: .main) { [weak self] n in
                let w = (n.object as? UIView)?.window
                MainActor.assumeIsolated { self?.editingText(true, in: w) }
            })
            observers.append(center.addObserver(forName: end, object: nil, queue: .main) { [weak self] n in
                let w = (n.object as? UIView)?.window
                MainActor.assumeIsolated { self?.editingText(false, in: w) }
            })
        }
    }

    deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    // MARK: the part being worked in

    /// The part commands go to: the reader in a window without a library; the library while no
    /// reader is on screen.
    var part: Part {
        if library == nil { return .reader }
        if reader == nil { return .library }
        return lastPart
    }

    private func setPart(_ p: Part) {
        guard p != lastPart else { return }
        lastPart = p
        refreshUndo()
    }

    /// The window, once the window's content is in it: touches are followed there (PartTracker).
    func attach(_ w: UIWindow) {
        guard w !== window else { return }
        window = w
        Self.live.add(self)
        libraryUndo = w.undoManager
        if !(w.gestureRecognizers ?? []).contains(where: { $0 is PartTracker }) {
            w.addGestureRecognizer(PartTracker())
        }
        refreshUndo()
    }

    /// The reader's column (iPad library): a touch in it is in the reader.
    func setReaderRegion(_ v: UIView) { readerRegion = v }

    fileprivate static func commands(for w: UIWindow) -> SceneCommands? { live.allObjects.first { $0.window === w } }

    /// A reader's page answers ⌘Z, a shake and the three-finger swipe with the library's history
    /// while the library is the part being worked in (ReaderUndoRouting): the page keeps the keys
    /// after a click in the list, and what was just done there is what Undo should take back.
    private static func routeReaderUndo() {
        guard ReaderUndoRouting.route == nil else { return }
        ReaderUndoRouting.route = { v, reader in
            guard let w = v.window, let c = commands(for: w), c.part == .library, c.reader?.undo === reader,
                  let library = c.libraryUndo else { return reader }
            return library
        }
        ReaderUndoRouting.perform = { v, redo in
            guard let w = v.window, let c = commands(for: w) else { return false }
            c.trace(redo ? "pageRedo" : "pageUndo")
            if redo { c.redo() } else { c.undo() }
            return true
        }
    }

    /// ⌘Z and ⇧⌘Z (the system's Undo and Redo, which the Edit menu, the keyboard and the three-finger
    /// swipe's buttons send up from whatever has the keys) end at the window when nothing before it
    /// answers: a field undoes its own typing, the reader's page and PDF their history; after a click
    /// in the list nothing has the keys, and Undo did nothing. The window answers with the history
    /// of the part being worked in. (Added, not swapped: UIWindow has no undo: of its own.)
    private static func windowsAnswerUndo() {
        for (name, redo) in [("undo:", false), ("redo:", true)] {
            let selector = NSSelectorFromString(name)
            guard !UIWindow.instancesRespond(to: selector) else { continue }
            let answer: @convention(block) (UIWindow, Any?) -> Void = { w, _ in
                MainActor.assumeIsolated {
                    guard let c = commands(for: w) else { return }
                    c.trace(redo ? "windowRedo" : "windowUndo")
                    if redo { c.redo() } else { c.undo() }
                }
            }
            class_addMethod(UIWindow.self, selector, imp_implementationWithBlock(answer), "v@:@")
        }
    }

    /// The window in front's (its key window's): where a menu or key command acts.
    static var key: SceneCommands? {
        let all = live.allObjects.filter { $0.window != nil }
        return all.first { $0.window?.isKeyWindow == true }
            ?? all.first { $0.window?.windowScene?.activationState == .foregroundActive }
            ?? all.first
    }
    fileprivate static let live = NSHashTable<SceneCommands>.weakObjects()

    /// A touch, click or Pencil stroke began on `view` (PartTracker).
    fileprivate func touched(_ view: UIView?, at point: CGPoint, flags: UIKeyModifierFlags) {
        lastClick = (flags, Date())
        guard let view, let window else { return }
        // over the window (a sheet, a popover, an alert): neither part
        if Self.presented(view) { return }
        if inReader(view, point: point, window: window) {
            setPart(.reader)
            readerTouched.send()
        } else {
            setPart(.library)
        }
    }

    /// The history Undo takes from in the part being worked in (not a field's).
    var partUndo: UndoManager? { part == .reader ? reader?.undo : libraryUndo }

    private func inReader(_ view: UIView, point: CGPoint, window: UIWindow) -> Bool {
        guard library != nil else { return true }
        guard let region = readerRegion, region.window === window else { return false }
        // the column's own view (its view controller's), so the list lying over the reader in a
        // narrow window isn't counted as the reader
        let column = Self.controllerView(of: region)
        if let column, column !== window.rootViewController?.view { return view.isDescendant(of: column) }
        return region.convert(region.bounds, to: window).contains(point)
    }

    private static func controllerView(of v: UIView) -> UIView? {
        var r: UIResponder? = v
        while let x = r {
            if let vc = x as? UIViewController { return vc.view }
            r = x.next
        }
        return nil
    }

    private static func presented(_ v: UIView) -> Bool {
        var r: UIResponder? = v
        while let x = r {
            if let vc = x as? UIViewController { return vc.presentingViewController != nil }
            r = x.next
        }
        return false
    }

    /// The last click held ⌘ or ⇧ (a moment ago): it picked papers for an action rather than one to read.
    var clickExtendsSelection: Bool {
        Date().timeIntervalSince(lastClick.at) < 1.5 && !lastClick.flags.isDisjoint(with: [.command, .shift])
    }

    // MARK: the reader

    /// The reader on screen in this window (it came on screen, or what it can do changed).
    func readerShown(_ r: ReaderActions) {
        reader = r
        refreshUndo()
    }

    /// A reader went off screen (one that came after it may be on screen already).
    func readerGone(_ id: UUID) {
        guard reader?.id == id else { return }
        reader = nil
        refreshUndo()
    }

    // MARK: Undo and Redo

    /// What Undo and Redo go to: the field being typed in, or the part being worked in.
    private func undoTarget() -> UndoManager? {
        if textEditing, let r = FirstResponder.current(), r is UITextField || r is UITextView { return r.undoManager }
        return partUndo
    }

    func undo() {
        guard let m = undoTarget(), m.canUndo else {
            #if DEBUG
            lastCommand += "-nothing"
            #endif
            return
        }
        m.undo()
    }

    func redo() {
        guard let m = undoTarget(), m.canRedo else { return }
        m.redo()
    }

    private func undoChanged(_ m: UndoManager?, registered: Bool) {
        // something done that can be undone: the part it was done in is the one being worked in
        // (typing registers with the window's manager too: not the library's edit)
        if registered, let m {
            if m === reader?.undo { setPart(.reader) } else if m === libraryUndo, !textEditing { setPart(.library) }
        }
        refreshUndo()
    }

    private func editingText(_ on: Bool, in w: UIWindow?) {
        guard w == nil || w === window, on != textEditing else { return }
        textEditing = on
        refreshUndo()
    }

    private func refreshUndo() {
        var s = UndoState()
        if textEditing {
            // (its typing: what there is to undo isn't known here; the field's own manager decides)
            s.canUndo = true; s.canRedo = true
        } else if let m = part == .reader ? reader?.undo : libraryUndo {
            s.canUndo = m.canUndo; s.canRedo = m.canRedo
            if s.canUndo { s.undoTitle = m.undoMenuItemTitle }
            if s.canRedo { s.redoTitle = m.redoMenuItemTitle }
        }
        if s != undoState { undoState = s }
    }

    // MARK: papers

    /// The papers the Paper menu acts on: the reader's, or those selected in the list.
    var papers: [String] {
        if part == .reader, let r = reader { return [r.paperID] }
        if !selection.isEmpty { return selection }
        return reader.map { [$0.paperID] } ?? []
    }

    /// Where an edit from the menu registers its Undo: the reader's or the library's history.
    var editUndo: UndoManager? { part == .reader ? reader?.undo : libraryUndo }
}

/// What a reader on screen can do from the menu bar (ReaderView).
struct ReaderActions {
    let id: UUID
    let paperID: String
    let undo: UndoManager?
    var canFind = false
    var findShown = false
    var canGoToPage = false
    var pdf = false
    var canSwitch = false
    var find: () -> Void = {}
    var findNext: () -> Void = {}
    var findPrevious: () -> Void = {}
    var goToPage: () -> Void = {}
    var turnPage: (Int) -> Void = { _ in }
    var switchView: () -> Void = {}
    var highlights: () -> Void = {}
    var organize: () -> Void = {}
    var editDetails: () -> Void = {}
    var share: () -> Void = {}
}

/// What a window's library can do from the menu bar (iPadLibrary).
struct LibraryActions {
    var search: () -> Void
    var add: () -> Void
    var ask: () -> Void
    /// Read Full Screen or Show Library (nil: a narrow window, one column already).
    var toggleFullScreen: (() -> Void)?
    var fullScreen = false
    /// Select (the list's checkmarks, for touch), and whether it is on.
    var toggleSelecting: () -> Void
    var selecting = false
    var open: (String) -> Void
    var organize: ([String]) -> Void
    var editDetails: (String) -> Void
    var share: ([String]) -> Void
    var delete: ([String]) -> Void
}

private struct SceneCommandsKey: EnvironmentKey { static let defaultValue: SceneCommands? = nil }
extension EnvironmentValues {
    /// The window's commands (SceneCommands).
    var sceneCommands: SceneCommands? {
        get { self[SceneCommandsKey.self] }
        set { self[SceneCommandsKey.self] = newValue }
    }
}

private struct MarksReadOnTouchKey: EnvironmentKey { static let defaultValue = false }
extension EnvironmentValues {
    /// A reader marks its paper read only once it is touched, clicked or written on (the iPad's
    /// library, where clicking a paper or moving down the list with the arrow keys opens it); false: at once.
    var readerMarksReadOnTouch: Bool {
        get { self[MarksReadOnTouchKey.self] }
        set { self[MarksReadOnTouchKey.self] = newValue }
    }
}

/// The first responder, found as UIKit's own `sendAction(to: nil)` does.
enum FirstResponder {
    private static weak var found: UIResponder?
    @MainActor static func current() -> UIResponder? {
        found = nil
        UIApplication.shared.sendAction(#selector(UIResponder.luntaFindFirstResponder), to: nil, from: nil, for: nil)
        return found
    }
    fileprivate static func set(_ r: UIResponder) { found = r }
}

extension UIResponder {
    @objc fileprivate func luntaFindFirstResponder() { FirstResponder.set(self) }
}

/// What had the keys before Find, Go to Page or a sheet over the reader took them, given back when it
/// closes: the PDF, the page with a selection, the Pencil's canvas. Not forced on the page when
/// nothing had them: with WebKit's view holding the keys, ⌘F and ⌘Z reached none of Lunta's commands.
/// Fields are left to UIKit, which gives a field back its keys after a sheet itself (and Find's own
/// field may have them already when this asks).
@MainActor final class KeysReturn {
    private weak var responder: UIResponder?

    /// (A moment later: asked within SwiftUI's update, UIKit's answer rebuilds the menu bar inside it.)
    func remember() {
        DispatchQueue.main.async { [self] in
            let r = FirstResponder.current()
            responder = r is UITextField || r is UITextView ? nil : r
        }
    }

    /// (Once what closed has let go of the keys.)
    func giveBack() {
        guard let r = responder else { return }
        responder = nil
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(300))
            guard (r as? UIView)?.window != nil, FirstResponder.current() == nil else { return }
            r.becomeFirstResponder()
        }
    }
}

/// Follows where touches, clicks and Pencil strokes begin in a window, for the part being worked in.
/// It never recognizes anything, so every touch goes on to the views as before.
private final class PartTracker: UIGestureRecognizer, UIGestureRecognizerDelegate {
    init() {
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
        delegate = self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        if let w = view as? UIWindow, let t = touches.first {
            let flags = event.modifierFlags
            let point = t.location(in: w)
            let hit = t.view
            MainActor.assumeIsolated { SceneCommands.commands(for: w)?.touched(hit, at: point, flags: flags) }
        }
        state = .failed
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

/// Puts the window's commands on the window, and says where its reader's column is (`reader`).
struct SceneCommandsProbe: UIViewRepresentable {
    let commands: SceneCommands
    var reader = false
    func makeUIView(context: Context) -> Probe { Probe(commands: commands, reader: reader) }
    func updateUIView(_ v: Probe, context: Context) {}

    final class Probe: UIView {
        let commands: SceneCommands
        let reader: Bool
        init(commands: SceneCommands, reader: Bool) {
            self.commands = commands; self.reader = reader
            super.init(frame: .zero)
            isUserInteractionEnabled = false
        }
        required init?(coder: NSCoder) { fatalError() }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard let window else { return }
            if reader { commands.setReaderRegion(self) } else { commands.attach(window) }
        }
    }
}

extension View {
    /// iPad library: this is the reader's column (a touch in it is in the reader).
    func readerRegion(_ commands: SceneCommands?) -> some View {
        background {
            if let commands { SceneCommandsProbe(commands: commands, reader: true).accessibilityHidden(true) }
        }
    }
}

#if DEBUG
/// UI tests (`-sceneProbe`): the part being worked in, what ⌘Z would undo, how many papers are
/// selected, read and starred in the list, and the reader's paper:
/// "part:<reader|library>:<undo title|none>:sel<n>:read<n>:starred<n>:reader=<title's start|none>".
struct SceneCommandsTestProbe: View {
    @ObservedObject var commands: SceneCommands
    /// What has the keys (looked at twice a second, outside SwiftUI's updates: asking UIKit from
    /// inside one rebuilds the menu bar within it, which SwiftUI stops on)
    @State private var responder = "none"
    var body: some View {
        if ProcessInfo.processInfo.arguments.contains("-sceneProbe") {
            let papers = commands.model?.papers ?? []
            let reading = commands.reader.flatMap { commands.model?.paper($0.paperID)?.meta.title.prefix(16) } ?? "none"
            let text = "part:\(commands.part.rawValue):\(commands.undoState.canUndo ? commands.undoState.undoTitle : "none"):sel\(commands.selection.count)"
                + ":read\(papers.filter(\.read).count):starred\(papers.filter(\.starred).count):cmd\(commands.lastCommand)"
                + ":fr\(responder):reader=\(reading)"
            Text(text).font(.system(size: 9)).foregroundStyle(.clear)
                .accessibilityIdentifier("scene.probe").accessibilityLabel(text)
                .allowsHitTesting(false)
                .task {
                    while !Task.isCancelled {
                        try? await Task.sleep(for: .milliseconds(500))
                        let r = FirstResponder.current().map { String(describing: type(of: $0)) } ?? "none"
                        if r != responder { responder = r }
                    }
                }
        }
    }
}
#endif

// MARK: - The commands

/// Lunta's commands for the menu bar (iPadOS 26) and the keyboard. Each one acts on the part of the
/// window being worked in, and does nothing where it has nothing to act on.
enum LuntaCommand: String, CaseIterable {
    case addPaper, importLibrary, importFolder, newWindow, openInNewWindow
    case undo, redo
    case copyCitation, copyCite, copyBibTeX
    case find, findNext, findPrevious, searchLibrary
    case fullScreen, switchView, ask, select
    case nextPage, previousPage, goToPage
    case read, markRead, star, mustRead, keepFromAI, organize, editDetails, share, highlights, delete

    var shortcut: KeyboardShortcut? {
        switch self {
        case .addPaper: KeyboardShortcut("n", modifiers: .command)
        case .importLibrary: KeyboardShortcut("i", modifiers: [.command, .shift])
        case .newWindow: KeyboardShortcut("n", modifiers: [.command, .option])
        case .undo: KeyboardShortcut("z", modifiers: .command)
        case .redo: KeyboardShortcut("z", modifiers: [.command, .shift])
        case .copyCitation: KeyboardShortcut("c", modifiers: [.command, .shift])
        case .copyCite: KeyboardShortcut("c", modifiers: [.command, .shift, .option])
        // ⌘F finds in the paper on screen, or searches the library when none is (New for You,
        // Discover, nothing picked); ⌥⌘F searches the library either way
        case .find: KeyboardShortcut("f", modifiers: .command)
        case .findNext: KeyboardShortcut("g", modifiers: .command)
        case .findPrevious: KeyboardShortcut("g", modifiers: [.command, .shift])
        case .searchLibrary: KeyboardShortcut("f", modifiers: [.command, .option])
        case .fullScreen: KeyboardShortcut("f", modifiers: [.command, .control])
        case .switchView: KeyboardShortcut("r", modifiers: [.command, .option])
        case .ask: KeyboardShortcut("j", modifiers: .command)
        case .nextPage: KeyboardShortcut(.downArrow, modifiers: [.command, .option])
        case .previousPage: KeyboardShortcut(.upArrow, modifiers: [.command, .option])
        case .goToPage: KeyboardShortcut("g", modifiers: [.command, .option])
        case .read: KeyboardShortcut("o", modifiers: .command)
        case .markRead: KeyboardShortcut("u", modifiers: [.command, .shift])
        case .star: KeyboardShortcut("l", modifiers: [.command, .shift])
        case .mustRead: KeyboardShortcut("m", modifiers: [.command, .shift])
        case .organize: KeyboardShortcut("t", modifiers: [.command, .shift])
        case .editDetails: KeyboardShortcut("e", modifiers: .command)
        case .highlights: KeyboardShortcut("4", modifiers: [.command, .option])   // (as Preview's Highlights and Notes)
        case .importFolder, .openInNewWindow, .copyBibTeX, .select, .share, .delete, .keepFromAI: nil
        }
    }
}

extension SceneCommands {
    /// The command's title, for what this window has now ("Undo Mark as Read", "Unstar").
    func title(_ c: LuntaCommand) -> String {
        let ps = papers.compactMap { model?.paper($0) }
        func all(_ k: KeyPath<Paper, Bool>) -> Bool { !ps.isEmpty && ps.allSatisfy { $0[keyPath: k] } }
        switch c {
        case .addPaper: return "Add Paper…"
        case .importLibrary: return "Import Library…"
        case .importFolder: return "Import Folder of PDFs…"
        case .newWindow: return "New Window"
        case .openInNewWindow: return "Open in New Window"
        case .undo: return undoState.canUndo ? undoState.undoTitle : "Undo"
        case .redo: return undoState.canRedo ? undoState.redoTitle : "Redo"
        case .copyCitation: return papers.count > 1 ? "Copy Citations" : "Copy Citation"
        case .copyCite: return "Copy \\cite"
        case .copyBibTeX: return "Copy BibTeX"
        case .find: return reader?.canFind == true ? "Find in Paper…" : "Find…"
        case .findNext: return "Find Next"
        case .findPrevious: return "Find Previous"
        case .searchLibrary: return "Search Library…"
        case .fullScreen: return library?.fullScreen == true ? "Show Library" : "Read Full Screen"
        case .switchView: return reader?.pdf == true ? "Show Reading View" : "Show PDF"
        case .ask: return "Ask…"
        case .select: return library?.selecting == true ? "Done Selecting" : "Select Papers"
        case .nextPage: return "Next Page"
        case .previousPage: return "Previous Page"
        case .goToPage: return "Go to Page…"
        case .read: return "Read"
        case .markRead: return all(\.read) ? "Mark as Unread" : "Mark as Read"
        case .star: return all(\.starred) ? "Unstar" : "Star"
        case .mustRead: return all(\.mustRead) ? "Remove from Must Read" : "Add to Must Read"
        case .keepFromAI: return all(\.keepFromAi) ? "Stop Keeping Away from AI" : "Keep Away from AI"
        case .organize: return "Folders & Tags…"
        case .editDetails: return "Edit Details…"
        case .share: return "Share…"
        case .highlights: return "Highlights & Notes"
        case .delete: return papers.count > 1 ? "Delete \(papers.count) Papers…" : "Delete Paper…"
        }
    }

    /// Does the command in this window.
    func perform(_ c: LuntaCommand, openWindow: OpenWindowAction? = nil) {
        trace(c.rawValue)
        let r = reader, l = library
        switch c {
        case .addPaper: l?.add()
        case .importLibrary: if l != nil { LibraryImporter.shared.start(.library) }
        case .importFolder: if l != nil { LibraryImporter.shared.start(.pdfFolder) }
        case .newWindow: openWindow?(id: "library")
        case .openInNewWindow: if let id = papers.first, let openWindow { PaperWindow.open(id, openWindow) }
        case .undo: undo()
        case .redo: redo()
        case .copyCitation: if let m = model, !papers.isEmpty { copyText(m.citations(papers, .apa)) }
        case .copyCite: if !papers.isEmpty { model?.copyLatexCite(papers) }
        case .copyBibTeX: if let m = model, !papers.isEmpty { copyText(m.bibtex(papers)) }
        case .find: if let r, r.canFind { r.find() } else { l?.search() }
        case .findNext: if let r, r.findShown { r.findNext() }
        case .findPrevious: if let r, r.findShown { r.findPrevious() }
        case .searchLibrary: l?.search()
        case .fullScreen: if r != nil { l?.toggleFullScreen?() }
        case .switchView: if let r, r.canSwitch { r.switchView() }
        case .ask: l?.ask()
        case .select: l?.toggleSelecting()
        case .nextPage: if let r, r.canGoToPage { r.turnPage(1) }
        case .previousPage: if let r, r.canGoToPage { r.turnPage(-1) }
        case .goToPage: if let r, r.canGoToPage { r.goToPage() }
        case .read: if part == .library, papers.count == 1 { l?.open(papers[0]) }
        case .markRead: edit { m, ids, ps, u in m.setRead(ids, !ps.allSatisfy(\.read), undo: u) }
        case .star: edit { m, ids, ps, u in m.setStarred(ids, !ps.allSatisfy(\.starred), undo: u) }
        case .mustRead: edit { m, ids, ps, u in m.setMustRead(ids, !ps.allSatisfy(\.mustRead), undo: u) }
        case .keepFromAI: edit { m, ids, ps, u in m.setKeepFromAI(ids, !ps.allSatisfy(\.keepFromAi), undo: u) }
        case .organize:
            guard !papers.isEmpty else { return }
            if part == .reader { r?.organize() } else { l?.organize(papers) }
        case .editDetails:
            guard papers.count == 1 else { return }
            if part == .reader { r?.editDetails() } else { l?.editDetails(papers[0]) }
        case .share:
            guard !papers.isEmpty else { return }
            if part == .reader { r?.share() } else { l?.share(papers) }
        case .highlights: r?.highlights()
        // (the list's papers only: a paper being read is deleted from its Paper Info)
        case .delete: if part == .library, !papers.isEmpty { l?.delete(papers) }
        }
    }

    /// An edit of the papers the Paper menu acts on, undone where it was made.
    private func edit(_ f: (LibraryModel, [String], [Paper], UndoManager?) -> Void) {
        guard let m = model else { return }
        let ps = papers.compactMap { m.paper($0) }
        guard !ps.isEmpty else { return }
        f(m, ps.map(\.id), ps, editUndo)
    }
}

// MARK: - The menu bar

/// The commands in the iPad's menu bar (and the list shown while ⌘ is held). Each acts in the
/// window in front, looked up as it is chosen (SceneCommands.key), so a menu the system built a
/// while ago still reaches the right window and part; the titles follow the window in front when
/// the system asks for the menu again (`@FocusedObject`).
struct LuntaIOSCommands: Commands {
    @FocusedObject private var focused: SceneCommands?
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var multiple

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            item(.addPaper); item(.importLibrary); item(.importFolder)
            if PaperWindow.available(multiple) {
                Divider()
                item(.newWindow); item(.openInNewWindow)
            }
        }
        // Undo and Redo go to the part being worked in (the reader's history, or the library's),
        // or to the field being typed in
        CommandGroup(replacing: .undoRedo) { item(.undo); item(.redo) }
        CommandGroup(after: .pasteboard) {
            Divider()
            item(.copyCitation); item(.copyCite); item(.copyBibTeX)
        }
        CommandGroup(after: .textEditing) {
            Divider()
            item(.find); item(.findNext); item(.findPrevious); item(.searchLibrary)
        }
        CommandGroup(before: .toolbar) {
            item(.fullScreen); item(.switchView); item(.ask); item(.select)
            Divider()
        }
        CommandMenu("Go") { item(.nextPage); item(.previousPage); item(.goToPage) }
        CommandMenu("Paper") {
            item(.read)
            Divider()
            item(.markRead); item(.star); item(.mustRead); item(.keepFromAI)
            Divider()
            item(.organize); item(.editDetails); item(.share); item(.highlights)
            Divider()
            item(.delete, role: .destructive)
        }
    }

    private func item(_ c: LuntaCommand, role: ButtonRole? = nil) -> some View {
        Button(focused?.title(c) ?? SceneCommands.placeholderTitle(c), role: role) {
            if let s = SceneCommands.key ?? focused { s.perform(c, openWindow: openWindow) }
            else if c == .undo { _ = FirstResponder.current()?.undoManager?.undo() }
            else if c == .redo { _ = FirstResponder.current()?.undoManager?.redo() }
        }
        .keyboardShortcut(c.shortcut)
    }
}

extension SceneCommands {
    /// A command's title before any window has given its own.
    static func placeholderTitle(_ c: LuntaCommand) -> String { SceneCommands().title(c) }
}

/// The same commands' keys, in the window itself. The menu bar shows the commands and does them
/// when chosen, but its shortcuts weren't what took the keys in the iPadOS 26 simulator (a key
/// went past them to the window); these do, in whichever window has the keyboard. Not seen; a key
/// does one command, not two.
struct SceneKeyCommands: View {
    let commands: SceneCommands
    @Environment(\.openWindow) private var openWindow
    var body: some View {
        ZStack {
            // (not ⌘Z and ⇧⌘Z: those are the system's Undo and Redo, sent up from what has the keys
            // to the window (SceneCommands.windowsAnswerUndo). A second ⌘Z here left the key doing
            // nothing.)
            ForEach(LuntaCommand.allCases.filter { $0.shortcut != nil && $0 != .undo && $0 != .redo }, id: \.self) { c in
                // (no title: the menu bar names them; a title put a second, unseen "Read Full Screen"
                // and the rest in what VoiceOver and the UI tests find)
                Button("") { commands.perform(c, openWindow: openWindow) }
                    .keyboardShortcut(c.shortcut)
            }
        }
        .opacity(0).allowsHitTesting(false).accessibilityHidden(true)
        .accessibilityIdentifier("uitest.ignore")   // (UI checks: not on screen)
    }
}
