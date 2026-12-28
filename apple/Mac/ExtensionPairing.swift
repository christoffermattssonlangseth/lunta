import AppKit
import CryptoKit
import SwiftUI

/// Pairing the browser extension with this app, so that only the extension reaches the library on
/// 127.0.0.1:47480 (ExtensionServer). The same protocol as Lunta for Windows and Linux
/// (desktop/src-tauri/src/pairing.rs) and the extension's extension/pairing.js:
///
/// - The user starts it: **Pair with Lunta** in the extension (POST /pair/begin: this app comes to
///   the front with a 6-digit code) or **Pair Browser Extension…** in Settings. A code lasts 10 minutes.
/// - The extension sends the code typed (POST /pair {code, browser}) and gets a key (64 hex digits,
///   random), which it sends with every request (X-Lunta-Key). Only the key's SHA-256 is kept here,
///   compared in constant time. 5 wrong codes and the code is gone.
/// - A request with another extension's Origin than the one that paired is refused (Safari's id
///   changes between launches: only its scheme is kept).
/// - After 5 wrong codes the extension can't have another code shown until the user asks for one
///   here (Pair Browser Extension…, Show a New Code): a program guessing codes gets 5 tries, not a million.
/// - Unpair (Settings, or the extension's pairing page) forgets the key.
@MainActor
final class ExtensionPairing: ObservableObject {
    static let shared = ExtensionPairing()

    struct Paired: Codable, Identifiable, Equatable {
        var id: String
        /// "Chrome", "Firefox", "Safari"…, as the extension says
        var browser: String
        /// the extension's Origin when it paired, or "" if it sent none
        var origin: String
        /// SHA-256 of the key, hex
        var keyHash: String
        var added: Date
    }

    struct Shown: Equatable {
        var code: String
        var browser: String
        var expires: Date
        var tries = 0
    }

    enum PairError: Error, Equatable {
        case noCode, wrong(left: Int), tooMany
        /// too many wrong codes before: only the app's own button shows a new one
        case locked
        var message: String {
            switch self {
            case .noCode: return "Lunta isn’t showing a code. Click Show Code in Lunta, then type the code it shows."
            case .wrong(let left): return "That isn’t the code Lunta shows. Check it and try again (\(left) \(left == 1 ? "try" : "tries") left)."
            case .tooMany, .locked: return "Too many wrong codes. In Lunta, open Settings › Browser Extension and click Pair Browser Extension… for a new code."
            }
        }
    }

    static let lifetime: TimeInterval = 10 * 60
    static let maxTries = 5
    private static let key = "extensionPairings"

    @Published private(set) var paired: [Paired]
    /// The code being shown (nil: none, or it ran out)
    @Published private(set) var shown: Shown?
    /// Said in the code window once the extension has paired ("Paired with Chrome.")
    @Published private(set) var lastPaired: String?
    /// set by too many wrong codes, cleared by the user's own Pair Browser Extension… / Show a New Code
    private(set) var locked = false
    private let store: UserDefaults
    private var window: NSWindow?

    init(store: UserDefaults = .standard) {
        self.store = store
        paired = (store.data(forKey: Self.key)).flatMap { try? JSONDecoder().decode([Paired].self, from: $0) } ?? []
    }

    private func save() {
        store.set(try? JSONEncoder().encode(paired), forKey: Self.key)
    }

    /// Shows a code (the one already shown, if it hasn't run out). `byUser`: this app's own button
    /// (always); else the extension's request, refused after too many wrong codes.
    @discardableResult
    func begin(browser: String = "", byUser: Bool = true, now: Date = Date()) -> Shown? {
        if byUser { locked = false } else if locked { return nil }
        if shown == nil || shown!.expires <= now {
            shown = Shown(code: String(format: "%06d", Int.random(in: 0..<1_000_000)), browser: "", expires: now.addingTimeInterval(Self.lifetime))
        }
        let name = Self.clean(browser)
        if !name.isEmpty { shown?.browser = name }
        lastPaired = nil
        return shown!
    }

    func cancel() { shown = nil }

