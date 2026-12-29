import Foundation

/// Keeps one PDF from stopping the app at every launch. macOS's PDF code can trap on a page
/// (`PDFSelection.selectionsByLine()` on some data tables, issue #5): that ends the app, and can't be
/// caught. Reading views are made by themselves soon after launch, so the same paper would stop
/// the app again each time.
///
/// Before a reading view is made, the paper's id is written down here (in a file on this device,
/// not synced; written at once), and taken off when making it ends, made or not. An id still there
/// at the next launch means the app stopped while making it:
/// - the app may have stopped for another reason (iOS ending it in the background, Force Quit,
///   another crash), and the automatic pass makes six at once, so each id left becomes a `suspect`:
///   the automatic pass makes suspects one at a time, before the others.
/// - a suspect being made alone when the app stops again is the cause. It is marked (`stopped`),
///   and its reading view isn't made by itself again; the user can still try by hand.
/// Quitting the app takes the ids off (`quitting`), so a quit while reading views are being made
/// isn't taken for a crash.
final class ConversionGuard: @unchecked Sendable {
    static let shared = ConversionGuard(file: ConversionGuard.defaultFile)

    struct State: Codable, Equatable {
        var inFlight: [String] = []
        var suspects: [String] = []
        var stopped: [String] = []
    }

    private let file: URL
    private let lock = NSLock()
    private var state: State

    /// Reads what was written down last time and settles what was left being made (see above).
    init(file: URL) {
        self.file = file
        var s = (try? Data(contentsOf: file)).flatMap { try? JSONDecoder().decode(State.self, from: $0) } ?? State()
        let left = s.inFlight
        if left.count == 1, s.suspects.contains(left[0]) {
            // a suspect, made alone, stopped the app again: that paper is the cause
            s.stopped = Self.adding(left, to: s.stopped)
            s.suspects.removeAll { left.contains($0) }
        } else if !left.isEmpty {
            // the app stopped while these were being made, but it may have been something else
            // (iOS ending it in the background, Force Quit, another crash): each is tried once
            // more, alone, before it is marked
            s.suspects = Self.adding(left.filter { !s.stopped.contains($0) }, to: s.suspects)
        }
        s.inFlight = []
        state = s
        if !left.isEmpty {
            NSLog("Lunta: the app stopped while making reading views of %@", left.joined(separator: ", "))
            save()
        }
    }

    /// Application Support/Lunta/converting.json (the app's container: on this device only).
    static var defaultFile: URL {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Lunta", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("converting.json")
    }

    /// A reading view of `id` is being made.
    func begin(_ id: String) {
        change { $0.inFlight.append(id) }
    }

    /// Making it ended (made or not, without the app stopping): it is no longer a suspect, nor
    /// marked as having stopped the app.
    func end(_ id: String) {
        change { s in
            if let i = s.inFlight.firstIndex(of: id) { s.inFlight.remove(at: i) }
            if !s.inFlight.contains(id) {
                s.suspects.removeAll { $0 == id }
                s.stopped.removeAll { $0 == id }
            }
        }
    }

    /// The app is quitting: what was being made didn't stop it.
    func quitting() {
        change { $0.inFlight = [] }
    }

    /// Said where a paper's missing reading view is shown, when making it stopped the app.
    static let stoppedNote = "Making this paper’s reading view stopped Lunta: Apple’s PDF code fails on one of its pages. It isn’t made by itself any more. You can still try by hand, but Lunta may stop again."

    /// Making this paper's reading view stopped the app: not made by itself again.
    func stoppedApp(_ id: String) -> Bool { lock.withLock { state.stopped.contains(id) } }

    /// Being made when the app stopped, with others: made one at a time.
    var suspects: Set<String> { lock.withLock { Set(state.suspects) } }

    var current: State { lock.withLock { state } }

    private func change(_ f: (inout State) -> Void) {
        lock.withLock {
            let before = state
            f(&state)
            if state != before { saveLocked() }
        }
    }

    private func save() { lock.withLock { saveLocked() } }

    /// Written straight to the file (not UserDefaults, which may not reach the disk before a crash).
    private func saveLocked() {
        guard let data = try? JSONEncoder().encode(state) else { return }
        try? data.write(to: file, options: .atomic)
    }

    private static func adding(_ ids: [String], to list: [String]) -> [String] {
        list + ids.filter { !list.contains($0) }
    }
}
