import Foundation
import SwiftUI
import CoreSpotlight

// A paper asked for by the system rather than from inside the app: a Spotlight result tapped
// (SpotlightIndex.swift), or Handoff from the reader on another device. Both arrive as an
// NSUserActivity; this reads the paper's id out of either and hands it to the app's usual way of
// opening a paper from outside (iOS/OpenFromOutside.swift on the iPhone and iPad, PaperRequests
// below on the Mac).

enum PaperActivity {
    /// Reading a paper: what the reader advertises for Handoff. Listed in NSUserActivityTypes (project.yml).
    static let reading = "com.cmlangseth.margins.reading"
    /// The paper's id in the activity's userInfo.
    static let idKey = "id"
    /// The Mac's library window takes the activity (its scene handles "library", LuntaApp.swift);
    /// without it SwiftUI may open a new, empty reader window for it.
    static let target = "library"

    /// Fills in the reader's activity. Only for Handoff: Spotlight has its own index of the
    /// library (and only of titles, authors, journals and years), so the activity is kept out of
    /// search and public indexing, and carries nothing but the paper's id and title. Where you
    /// were in it is not sent: the reader opens at the newest place read on any device anyway
    /// (ReadingPosition.swift), which the reader here saves as it goes.
    static func describe(_ a: NSUserActivity, paperID: String, title: String) {
        a.title = title.isEmpty ? "Reading in Lunta" : title
        a.userInfo = [idKey: paperID]
        a.requiredUserInfoKeys = [idKey]
        a.targetContentIdentifier = target
        a.isEligibleForHandoff = true
        a.isEligibleForSearch = false
        a.isEligibleForPublicIndexing = false
        #if os(iOS)
        a.isEligibleForPrediction = false
        #endif
    }

    /// The paper a continued activity is about: Handoff's id, or the Spotlight item's identifier
    /// (which is the paper's id).
    static func paperID(_ a: NSUserActivity) -> String? {
        let id: String?
        if a.activityType == CSSearchableItemActionType {
            id = a.userInfo?[CSSearchableItemActivityIdentifier] as? String
        } else {
            id = a.userInfo?[idKey] as? String
        }
        guard let id, !id.isEmpty else { return nil }
        return id
    }
}

extension View {
    /// Opens the paper of a Spotlight result or a Handoff from another device.
    func continuesPaperActivities(_ open: @escaping (String) -> Void) -> some View {
        self
            .onContinueUserActivity(CSSearchableItemActionType) { a in if let id = PaperActivity.paperID(a) { open(id) } }
            .onContinueUserActivity(PaperActivity.reading) { a in if let id = PaperActivity.paperID(a) { open(id) } }
    }

    /// The reader's Handoff activity, advertised while its window is the one in front. Not for a
    /// paper kept away from AI (`keptFromAI`): its title stays off Handoff and the system's
    /// suggestions.
    func advertisesReading(_ paperID: String, title: String, keptFromAI: Bool = false) -> some View {
        userActivity(PaperActivity.reading, isActive: !keptFromAI) { a in PaperActivity.describe(a, paperID: paperID, title: title) }
    }
}

#if os(macOS)
/// A paper to open, asked for from outside (Spotlight, Handoff, Shortcuts' Open Paper) on the Mac.
/// The ask can come before the library is open (it may be what launched Lunta), so it is kept
/// until the library window is up; the window opens it as it subscribes (LibraryWindow).
@MainActor
final class PaperRequests: ObservableObject {
    static let shared = PaperRequests()
    /// The paper to open; cleared by the library window that opens it.
    @Published var paperID: String?

    func ask(_ id: String) { paperID = id }

    /// Takes the ask, once the paper is in the library (a library still opening or syncing may not
    /// have it yet, so it waits a little rather than dropping the ask).
    func take(_ id: String, _ model: LibraryModel, _ open: @escaping (String) -> Void) {
        guard paperID == id else { return }
        paperID = nil
        if model.paper(id) != nil { open(id); return }
        Task { @MainActor in
            for _ in 0..<40 where model.paper(id) == nil { try? await Task.sleep(for: .milliseconds(250)) }
            if model.paper(id) != nil { open(id) }
        }
    }
}
#endif
