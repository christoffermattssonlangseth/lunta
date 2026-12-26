import Foundation
import Security
import CryptoKit

/// The Agent panel's connection to Styrman on the owner's Mac (Styrman repo: docs/apps.md): pairing once with PKCE
/// through the Styrman app, the app token in the Keychain, and the `/v1/app/ws` WebSocket (hello, reconnect with
/// backoff, resume by seq). The token can only reach sessions in one folder (~/Lunta Agent), and only Claude and
/// Codex. The JSON is in StyrmanWire.swift; the panel in AgentPanel.swift.
@MainActor
final class StyrmanClient: ObservableObject {
    static let shared = StyrmanClient()

    struct Pairing: Equatable {
        var mac: URL
        var pin: String?
        /// The folder on the Mac, canonical and absolute
        var dir: String
        /// The Mac's name (from hello; until then from its address)
        var host: String
        var displayDir: String { StyrmanLinks.displayDir(dir) }
    }

    enum Connection: Equatable {
        case off, connecting, connected
        case failed(String)
        /// The Mac refused the token (revoked in Styrman's devices, or Styrman reinstalled): pair again.
        case refused
    }

    @Published private(set) var pairing: Pairing?
    @Published private(set) var connection: Connection = .off
    /// The folder's sessions, newest first.
    @Published private(set) var sessions: [AgentSession] = []
    @Published private(set) var transcripts: [String: AgentTranscript] = [:]
    /// A one-line message for the panel (an error, a start waiting for usage).
    @Published var notice: String?
    @Published private(set) var pairingState: PairingState = .idle
    /// Set when a start from here has its session: the panel opens it.
    @Published var startedSession: StartedSession?
    struct StartedSession: Equatable { var echo: String; var session: String }

    enum PairingState: Equatable { case idle, waitingForStyrman, exchanging, failed(String) }

    // UserDefaults keys (the token is in the Keychain only)
    private static let macKey = "styrmanMac", pinKey = "styrmanPin", dirKey = "styrmanDir", hostKey = "styrmanHost"
    private static let verifierKey = "styrmanPairVerifier", pairStartedKey = "styrmanPairStarted"
    /// How long a pairing started here waits for Styrman's answer.
    private static let pairingWindow: TimeInterval = 10 * 60

    private var task: URLSessionWebSocketTask?
    private var urlSession: URLSession?
    private var generation = 0
    private var helloDone = false
    private var outbox: [StyrmanClientMessage] = []
    private var backoff: Double = 1
    private var reconnecting: Task<Void, Never>?
    private var pinging: Task<Void, Never>?
    /// Panels on screen: the connection is kept while there are any.
    private var users = 0
    /// Sessions open in a panel: subscribed again (after their last seq) on every reconnect.
    private var watched: Set<String> = []
    /// A start's echo id → its prompt, until `started` (or `error`) comes back
    private var pendingStarts: [String: String] = [:]

    private init() {
        let d = UserDefaults.standard
        if let mac = d.string(forKey: Self.macKey).flatMap(URL.init(string:)), let dir = d.string(forKey: Self.dirKey),
           StyrmanKeychain.load() != nil {
            pairing = Pairing(mac: mac, pin: d.string(forKey: Self.pinKey), dir: dir,
                              host: d.string(forKey: Self.hostKey) ?? Self.shortHost(mac))
        }
    }

    // MARK: pairing

    /// The `styrman://pair-app` link for a new pairing; the verifier waits (in UserDefaults) for the callback.
    /// `dir`: the Mac's agent folder (absolute on the Mac, `~/Lunta Agent` on iPhone and iPad).
    func pairLink(dir: String) -> URL? {
        let verifier = StyrmanPKCE.verifier()
        let d = UserDefaults.standard
        d.set(verifier, forKey: Self.verifierKey)
        d.set(Date().timeIntervalSince1970, forKey: Self.pairStartedKey)
        pairingState = .waitingForStyrman
        return StyrmanLinks.pairApp(dir: dir, challenge: StyrmanPKCE.challenge(for: verifier))
    }

