import SwiftUI
import UIKit

/// Lunta's windows on the iPad: the library (one or more, each with its own selection and reader)
/// and papers opened in a window of their own (Open in New Window). The iPhone has one.
///
/// Much of the app asks for things through one shared object or a notification (open this paper,
/// show the outline sheet, import a library): with several windows, each would have done it. They
/// are the window's that is in front when they are asked for (its key window): `SceneRouter.key`.
@MainActor
final class SceneRouter {
    static let shared = SceneRouter()

    /// The window being worked in (the scene of the key window); nil until one has come up.
    private(set) var key: UUID?
    private var windows: [(window: Weak, scene: UUID)] = []
    private var owners: [String: (item: AnyHashable, scene: UUID?)] = [:]
    private var observer: NSObjectProtocol?

    private final class Weak { weak var window: UIWindow?; init(_ w: UIWindow) { window = w } }

    private init() {
        observer = NotificationCenter.default.addObserver(forName: UIWindow.didBecomeKeyNotification, object: nil, queue: .main) { n in
            let w = n.object as? UIWindow
            MainActor.assumeIsolated {
                if let w, let s = SceneRouter.shared.scene(of: w) { SceneRouter.shared.key = s }
            }
        }
    }

    /// This scene's window (SceneWindowProbe, as it comes on screen).
    func register(_ window: UIWindow, as scene: UUID) {
        windows.removeAll { $0.window.window == nil || $0.window.window === window }
        windows.append((Weak(window), scene))
        if window.isKeyWindow || key == nil { key = scene }
    }

    private func scene(of w: UIWindow) -> UUID? { windows.first { $0.window.window === w }?.scene }

    #if DEBUG
    /// UI tests: this window compact width, as a narrow window in Split View is, or as it was (⌃⌥⌘C).
    func toggleCompact(_ scene: UUID?) {
        guard let w = windows.first(where: { $0.scene == scene })?.window.window ?? windows.last?.window.window else { return }
        if w.traitOverrides.contains(UITraitHorizontalSizeClass.self) {
            w.traitOverrides.remove(UITraitHorizontalSizeClass.self)
        } else {
            w.traitOverrides.horizontalSizeClass = .compact
        }
    }
    #endif

    /// Whether something asked for in `scene` (or for any window: nil) is this window's to do.
    func isFor(_ asked: UUID?, here: UUID?) -> Bool { asked == nil || here == nil || asked == here }

    /// Shared state that presents something (a sheet, an alert, a file picker), shown by every
    /// library window: true in the one window it belongs to, the one in front when it appeared
    /// (`item` identifies it; nil: nothing shown). The first window to look decides, for all of them.
    func owns(_ name: String, item: AnyHashable?, here: UUID?) -> Bool {
        guard let item else { owners[name] = nil; return false }
        if owners[name]?.item != item { owners[name] = (item, key) }
        return isFor(owners[name]?.scene, here: here)
    }
}

private struct SceneKey: EnvironmentKey { static let defaultValue: UUID? = nil }
extension EnvironmentValues {
    /// The window (scene) a view is in: SceneRouter.
    var luntaScene: UUID? {
        get { self[SceneKey.self] }
        set { self[SceneKey.self] = newValue }
    }
}

extension View {
    /// The root of a window: its scene id for the views in it, and its window for SceneRouter.
    func luntaScene(_ id: UUID) -> some View {
        environment(\.luntaScene, id).background(SceneWindowProbe(scene: id).frame(width: 0, height: 0).accessibilityHidden(true))
    }
}

/// Tells SceneRouter which window a scene is in, once it is in one.
private struct SceneWindowProbe: UIViewRepresentable {
    let scene: UUID
    func makeUIView(context: Context) -> Probe { Probe(scene: scene) }
    func updateUIView(_ v: Probe, context: Context) {}

    final class Probe: UIView {
        let scene: UUID
        init(scene: UUID) { self.scene = scene; super.init(frame: .zero); isUserInteractionEnabled = false }
        required init?(coder: NSCoder) { fatalError() }
        override func didMoveToWindow() {
            super.didMoveToWindow()
            if let window { SceneRouter.shared.register(window, as: scene) }
        }
    }
}

extension Binding {
    /// A presentation driven by shared state (`OutlineUI.shared.request`, say), shown only in the
    /// window it was asked for in (SceneRouter.owns); `id` tells one request from the next.
    @MainActor func inScene<T>(_ name: String, _ here: UUID?, id: @escaping (T) -> AnyHashable) -> Binding<T?> where Value == T? {
        Binding<T?>(get: {
            let v = wrappedValue
            return SceneRouter.shared.owns(name, item: v.map(id), here: here) ? v : nil
        }, set: { wrappedValue = $0 })
    }
}

