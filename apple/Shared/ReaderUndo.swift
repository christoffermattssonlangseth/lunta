import SwiftUI

/// Undo and Redo in the reader's bar (iPad) or at the top of its ⋯ menu (iPhone). Highlights, notes,
/// explanations and figure marks register their undo with the window's undo manager, as Pencil
/// strokes on a PDF do (PencilKit's canvas); without these buttons it was reached only by shaking the
/// device or ⌘Z on a keyboard.
@MainActor
final class ReaderUndo: ObservableObject {
    @Published private(set) var canUndo = false
    @Published private(set) var canRedo = false
    @Published private(set) var undoTitle = "Undo"
    @Published private(set) var redoTitle = "Redo"
    private weak var manager: UndoManager?
    private var observers: [NSObjectProtocol] = []

    /// Follows `manager` (the reader's: SwiftUI's environment one). Any undo manager's change
    /// refreshes it, since PencilKit's canvas may register through another in the responder chain.
    /// Not the checkpoint notification: reading canUndo / canRedo posts one itself.
    func watch(_ manager: UndoManager?) {
        self.manager = manager
        if observers.isEmpty {
            for name in [Notification.Name.NSUndoManagerDidCloseUndoGroup, .NSUndoManagerDidUndoChange,
                         .NSUndoManagerDidRedoChange] {
                observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.refresh() }
                })
            }
        }
        refresh()
    }

    /// Forgets what there was to undo: a new paper's reader starts with none (one undo manager
    /// serves the window, so another paper's highlight could otherwise be undone from this one).
    func clear() {
        manager?.removeAllActions()
        refresh()
    }

    func undo() { if manager?.canUndo == true { manager?.undo() }; refresh() }
    func redo() { if manager?.canRedo == true { manager?.redo() }; refresh() }

    private func refresh() {
        let u = manager?.canUndo == true, r = manager?.canRedo == true
        let ut = u ? (manager?.undoMenuItemTitle ?? "Undo") : "Undo"
        let rt = r ? (manager?.redoMenuItemTitle ?? "Redo") : "Redo"
        if u != canUndo { canUndo = u }
        if r != canRedo { canRedo = r }
        if ut != undoTitle { undoTitle = ut }
        if rt != redoTitle { redoTitle = rt }
    }

    deinit { observers.forEach(NotificationCenter.default.removeObserver) }
}

/// iPad: the two buttons in the reader's bar, dimmed when there is nothing to undo or redo.
struct ReaderUndoButtons: View {
    @ObservedObject var undo: ReaderUndo
    var body: some View {
        Button { undo.undo() } label: { Image(systemName: "arrow.uturn.backward") }
            .disabled(!undo.canUndo)
            .accessibilityLabel(undo.undoTitle)
            .help(undo.undoTitle)
        Button { undo.redo() } label: { Image(systemName: "arrow.uturn.forward") }
            .disabled(!undo.canRedo)
            .accessibilityLabel(undo.redoTitle)
            .help(undo.redoTitle)
    }
}

/// iPhone: "Undo Highlight" / "Redo Highlight" at the top of the ⋯ menu, when there is one to do.
struct ReaderUndoMenuItems: View {
    @ObservedObject var undo: ReaderUndo
    var body: some View {
        if undo.canUndo || undo.canRedo {
            if undo.canUndo { Button { undo.undo() } label: { Label(undo.undoTitle, systemImage: "arrow.uturn.backward") } }
            if undo.canRedo { Button { undo.redo() } label: { Label(undo.redoTitle, systemImage: "arrow.uturn.forward") } }
            Divider()
        }
    }
}

#if os(iOS)
/// The undo history the reading view's page answers with when it has the keys (a shake and the
/// three-finger swipe go to the first responder's): the reader's own, unless the library beside it
/// in the window is being worked in (a paper marked read in the list after a tap on the page). The
/// app decides (iOS/SceneCommands.swift); without it, the reader's. Not the PDF's view: PencilKit
/// registers each stroke with the undo manager it finds there, and a stroke made before any touch
/// in the reader went into the library's history.
enum ReaderUndoRouting {
    @MainActor static var route: ((UIView, UndoManager?) -> UndoManager?)?
    @MainActor static func manager(for v: UIView, reader: UndoManager?) -> UndoManager? { route?(v, reader) ?? reader }

    /// ⌘Z or ⇧⌘Z (the system's Undo and Redo) with the page or the PDF holding the keys: the window's
    /// Undo, which picks the history of the part being worked in (iOS/SceneCommands.swift); without
    /// it, the reader's. WebKit's view took ⌘Z for its own editing (the page has none) and did nothing.
    @MainActor static var perform: ((UIView, _ redo: Bool) -> Bool)?
    @MainActor static func undo(_ v: UIView, reader: UndoManager?, redo: Bool) {
        if perform?(v, redo) == true { return }
        if redo { if reader?.canRedo == true { reader?.redo() } } else if reader?.canUndo == true { reader?.undo() }
    }
}
#endif

#if DEBUG && os(iOS)
/// UI tests (`-shakeProbe`): what a shake would reach. A shake goes to the first responder's undo
/// manager (up its responder chain), so this reports that manager's state: "shake:<undo>:<redo>:<first responder>".
/// The simulators here have no Device › Shake, so the test reads this instead.
struct ShakeProbe: ViewModifier {
    /// The reader's undo manager: a shake must reach this one.
    let reader: UndoManager?
    @State private var text = "shake:?"
    func body(content: Content) -> some View {
        if ProcessInfo.processInfo.arguments.contains("-shakeProbe") {
            content.overlay(alignment: .bottomLeading) {
                Text(text).font(.system(size: 9)).foregroundStyle(.clear)
                    .accessibilityIdentifier("reader.shakeProbe").accessibilityLabel(text)
                    .allowsHitTesting(false)
            }
            .onReceive(Timer.publish(every: 0.5, on: .main, in: .common).autoconnect()) { _ in text = ShakeProbe.describe(reader) }
        } else { content }
    }

    @MainActor static func describe(_ reader: UndoManager?) -> String {
        guard let target = ShakeTarget.current() else { return "shake:none" }
        let m = target.undoManager
        return "shake:\(m?.canUndo == true ? "undo" : "none"):\(m?.canRedo == true ? "redo" : "none"):\(type(of: target)):\(m === reader ? "reader" : "other")"
    }
}

/// The first responder, found as UIKit's own `sendAction(to: nil)` does.
enum ShakeTarget {
    private static weak var found: UIResponder?
    @MainActor static func current() -> UIResponder? {
        found = nil
        UIApplication.shared.sendAction(#selector(UIResponder.luntaGrabFirstResponder), to: nil, from: nil, for: nil)
        return found
    }
    static func set(_ r: UIResponder) { found = r }
}

extension UIResponder {
    @objc func luntaGrabFirstResponder() { ShakeTarget.set(self) }
}
#endif