    func cancelPairing() {
        UserDefaults.standard.removeObject(forKey: Self.verifierKey)
        UserDefaults.standard.removeObject(forKey: Self.pairStartedKey)
        pairingState = .idle
    }

    func pairingFailed(_ message: String) {
        cancelPairing()
        pairingState = .failed(message)
    }

    /// Handles `lunta://styrman-paired?…`: true when the link was one (handled or refused), false for other links.
    @discardableResult
    func handleCallback(_ url: URL) -> Bool {
        guard url.scheme == "lunta", url.host == "styrman-paired" else { return false }
        let d = UserDefaults.standard
        let started = d.double(forKey: Self.pairStartedKey)
        guard let verifier = d.string(forKey: Self.verifierKey),
              Date().timeIntervalSince1970 - started < Self.pairingWindow else {
            // no pairing started here (or long ago): another app can't pair Lunta behind the owner's back
            cancelPairing()
            pairingState = .failed("Lunta wasn't waiting for Styrman. Choose Connect to Your Mac… again.")
            return true
        }
        cancelPairing()   // a code is used once
        guard let cb = StyrmanLinks.parseCallback(url), let pairURL = StyrmanLinks.pairURL(cb.mac) else {
            pairingState = .failed("Styrman's answer couldn't be read. Try again.")
            return true
        }
        pairingState = .exchanging
        Task { await exchange(cb, pairURL: pairURL, verifier: verifier) }
        return true
    }