extension Binding where Value == Bool {
    /// As `inScene(_:_:id:)`, for a sheet or alert shown while this is true.
    @MainActor func inScene(_ name: String, _ here: UUID?) -> Binding<Bool> {
        Binding<Bool>(get: { SceneRouter.shared.owns(name, item: wrappedValue ? true : nil, here: here) },
                      set: { wrappedValue = $0 })
    }
}

extension LibraryModel {
    /// The library's error alert (`errorMessage`), in the window that was in front when it came.
    @MainActor func errorShown(in scene: UUID?) -> Binding<Bool> {
        Binding(get: { SceneRouter.shared.owns("errorMessage", item: self.errorMessage, here: scene) },
                set: { if !$0 { self.errorMessage = nil } })
    }
}

/// Open this paper in the reader (luntaReadPaper): in the window it was asked from.
enum ReadPaper {
    @MainActor static func post(_ id: String) {
        NotificationCenter.default.post(name: .luntaReadPaper, object: id, userInfo: SceneRouter.shared.key.map { ["scene": $0] })
    }

    /// The paper of a luntaReadPaper meant for this window (`here`), if it is one.
    @MainActor static func paper(_ n: Notification, here: UUID?) -> String? {
        guard let id = n.object as? String, SceneRouter.shared.isFor(n.userInfo?["scene"] as? UUID, here: here) else { return nil }
        return id
    }
}

/// A paper in a window of its own (iPad: Open in New Window). The value is what iPadOS keeps to
/// bring the window back after a restart.
struct PaperWindow: Codable, Hashable {
    var id: String
    static let group = "paper"

    /// Papers can have windows of their own here (iPad; `supportsMultipleWindows` from the environment).
    static func available(_ multiple: Bool) -> Bool { multiple && UIDevice.current.userInterfaceIdiom == .pad }

    /// Opens the paper in a new window (or brings forward the one it has).
    static func open(_ id: String, _ openWindow: OpenWindowAction) { openWindow(id: group, value: PaperWindow(id: id)) }
}

/// Open in New Window, where there can be more than one (iPad).
struct OpenInNewWindowButton: View {
    let id: String
    /// In a menu: a divider after it (none when it isn't there).
    var divider = false
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var multiple
    var body: some View {
        if PaperWindow.available(multiple) {
            Button("Open in New Window", systemImage: "macwindow.badge.plus") { PaperWindow.open(id, openWindow) }
            if divider { Divider() }
        }
    }
}

/// What a paper window shows: the paper's reader. A cited paper opened from it (References › In
/// library, a PDF's citation card) goes on top, Back returns to the paper.
struct PaperWindowScreen: View {
    @EnvironmentObject var model: LibraryModel
    let paperID: String
    @Environment(\.luntaScene) private var scene
    @State private var path: [ReadTarget] = []

    var body: some View {
        NavigationStack(path: $path) {
            Group {
                if model.paper(paperID) != nil {
                    FollowsMovedPaper(id: paperID) { ReaderView(paperID: $0) }
                } else {
                    ContentUnavailableView("Not in Your Library", systemImage: "doc.questionmark",
                                           description: Text("This paper has been deleted from your library. Close the window, or open another paper in the library."))
                }
            }
            .navigationDestination(for: ReadTarget.self) { t in FollowsMovedPaper(id: t.id) { ReaderView(paperID: $0) } }
        }
        .onReceive(NotificationCenter.default.publisher(for: .luntaReadPaper)) { n in
            guard let id = ReadPaper.paper(n, here: scene), model.paper(id) != nil else { return }
            openOnTop(id)
        }
        // a PDF dropped here is added to the library and opened on top; a paper dragged from
        // another window, opened on top
        .modifier(LibraryDropTarget(onPapers: { ids in if let id = ids.first { openOnTop(id) } }, onOpen: openOnTop))
        .safeAreaInset(edge: .bottom) {
            if let s = model.status {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(s).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                }
                .padding(.horizontal).padding(.vertical, 8)
                .frame(maxWidth: .infinity)
                .background(.bar)
            }
        }
        .alert("Lunta", isPresented: model.errorShown(in: scene)) {
            Button("OK") { model.errorMessage = nil }
        } message: { Text(model.errorMessage ?? "") }
    }

    private func openOnTop(_ id: String) {
        // the paper itself, or the one on top: nothing to open
        guard model.paper(id) != nil, (path.last?.id ?? paperID) != id else { return }
        path.append(ReadTarget(id: id))
    }
}
