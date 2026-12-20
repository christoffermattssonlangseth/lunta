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