    private func exchange(_ cb: StyrmanLinks.Callback, pairURL: URL, verifier: String) async {
        var req = URLRequest(url: pairURL, timeoutInterval: 20)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONEncoder().encode(StyrmanPairRequest(code: cb.code, verifier: verifier))
        let pinner = StyrmanPinner(host: cb.mac.host ?? "", pin: cb.pin)
        let session = URLSession(configuration: .ephemeral, delegate: pinner, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        do {
            let (data, response) = try await session.data(for: req)
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            guard status == 200, let r = try? JSONDecoder().decode(StyrmanPairResponse.self, from: data), !r.token.isEmpty else {
                pairingState = .failed(Self.serverMessage(data) ?? "Your Mac refused the pairing (\(status)). Try again.")
                return
            }
            guard StyrmanKeychain.save(r.token) else {
                pairingState = .failed("Lunta couldn't keep the pairing in the Keychain.")
                return
            }
            let dir = r.dir ?? cb.dir ?? "~/Lunta Agent"
            let p = Pairing(mac: cb.mac, pin: cb.pin, dir: dir, host: Self.shortHost(cb.mac))
            store(p)
            pairingState = .idle
            connect()
        } catch {
            pairingState = .failed("Lunta couldn't reach your Mac: \(error.localizedDescription)")
        }
    }

    private func store(_ p: Pairing) {
        let d = UserDefaults.standard
        d.set(p.mac.absoluteString, forKey: Self.macKey)
        d.set(p.pin, forKey: Self.pinKey)
        d.set(p.dir, forKey: Self.dirKey)
        d.set(p.host, forKey: Self.hostKey)
        pairing = p
    }

    /// Disconnect: forgets the token and the Mac. (The Mac keeps listing Lunta under Styrman's devices until it is
    /// revoked there; the token is gone from this device.)
    func unpair() {
        close()
        StyrmanKeychain.delete()
        let d = UserDefaults.standard
        for k in [Self.macKey, Self.pinKey, Self.dirKey, Self.hostKey] { d.removeObject(forKey: k) }
        cancelPairing()
        pairing = nil
        sessions = []
        transcripts = [:]
        watched = []
        pendingStarts = [:]
        notice = nil
        connection = .off
    }

    // MARK: connection

    /// A panel appeared: connect if not connected.
    func appeared() {
        users += 1
        if pairing != nil, connection != .connected, connection != .connecting, connection != .refused { connect() }
        else if connection == .connected { send(.list) }
    }

    /// A panel went away: the connection closes a little after the last one.
    func disappeared() {
        users = max(0, users - 1)
        guard users == 0 else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(45))
            if users == 0 { close() }
        }
    }

    func connect() {
        guard let pairing, let token = StyrmanKeychain.load(), let url = StyrmanLinks.socketURL(pairing.mac) else { return }
        close()
        generation += 1
        let gen = generation
        var req = URLRequest(url: url, timeoutInterval: 20)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let session = URLSession(configuration: .default, delegate: StyrmanPinner(host: pairing.mac.host ?? "", pin: pairing.pin), delegateQueue: nil)
        let t = session.webSocketTask(with: req)
        t.maximumMessageSize = 16 << 20
        urlSession = session
        task = t
        connection = .connecting
        t.resume()
        t.send(.string(StyrmanClientMessage.hello.encoded)) { _ in }
        Task { await receive(t, gen) }
    }

    /// Reconnect now (the panel's Try Again).
    func retry() {
        backoff = 1
        connect()
    }

    private func close() {
        generation += 1
        reconnecting?.cancel(); reconnecting = nil
        pinging?.cancel(); pinging = nil
        task?.cancel(with: .goingAway, reason: nil)
        task = nil
        urlSession?.invalidateAndCancel()
        urlSession = nil
        helloDone = false
        if connection == .connected || connection == .connecting { connection = .off }
    }

    private func receive(_ t: URLSessionWebSocketTask, _ gen: Int) async {
        while gen == generation {
            do {
                let m = try await t.receive()
                guard gen == generation else { return }
                switch m {
                case .string(let s): if let msg = StyrmanServerMessage.decode(s) { handle(msg) }
                case .data(let d): if let msg = StyrmanServerMessage.decode(d) { handle(msg) }
                @unknown default: break
                }
            } catch {
                guard gen == generation else { return }
                lost(t, error)
                return
            }
        }
    }

    private func lost(_ t: URLSessionWebSocketTask, _ error: Error) {
        let status = (t.response as? HTTPURLResponse)?.statusCode
        close()
        if status == 401 || status == 403 {
            connection = .refused
            return
        }
        connection = .failed(Self.describe(error))
        guard users > 0 else { return }
        let wait = backoff
        backoff = min(backoff * 2, 30)
        reconnecting = Task { @MainActor in
            try? await Task.sleep(for: .seconds(wait))
            if !Task.isCancelled, users > 0, pairing != nil { connect() }
        }
    }

    private func keepAlive(_ t: URLSessionWebSocketTask, _ gen: Int) {
        pinging?.cancel()
        pinging = Task { @MainActor in
            while !Task.isCancelled, gen == generation {
                try? await Task.sleep(for: .seconds(25))
                guard !Task.isCancelled, gen == generation else { return }
                t.sendPing { error in
                    guard let error else { return }
                    Task { @MainActor in if gen == self.generation { self.lost(t, error) } }
                }
            }
        }
    }

    private func send(_ m: StyrmanClientMessage) {
        guard helloDone, let task else {
            outbox.append(m)
            if pairing != nil, connection != .connecting, connection != .refused { connect() }
            return
        }
        let gen = generation
        task.send(.string(m.encoded)) { error in
            guard let error else { return }
            Task { @MainActor in if gen == self.generation { self.lost(task, error) } }
        }
    }

    // MARK: messages

    private func handle(_ m: StyrmanServerMessage) {
        switch m {
        case let .hello(api, _, host, dir):
            guard api == StyrmanClientMessage.api else {
                connection = .failed("This Styrman speaks a newer version of its app API (\(api)). Update Lunta.")
                close()
                return
            }
            helloDone = true
            connection = .connected
            backoff = 1
            if var p = pairing {
                if let host, !host.isEmpty { p.host = host }
                if let dir, !dir.isEmpty { p.dir = dir }
                if p != pairing { store(p) }
            }
            if let task { keepAlive(task, generation) }
            send(.list)
            for s in watched { send(.subscribe(session: s, afterSeq: transcripts[s]?.lastSeq)) }
            let queued = outbox
            outbox = []
            for q in queued { send(q) }
        case .sessions(let list):
            sessions = list.sorted { $0.updated > $1.updated }
        case .session(let s):
            if let i = sessions.firstIndex(where: { $0.id == s.id }) { sessions[i] = s } else { sessions.append(s) }
            sessions.sort { $0.updated > $1.updated }
        case .event(let e):
            var t = transcripts[e.session] ?? AgentTranscript()
            if t.apply(e) { transcripts[e.session] = t }
            if case .turnEnd = e.kind { send(.list) }
        case .subscribed:
            break
        case let .started(session, id):
            if let id, let prompt = pendingStarts.removeValue(forKey: id) {
                var t = transcripts.removeValue(forKey: Self.pendingKey(id)) ?? AgentTranscript()
                if t.items.isEmpty { t.addLocalPrompt(prompt) }
                transcripts[session] = t
                startedSession = StartedSession(echo: id, session: session)
            }
            send(.list)
        case let .queued(message, id):
            if let id { pendingStarts[id] = nil; transcripts[Self.pendingKey(id)] = nil }
            notice = message.isEmpty ? "The session starts when your Mac has usage for it." : message
        case let .sent(_, queued, _):
            if queued { notice = "The agent gets it when it finishes what it is doing." }
        case .answered, .stopped:
            break
        case let .error(code, message, id):
            if let id, pendingStarts.removeValue(forKey: id) != nil { transcripts[Self.pendingKey(id)] = nil }
            notice = Self.errorText(code, message)
        case .unknown:
            break
        }
    }

    static func pendingKey(_ echo: String) -> String { "pending:" + echo }

    // MARK: what the panel does

    /// Starts a session in the folder; the echo id, whose transcript is `pendingKey(echo)` until it starts.
    @discardableResult
    func start(_ agent: AgentKind, prompt: String) -> String {
        let echo = UUID().uuidString
        pendingStarts[echo] = prompt
        var t = AgentTranscript()
        t.addLocalPrompt(prompt)
        transcripts[Self.pendingKey(echo)] = t
        notice = nil
        send(.start(agent: agent, prompt: prompt, id: echo))
        return echo
    }

    func send(_ text: String, to session: String) {
        transcripts[session, default: AgentTranscript()].addLocalPrompt(text)
        notice = nil
        send(.send(session: session, text: text, id: nil))
    }

    func answer(_ request: String, in session: String, _ decision: AgentDecision, answers: [String: String]? = nil, note: String? = nil) {
        send(.answer(request: request, decision: decision, note: note, answers: answers, session: session))
    }

    func stop(_ session: String) { send(.stop(session: session)) }

    /// The panel shows this session: its events (after the last one seen), then live.
    func watch(_ session: String) {
        watched.insert(session)
        send(.subscribe(session: session, afterSeq: transcripts[session]?.lastSeq))
    }

    func unwatch(_ session: String) {
        guard watched.remove(session) != nil else { return }
        if helloDone { send(.unsubscribe(session: session)) }
    }

    func refresh() { send(.list) }

    func isRunning(_ session: String) -> Bool {
        transcripts[session]?.running ?? false || sessions.first(where: { $0.id == session })?.isRunning == true
    }

    // MARK: text

    private static func shortHost(_ mac: URL) -> String {
        let host = mac.host ?? "your Mac"
        if host == "127.0.0.1" || host == "localhost" || host == "::1" { return "this Mac" }
        if host.first?.isNumber == true { return host }
        return String(host.split(separator: ".").first ?? Substring(host))
    }

    private static func serverMessage(_ data: Data) -> String? {
        guard let o = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return nil }
        return (o["message"] as? String) ?? (o["error"] as? String)
    }

    private static func describe(_ error: Error) -> String {
        let e = error as NSError
        if e.domain == NSURLErrorDomain {
            switch e.code {
            case NSURLErrorCannotConnectToHost, NSURLErrorCannotFindHost, NSURLErrorTimedOut, NSURLErrorNetworkConnectionLost,
                 NSURLErrorNotConnectedToInternet, NSURLErrorDNSLookupFailed:
                return "Your Mac can't be reached. Is it awake, with Tailscale and Styrman running?"
            case NSURLErrorServerCertificateUntrusted, NSURLErrorSecureConnectionFailed, NSURLErrorCancelled:
                return "Your Mac's certificate didn't match the one Styrman paired with."
            default: break
            }
        }
        return e.localizedDescription
    }

    private static func errorText(_ code: String, _ message: String) -> String {
        switch code {
        case "denied": return message.isEmpty ? "Styrman didn't allow that for Lunta." : message
        case "rate_limited": return "Too many at once. Try again in a minute."
        case "unsupported_api": return "This Lunta is too old for Styrman on your Mac. Update Lunta."
        default: return message.isEmpty ? "Something went wrong on your Mac (\(code))." : message
        }
    }
}

