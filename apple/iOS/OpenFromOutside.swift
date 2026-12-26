import Foundation
import SwiftUI

/// A paper asked for from outside the app: `lunta://open?id=<paper id>`, which is what tapping the
/// Home Screen widget sends, or a Spotlight result, a Handoff or Shortcuts' Open Paper (`open`).
/// The ask can arrive before there is a library to honour it in — a tap on the widget may be what
/// launched the app — so it is kept here until the library screen is up, and the screen is handed
/// it the moment it subscribes.
@MainActor
final class OpenFromOutside: ObservableObject {
    static let shared = OpenFromOutside()

    /// The paper to open; cleared by whoever opens it.
    @Published var paperID: String?
    /// The window the link came to (iPad: there can be several): that one opens it.
    private(set) var scene: UUID?

    /// Handles a `lunta://` link the app was opened with. True when it was one of ours.
    @discardableResult
    func handle(_ url: URL, scene: UUID? = nil) -> Bool {
        guard url.scheme == "lunta", url.host == "open",
              let id = URLComponents(url: url, resolvingAgainstBaseURL: false)?
                  .queryItems?.first(where: { $0.name == "id" })?.value, !id.isEmpty
        else { return false }
        open(id, scene: scene)
        return true
    }

    /// Asks for a paper by its id: a Spotlight result, Handoff from another device, Shortcuts'
    /// Open Paper (PaperActivity.swift, LuntaIntents.swift). `scene` nil: any library window.
    func open(_ id: String, scene: UUID?) {
        self.scene = scene
        paperID = id
    }

    /// Takes the ask, once the paper is in the library. A library still opening or syncing may not
    /// have it yet, so it waits a little rather than dropping the tap on the floor.
    func take(_ id: String, _ model: LibraryModel, here: UUID? = nil, _ open: @escaping (String) -> Void) {
        guard paperID == id, SceneRouter.shared.isFor(scene, here: here) else { return }
        paperID = nil
        if model.paper(id) != nil { open(id); return }
        Task { @MainActor in
            for _ in 0..<40 where model.paper(id) == nil { try? await Task.sleep(for: .milliseconds(250)) }
            if model.paper(id) != nil { open(id) }
        }
    }
}