    /// The code typed in the extension: the new key.
    func finish(code typed: String, browser: String, origin: String, now: Date = Date()) -> Result<(key: String, paired: Paired), PairError> {
        guard var s = shown, s.expires > now else { shown = nil; return .failure(.noCode) }
        let digits = typed.filter(\.isASCII).filter(\.isNumber)
        guard Self.same(Data(digits.utf8), Data(s.code.utf8)) else {
            s.tries += 1
            if s.tries >= Self.maxTries { shown = nil; locked = true; return .failure(.tooMany) }
            shown = s
            return .failure(.wrong(left: Self.maxTries - s.tries))
        }
        shown = nil
        var bytes = [UInt8](repeating: 0, count: 32)
        var rng = SystemRandomNumberGenerator()
        for i in bytes.indices { bytes[i] = rng.next() }
        let key = bytes.map { String(format: "%02x", $0) }.joined()
        let name = Self.clean(browser)
        let p = Paired(id: String(UUID().uuidString.replacingOccurrences(of: "-", with: "").prefix(12)).lowercased(),
                       browser: name.isEmpty ? "Browser" : name,
                       origin: Self.isExtensionOrigin(origin) ? origin : "",
                       keyHash: Self.digest(key), added: now)
        paired.append(p)
        save()
        lastPaired = p.browser
        return .success((key, p))
    }

    /// The pairing a request's key belongs to, if its Origin may use it.
    func check(key: String, origin: String) -> Paired? {
        guard !key.isEmpty else { return nil }
        let h = Data(Self.digest(key).utf8)
        var found: Paired?
        // every entry is compared, so the time taken doesn't say which one matched
        for p in paired where Self.same(h, Data(p.keyHash.utf8)) && found == nil { found = p }
        guard let found, Self.originAllowed(paired: found.origin, sent: origin) else { return nil }
        return found
    }

    func unpair(_ id: String) {
        paired.removeAll { $0.id == id }
        save()
    }

    /// What an extension from before pairing (1.4.3) shows: its own button comes with the update.
    static let notPaired = "Lunta now pairs with the browser extension once. Update the Lunta extension (or reload it), then click Pair with Lunta."

    /// Whether the request may be answered: (status, error) if not. /pair… needs no key (it is how
    /// the key is got); everything else needs the paired extension's.
    func gate(method: String, path: String, headers: [String: String], port: UInt16) -> (Int, [String: Any])? {
        let origin = headers["origin"] ?? ""
        // web pages (http(s), "null") are refused outright, and so is another Host than this computer
        if (!origin.isEmpty && !ExtensionPairing.isExtensionOrigin(origin)) || !ExtensionPairing.hostAllowed(headers["host"], port: port) {
            return (403, ["error": "only the Lunta browser extension may use this endpoint"])
        }
        if method == "OPTIONS" { return (200, [:]) }
        if path == "/pair" || path.hasPrefix("/pair/") { return nil }
        if check(key: headers["x-lunta-key"] ?? "", origin: origin) == nil {
            return (401, ["error": Self.notPaired, "pair": true])
        }
        return nil
    }

    // MARK: - Checks (pure)

    nonisolated static func isExtensionOrigin(_ o: String) -> Bool {
        ["chrome-extension://", "moz-extension://", "safari-web-extension://"].contains { o.hasPrefix($0) && o.count > $0.count }
    }

    /// No Origin is fine (the key is what counts); otherwise an extension's, the one that paired
    /// (Safari: the same scheme, its id changes between launches).
    nonisolated static func originAllowed(paired: String, sent: String) -> Bool {
        if sent.isEmpty { return true }
        guard isExtensionOrigin(sent) else { return false }
        if paired.isEmpty { return true }
        if sent.hasPrefix("safari-web-extension://") { return paired.hasPrefix("safari-web-extension://") }
        return sent == paired
    }

    /// Host must be this computer as the extension calls it (not a web page's name pointed here).
    nonisolated static func hostAllowed(_ host: String?, port: UInt16) -> Bool {
        guard let h = host?.trimmingCharacters(in: .whitespaces), !h.isEmpty else { return false }
        var name = h, p: String?
        if let i = h.lastIndex(of: ":") { name = String(h[..<i]); p = String(h[h.index(after: i)...]) }
        return (name == "127.0.0.1" || name.lowercased() == "localhost") && (p == nil || p == String(port))
    }