// MARK: TLS

/// When Styrman gave a certificate pin (the SHA-256, hex, of the certificate a TLS listener on the Mac presents,
/// computed as Styrman's own app does: LanPinner in ios/Styrman/Services/DaemonConnection.swift), a server on the
/// paired host presenting exactly that certificate is trusted even though it is self-signed. Anything else gets the
/// system's checks, so a pin never weakens TLS. Plain http over Tailscale (WireGuard-encrypted) has no certificate.
final class StyrmanPinner: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    private let host: String
    private let pin: String?

    init(host: String, pin: String?) {
        self.host = host
        self.pin = pin?.lowercased().replacingOccurrences(of: ":", with: "")
    }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let (d, c) = decide(challenge)
        completionHandler(d, c)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let (d, c) = decide(challenge)
        completionHandler(d, c)
    }

    private func decide(_ challenge: URLAuthenticationChallenge) -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        let space = challenge.protectionSpace
        guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust, let trust = space.serverTrust,
              let pin, !pin.isEmpty, space.host == host,
              let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first,
              Self.fingerprint(SecCertificateCopyData(leaf) as Data) == pin
        else { return (.performDefaultHandling, nil) }
        return (.useCredential, URLCredential(trust: trust))
    }

    static func fingerprint(_ der: Data) -> String {
        SHA256.hash(data: der).map { String(format: "%02x", $0) }.joined()
    }
}

