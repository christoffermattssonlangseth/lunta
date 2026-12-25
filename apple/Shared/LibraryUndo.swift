import SwiftUI
import LuntaCore

// Undo for the library's edits: marked read or unread, starred, Must Read, tags, folders, details.
// Each edit made where there is an undo history for it registers its inverse there under the name
// the Edit menu shows ("Undo Mark as Read"), and the inverse registers the edit again, for Redo.
//
// Whose history: the library's (iPad and iPhone: the window's own undo manager, so ⌘Z, the
// three-finger swipe and a shake reach it from the list) or, for an edit made in a reader (its ⋯
// menu's Folders & Tags…, Edit Details…), the reader's, so Undo there takes back what was done
// there. `\.libraryUndo` says which; nil (the Mac) registers nothing, as before.
//
// Deleting a paper moves it to Recently Deleted (its PDF, reading view and highlights kept), so
// its Undo puts it back (LibraryModel.delete). Delete Now in Recently Deleted is the one delete
// that can't be undone, and is asked about first (RecentlyDeleted.swift).

private struct LibraryUndoKey: EnvironmentKey { static let defaultValue: UndoManager? = nil }
extension EnvironmentValues {
    /// Where the library's edits made here register their Undo (nil: nowhere).
    var libraryUndo: UndoManager? {
        get { self[LibraryUndoKey.self] }
        set { self[LibraryUndoKey.self] = newValue }
    }
}

extension LibraryModel {
    /// Edits each paper (`apply`) and registers putting back what each had before (`snapshot`, put
    /// back by `restore`); Redo applies the edit again.
    func edit<S>(_ ids: [String], name: String, undo: UndoManager?, snapshot: @escaping (Paper) -> S,
                 apply: @escaping (Library, String) throws -> Void, restore: @escaping (Library, String, S) throws -> Void) {
        let before = ids.compactMap { id in paper(id).map { (id, snapshot($0)) } }
        guard !before.isEmpty else { return }
        for (id, _) in before { try? apply(lib, id) }
        reload()
        registerUndo(undo, name) { m in
            for (id, s) in before { try? restore(m.lib, id, s) }
            m.reload()
            // Redo: the edit again (which registers its own Undo)
            m.registerUndo(undo, name) { m in m.edit(ids, name: name, undo: undo, snapshot: snapshot, apply: apply, restore: restore) }
        }
    }

    /// A yes/no of each paper (starred, a tag, a folder) set to `on`; Undo gives each paper what it had.
    func setFlag(_ ids: [String], _ on: Bool, name: String, undo: UndoManager?,
                 get: @escaping (Paper) -> Bool, set: @escaping (Library, String, Bool) throws -> Void) {
        edit(ids, name: name, undo: undo, snapshot: get, apply: { try set($0, $1, on) },
             restore: { lib, id, was in if was != on { try set(lib, id, was) } })
    }

    /// Read and Must Read go together (marking a paper read takes it off Must Read, putting it on
    /// marks it unread; opening it marks it read and keeps it on): Undo puts back both.
    func editReading(_ ids: [String], name: String, undo: UndoManager?, apply: @escaping (Library, String) throws -> Void) {
        edit(ids, name: name, undo: undo, snapshot: { (read: $0.read, mustRead: $0.mustRead) }, apply: apply) { lib, id, was in
            if was.mustRead {
                try lib.setMustRead(id: id, mustRead: true)   // (unread)
                if was.read { try lib.markOpened(id: id) }      // (read, still on the list)
            } else {
                try lib.setMustRead(id: id, mustRead: false)
                try lib.setRead(id: id, read: was.read)
            }
        }
    }

    /// Registers `inverse` as the Undo of what was just done, named for the Edit menu.
    func registerUndo(_ undo: UndoManager?, _ name: String, _ inverse: @escaping @MainActor (LibraryModel) -> Void) {
        guard let undo else { return }
        undo.registerUndo(withTarget: self) { m in MainActor.assumeIsolated { inverse(m) } }
        undo.setActionName(name)
    }

    /// Several papers or one: "Mark as Read", "Mark 3 Papers as Read".
    static func undoName(_ verb: String, _ count: Int, _ rest: String = "") -> String {
        let what = count == 1 ? "" : " \(count) Papers"
        return rest.isEmpty ? verb + what : verb + what + " " + rest
    }
}
