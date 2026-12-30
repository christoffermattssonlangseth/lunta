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
        /// The folder as Styrman shows it, when it said (`dir_display`)
        var dirShown: String? = nil
        /// The pairing's id with Styrman's devices (`styr devices revoke <id>`)
        var id: String? = nil
        /// The agents the token may run (pair response, then hello); empty: not said, both
        var agents: [String] = []
        var displayDir: String { dirShown ?? StyrmanLinks.displayDir(dir) }
        /// Claude and/or Codex, as the token allows
        var allowedAgents: [AgentKind] {
            let a = AgentKind.allCases.filter { agents.isEmpty || agents.contains($0.rawValue) }
            return a.isEmpty ? AgentKind.allCases : a
        }
    }

    enum Connection: Equatable {
        case off, connecting, connected
        case failed(String)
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
    private static let dirShownKey = "styrmanDirShown", idKey = "styrmanPairingID", agentsKey = "styrmanAgents"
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
    /// One reconnect with no panel open, to notice a revoke (see lost)
    private var quietCheck: Task<Void, Never>?
    private var pinging: Task<Void, Never>?
    /// Panels on screen: the connection is kept while there are any.
    private var users = 0
    /// Sessions open in a panel (subscribed again after their last seq on every reconnect), and those Styrman
    /// stopped sending until `list` shows them again
    private var following = AgentFollowing()
    /// A start's echo id → its prompt, until `started` (or `error`) comes back; a `queued` start keeps waiting
    private var pendingStarts: [String: String] = [:]
    /// What this Mac's Styrman offers (hello's `features`)
    @Published private(set) var features: Set<String> = []

    private init() {
        let d = UserDefaults.standard
        if let mac = d.string(forKey: Self.macKey).flatMap(URL.init(string:)), let dir = d.string(forKey: Self.dirKey),
           StyrmanKeychain.load() != nil {
            pairing = Pairing(mac: mac, pin: d.string(forKey: Self.pinKey), dir: dir,
                              host: d.string(forKey: Self.hostKey) ?? Self.shortHost(mac),
                              dirShown: d.string(forKey: Self.dirShownKey), id: d.string(forKey: Self.idKey),
                              agents: d.stringArray(forKey: Self.agentsKey) ?? [])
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
        guard let link = StyrmanLinks.pairApp(dir: dir, challenge: StyrmanPKCE.challenge(for: verifier)) else {
            pairingFailed("The agent folder must be a full path on your Mac. Choose it again in Set Up with Styrman….")
            return nil
        }
        pairingState = .waitingForStyrman
        return link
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
        // Cancel in the Styrman app: stop waiting, and say so (only if Lunta was waiting: a stray link changes nothing)
        if let error = StyrmanLinks.callbackError(url) {
            guard d.string(forKey: Self.verifierKey) != nil, Date().timeIntervalSince1970 - started < Self.pairingWindow else { return true }
            cancelPairing()
            pairingState = .failed(error == "refused"
                ? "You chose not to connect in Styrman, so Lunta isn't connected. Choose Connect to Your Mac… to try again."
                : "Styrman didn't connect Lunta (\(error)). Choose Connect to Your Mac… to try again.")
            return true
        }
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
                pairingState = .failed(StyrmanPairFailure.message(status: status == 200 ? 0 : status, body: data))
                return
            }
            guard r.api == StyrmanClientMessage.api else {
                pairingState = .failed("Styrman on your Mac speaks a different version of its app API (\(r.api)). Update Lunta and Styrman.")
                return
            }
            guard StyrmanKeychain.save(r.token) else {
                pairingState = .failed("Lunta couldn't keep the pairing in the Keychain.")
                return
            }
            // the daemon's canonical path; `~/Lunta Agent` only if neither the answer nor the link said
            let dir = r.dir ?? cb.dir ?? "~/Lunta Agent"
            let p = Pairing(mac: cb.mac, pin: cb.pin, dir: dir, host: Self.shortHost(cb.mac),
                            dirShown: cb.dirDisplay, id: r.id, agents: r.agents ?? [])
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
        d.set(p.dirShown, forKey: Self.dirShownKey)
        d.set(p.id, forKey: Self.idKey)
        d.set(p.agents, forKey: Self.agentsKey)
        pairing = p
    }

    /// Disconnect: forgets the token and the Mac. (The Mac keeps listing Lunta under Styrman's devices until it is
    /// revoked there; the token is gone from this device.)
    func unpair() {
        quietCheck?.cancel(); quietCheck = nil
        close()
        StyrmanKeychain.delete()
        let d = UserDefaults.standard
        for k in [Self.macKey, Self.pinKey, Self.dirKey, Self.hostKey, Self.dirShownKey, Self.idKey, Self.agentsKey] { d.removeObject(forKey: k) }
        cancelPairing()
        pairing = nil
        sessions = []
        transcripts = [:]
        following.reset()
        pendingStarts = [:]
        features = []
        notice = nil
        connection = .off
    }

    /// The Mac refused the token: it was revoked in Styrman (or, in team mode, the person who allowed it lost
    /// access). Lunta forgets the pairing, so the Agent items go away, and an open panel says why.
    private func revoked() {
        let host = pairing?.host ?? "your Mac"
        unpair()
        pairingState = .failed("Styrman on \(host) no longer lets this Lunta in: the pairing was removed there. Connect again to use the Agent panel.")
    }

    // MARK: connection

    /// A panel appeared: connect if not connected.
    func appeared() {
        users += 1
        if pairing != nil, connection != .connected, connection != .connecting { connect() }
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
        let wasConnected = connection == .connected
        close()
        let failure = StyrmanSocketFailure.classify(httpStatus: status)
        if failure == .revoked { revoked(); return }
        if failure == .rateLimited {
            connection = .failed("Styrman is holding Lunta back for a moment (too many requests).")
            backoff = max(backoff, 10)
        } else {
            connection = .failed(Self.describe(error))
        }
        guard users > 0 else {
            // No panel open, but a live socket dropped: a revoke on the Mac closes it with no status, so one quiet
            // try tells (a 401 forgets the pairing, and the Agent items go away at once). Not after a failed try,
            // so a sleeping Mac isn't retried while nothing is shown; the next panel connects again.
            guard wasConnected else { return }
            // its own task: connect() runs close(), which cancels `reconnecting`
            quietCheck?.cancel()
            quietCheck = Task { @MainActor in
                try? await Task.sleep(for: .seconds(1))
                guard !Task.isCancelled, users == 0, pairing != nil else { return }
                connect()
                try? await Task.sleep(for: .seconds(45))
                if !Task.isCancelled, users == 0 { close() }
            }
            return
        }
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
            if pairing != nil, connection != .connecting { connect() }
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
        case let .hello(api, feats, host, dir, agents):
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
                if let agents { p.agents = agents }
                if p != pairing { store(p) }
            }
            features = Set(feats)
            if let task { keepAlive(task, generation) }
            send(.list)
            for s in following.following { send(.subscribe(session: s, afterSeq: transcripts[s]?.lastSeq)) }
            let queued = outbox
            outbox = []
            for q in queued { send(q) }
        case .sessions(let list):
            sessions = list.sorted { $0.updated > $1.updated }
            // back in the folder: follow it again from where it left off
            for s in following.back(in: list) { send(.subscribe(session: s, afterSeq: transcripts[s]?.lastSeq)) }
        case .session(let s):
            if let i = sessions.firstIndex(where: { $0.id == s.id }) { sessions[i] = sessions[i].updated(with: s) } else { sessions.append(s) }
            sessions.sort { $0.updated > $1.updated }
        case let .unsubscribed(session, message):
            following.lost(session)
            sessions.removeAll { $0.id == session }
            notice = "Lunta can't follow this session for now" + (message.isEmpty ? "." : ": \(message)")
                + " It comes back when the agent is in \(pairing?.displayDir ?? "the folder") again."
            send(.list)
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
        case let .queued(message, _):
            // the start waits in Styrman's usage queue; its `started` (if it comes on this connection) still opens it
            notice = (message.isEmpty ? "The session starts when your Mac has usage for it." : message)
                + " Styrman starts it then; it shows under Sessions."
        case let .sent(_, queued, _):
            if queued { notice = "The agent gets it when it finishes what it is doing." }
        case .answered, .stopped:
            break
        case let .error(code, message, id):
            if let id, pendingStarts.removeValue(forKey: id) != nil { transcripts[Self.pendingKey(id)] = nil }
            notice = StyrmanErrorText.text(code, message)
        case .unknown:
            break
        }
    }

    static func pendingKey(_ echo: String) -> String { "pending:" + echo }

    // MARK: what the panel does

    /// Starts a session in the folder; the echo id, whose transcript is `pendingKey(echo)` until it starts.
    /// `files`: uploaded before (`upload`), their names as Styrman gave them and as the owner sees them.
    @discardableResult
    func start(_ agent: AgentKind, prompt: String, files: [Uploaded] = []) -> String {
        let echo = UUID().uuidString
        let shown = AgentAttachedFiles.compose(prompt, names: files.map(\.shown))
        pendingStarts[echo] = shown
        var t = AgentTranscript()
        t.addLocalPrompt(shown)
        transcripts[Self.pendingKey(echo)] = t
        notice = nil
        send(.start(agent: agent, prompt: prompt, id: echo, uploads: files.map(\.upload)))
        return echo
    }

    func send(_ text: String, to session: String, files: [Uploaded] = []) {
        transcripts[session, default: AgentTranscript()].addLocalPrompt(AgentAttachedFiles.compose(text, names: files.map(\.shown)))
        notice = nil
        send(.send(session: session, text: text, id: nil, uploads: files.map(\.upload)))
    }

    /// A file sent to the Mac for a message: Styrman's name for it, and its own name.
    struct Uploaded: Equatable { var upload: String; var shown: String }

    /// Whether this Mac's Styrman takes files with a message (hello's `attachments`; an older one said nothing).
    var takesFiles: Bool { features.isEmpty || features.contains("attachments") }

    /// Sends a file for the next message (`POST /v1/app/upload`, at most 25 MB, 100 MB for a video).
    func upload(_ data: Data, name: String) async throws -> Uploaded {
        guard let pairing, let token = StyrmanKeychain.load(), let u = StyrmanLinks.uploadURL(pairing.mac, name: name) else {
            throw StyrmanFileError.message("Lunta isn't connected to your Mac.")
        }
        var req = URLRequest(url: u, timeoutInterval: 120)
        req.httpMethod = "POST"
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        let s = URLSession(configuration: .ephemeral, delegate: StyrmanPinner(host: pairing.mac.host ?? "", pin: pairing.pin), delegateQueue: nil)
        defer { s.finishTasksAndInvalidate() }
        let (body, response) = try await s.upload(for: req, from: data)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 401 { revoked() }
        guard status == 200, let upload = StyrmanLinks.uploadName(body) else {
            let why = StyrmanErrorBody.message(body)
            switch status {
            case 413: throw StyrmanFileError.message("\(name) is too large to send (25 MB at most).")
            case 507: throw StyrmanFileError.message(StyrmanErrorText.text("storage_full", ""))
            default: throw StyrmanFileError.message("Your Mac didn't take \(name)" + (why.map { ": \($0)" } ?? " (\(status))."))
            }
        }
        return Uploaded(upload: upload, shown: (name as NSString).lastPathComponent)
    }

    func answer(_ request: String, in session: String, _ decision: AgentDecision, answers: [String: AgentAnswer]? = nil, note: String? = nil) {
        send(.answer(request: request, decision: decision, note: note, answers: answers, session: session))
    }

    func stop(_ session: String) { send(.stop(session: session)) }

    /// The panel shows this session: its events (after the last one seen), then live.
    func watch(_ session: String) {
        following.watch(session)
        send(.subscribe(session: session, afterSeq: transcripts[session]?.lastSeq))
    }

    func unwatch(_ session: String) {
        guard following.unwatch(session) else { return }
        if helloDone { send(.unsubscribe(session: session)) }
    }

    func refresh() { send(.list) }

    /// An image or PDF the agent showed (`file` event), fetched with the token into a temporary file for Quick Look.
    func download(_ url: String, name: String) async throws -> URL {
        guard let pairing, let token = StyrmanKeychain.load(), let u = StyrmanLinks.fileURL(pairing.mac, url) else {
            throw StyrmanFileError.message("Lunta couldn't find that file on your Mac.")
        }
        var req = URLRequest(url: u, timeoutInterval: 60)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let s = URLSession(configuration: .ephemeral, delegate: StyrmanPinner(host: pairing.mac.host ?? "", pin: pairing.pin), delegateQueue: nil)
        defer { s.finishTasksAndInvalidate() }
        let (data, response) = try await s.data(for: req)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 401 { revoked() }   // the token is gone (a 403 here is a session out of reach)
        guard status == 200 else {
            throw StyrmanFileError.message(status == 404 ? "The file is gone from your Mac (Styrman keeps them a week)."
                                                         : "Your Mac didn't send the file (\(status)).")
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("styrman-files", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let safe = (name as NSString).lastPathComponent.replacingOccurrences(of: ":", with: "-")
        let file = dir.appendingPathComponent(safe.isEmpty ? "file" : safe)
        try data.write(to: file, options: .atomic)
        return file
    }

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

}

enum StyrmanFileError: LocalizedError {
    case message(String)
    var errorDescription: String? { if case .message(let m) = self { return m }; return nil }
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
    /// Lunta's item; a test driver sets its own before anything else, so it never touches the app's pairing
    nonisolated(unsafe) static var service = "com.cmlangseth.lunta.styrman"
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
    /// `orNotFound`: an unsigned build's SecItemCopyMatching there answers errSecItemNotFound, not
    /// errSecMissingEntitlement (checked 29 Dec), so a read looks in the login keychain then too.
    private static func attempt(orNotFound: Bool = false, _ body: ([String: Any]) -> OSStatus) -> OSStatus {
        let s = body(base(true))
        #if os(macOS)
        if s == errSecMissingEntitlement || (orNotFound && s == errSecItemNotFound) { return body(base(false)) }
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
        let s = attempt(orNotFound: true) { q in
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