// MARK: Keychain

/// The app token: this device only, readable after the first unlock (so a reconnect works with the screen locked).
enum StyrmanKeychain {
    private static let service = "com.cmlangseth.lunta.styrman"
    private static let account = "app-token"

    private static func base(_ dataProtection: Bool) -> [String: Any] {
        var q: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                kSecAttrService as String: service,
                                kSecAttrAccount as String: account]
        #if os(macOS)
        if dataProtection { q[kSecUseDataProtectionKeychain as String] = true }
        #endif
        return q
    }

    /// The Mac's data-protection keychain needs a signed app; an unsigned build falls back to the login keychain.
    private static func attempt(_ body: ([String: Any]) -> OSStatus) -> OSStatus {
        let s = body(base(true))
        #if os(macOS)
        if s == errSecMissingEntitlement { return body(base(false)) }
        #endif
        return s
    }

    @discardableResult
    static func save(_ token: String) -> Bool {
        delete()
        let s = attempt { q in
            var add = q
            add[kSecValueData as String] = Data(token.utf8)
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            return SecItemAdd(add as CFDictionary, nil)
        }
        return s == errSecSuccess
    }

    static func load() -> String? {
        var out: CFTypeRef?
        let s = attempt { q in
            var get = q
            get[kSecReturnData as String] = true
            get[kSecMatchLimit as String] = kSecMatchLimitOne
            return SecItemCopyMatching(get as CFDictionary, &out)
        }
        guard s == errSecSuccess, let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func delete() {
        _ = attempt { SecItemDelete($0 as CFDictionary) }
    }
}
