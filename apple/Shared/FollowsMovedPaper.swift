import SwiftUI

/// A paper's reader or page that follows the paper when, just added, it turns out to be in the
/// library already under another id (`LibraryModel.currentID`, `luntaPaperMoved`): the one added
/// is gone, and this shows the paper it is, where that one's reading left off.
struct FollowsMovedPaper<Content: View>: View {
    @EnvironmentObject var model: LibraryModel
    let id: String
    @ViewBuilder let content: (String) -> Content

    var body: some View {
        let now = model.currentID(id)
        content(now).id(now)
    }
}

extension View {
    /// A selection of papers that follows a paper just added into the one it turned out to be
    /// (`luntaPaperMoved`).
    func followsMovedPapers(_ selection: Binding<Set<String>>) -> some View {
        onReceive(NotificationCenter.default.publisher(for: .luntaPaperMoved)) { n in
            guard let from = n.object as? String, let to = n.userInfo?["to"] as? String, selection.wrappedValue.contains(from) else { return }
            selection.wrappedValue.remove(from)
            selection.wrappedValue.insert(to)
        }
    }

    /// One selected paper that follows a paper just added into the one it turned out to be.
    func followsMovedPaper(_ selection: Binding<String?>) -> some View {
        onReceive(NotificationCenter.default.publisher(for: .luntaPaperMoved)) { n in
            guard let from = n.object as? String, let to = n.userInfo?["to"] as? String, selection.wrappedValue == from else { return }
            selection.wrappedValue = to
        }
    }
}