    nonisolated static func digest(_ key: String) -> String {
        SHA256.hash(data: Data(key.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// Constant-time comparison (a different length is simply not the same).
    nonisolated static func same(_ a: Data, _ b: Data) -> Bool {
        guard a.count == b.count else { return false }
        var d: UInt8 = 0
        for (x, y) in zip(a, b) { d |= x ^ y }
        return d == 0
    }

    private static func clean(_ s: String) -> String {
        String(s.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) }.prefix(40)).trimmingCharacters(in: .whitespaces)
    }

    // MARK: - The code window

    /// Brings Lunta to the front with the code (asked by the extension, or Pair Browser Extension…).
    @discardableResult
    func showCodeWindow(browser: String = "", byUser: Bool = true) -> Shown? {
        let shown = begin(browser: browser, byUser: byUser)
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 380, height: 260), styleMask: [.titled, .closable], backing: .buffered, defer: false)
            w.title = "Pair Browser Extension"
            w.isReleasedWhenClosed = false
            w.contentView = NSHostingView(rootView: PairCodeView().environmentObject(self).tint(.luntaTeal))
            w.center()
            window = w
        }
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        return shown
    }
}

/// The code to type in the extension, while it lasts; "Paired with Chrome." once it has.
struct PairCodeView: View {
    @EnvironmentObject var pairing: ExtensionPairing

    var body: some View {
        VStack(spacing: 14) {
            if let done = pairing.lastPaired {
                Image(systemName: "checkmark.circle.fill").font(.system(size: 40)).foregroundStyle(.green)
                Text("Paired with \(done).").font(.headline)
                Text("The Lunta extension in \(done) can save papers and cite in Google Docs again. Unpair it in Settings › Browser Extension.")
                    .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
            } else if let s = pairing.shown {
                Text(s.browser.isEmpty ? "Type this code in the Lunta extension:" : "Type this code in the Lunta extension in \(s.browser):")
                    .font(.headline).multilineTextAlignment(.center)
                Text(String(s.code.prefix(3)) + " " + String(s.code.suffix(3)))
                    .font(.system(size: 40, weight: .semibold, design: .monospaced))
                    .textSelection(.enabled)
                TimelineView(.periodic(from: .now, by: 1)) { ctx in
                    let left = max(0, Int(s.expires.timeIntervalSince(ctx.date)))
                    Text(left > 0 ? "The code works for \(left / 60):\(String(format: "%02d", left % 60)) more. Only pair a browser you opened the pairing page in yourself."
                                  : "The code has run out.")
                        .font(.caption).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
                Text("No pairing page open? In the extension’s panel on an article page, click Pair with Lunta.")
                    .font(.caption).foregroundStyle(.secondary).multilineTextAlignment(.center)
            } else {
                Text("No code is shown.").font(.headline)
                Text("The code was used, ran out, or was typed wrong too many times.").font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                Button("Show a New Code") { pairing.begin() }
            }
        }
        .padding(24)
        .frame(width: 380)
    }
}

/// Settings › Browser Extension: the paired browsers, with Unpair, and Pair Browser Extension…
struct ExtensionPairingSetting: View {
    @ObservedObject private var pairing = ExtensionPairing.shared
    static let explanation = "The Lunta extension in Chrome, Edge, Firefox or Safari saves papers and cites in Google Docs through Lunta on this Mac. Each browser pairs once with a code Lunta shows, so other programs and web pages can’t reach your library."

    var body: some View {
        LabeledContent("Browser Extension") {
            VStack(alignment: .leading, spacing: 4) {
                if pairing.paired.isEmpty {
                    Text("No browser paired").foregroundStyle(.secondary)
                }
                ForEach(pairing.paired) { p in
                    HStack {
                        Text(p.browser)
                        Text("since \(p.added.formatted(date: .abbreviated, time: .omitted))").foregroundStyle(.secondary)
                        Spacer()
                        Button("Unpair") { pairing.unpair(p.id) }
                    }
                }
                Button("Pair Browser Extension…") { pairing.showCodeWindow() }
            }
        }
    }
}
