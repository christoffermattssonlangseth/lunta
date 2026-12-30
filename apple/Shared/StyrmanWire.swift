import Foundation
import CryptoKit
import Security

// Styrman's app API (Styrman repo: docs/apps.md, crates/styr-core/src/app_api.rs): the pairing link and its
// callback, PKCE, and every JSON message of `GET /v1/app/ws`. All wire parsing is here, Foundation and CryptoKit
// only, so apple/styrman-tests/ can compile it on its own. The API is additive: unknown message types, event kinds
// and fields are ignored. The connection and the UI are in StyrmanClient.swift and AgentPanel.swift.

// MARK: PKCE

enum StyrmanPKCE {
    /// A fresh verifier: 32 random bytes, base64url (43 characters).
    static func verifier() -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        let ok = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        if ok != errSecSuccess { bytes = (0..<32).map { _ in UInt8.random(in: 0...255) } }
        return base64url(Data(bytes))
    }

    /// The S256 challenge for a verifier: base64url(SHA-256(verifier)).
    static func challenge(for verifier: String) -> String {
        base64url(Data(SHA256.hash(data: Data(verifier.utf8))))
    }

    static func base64url(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }
}

// MARK: links

enum StyrmanLinks {
    static let callback = "lunta://styrman-paired"

    /// RFC 3986 percent-encoding: everything but the unreserved characters (A–Z a–z 0–9 - . _ ~).
    static func encode(_ s: String) -> String {
        var allowed = CharacterSet()
        allowed.insert(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
        return s.addingPercentEncoding(withAllowedCharacters: allowed) ?? s
    }

    /// `styrman://pair-app?app=lunta&dir=…&challenge=…&callback=lunta://styrman-paired`. `dir` is an absolute path,
    /// or starts with exactly `~/` (iPhone and iPad: Styrman's daemon expands it against its own home on the Mac;
    /// Lunta never expands it). Nil for a dir Styrman refuses: a bare `~`, `~user`, a relative path.
    static func pairApp(dir: String, challenge: String) -> URL? {
        guard validPairDir(dir) else { return nil }
        return URL(string: "styrman://pair-app?app=lunta&dir=\(encode(dir))&challenge=\(encode(challenge))&callback=\(encode(callback))")
    }

    /// docs/apps.md: `dir` is absolute or starts with exactly `~/` (not `~`, not `~user/…`), with a folder after it.
    static func validPairDir(_ dir: String) -> Bool {
        if dir.hasPrefix("/") { return dir.count > 1 }
        if dir.hasPrefix("~/") { return dir.count > 2 }
        return false
    }

    struct Callback: Equatable {
        var code: String
        /// The Mac's API base URL (http(s)://…, or ws(s)://…)
        var mac: URL
        /// SHA-256 (hex) of the certificate a TLS listener presents, when there is one
        var pin: String?
        /// The canonical folder the pairing is for (absolute, on the Mac)
        var dir: String?
        /// The folder as Styrman shows it (`~/Lunta Agent`), when the link has it
        var dirDisplay: String?
    }

    /// Reads `lunta://styrman-paired?code=…&mac=…&pin=…&dir=…`; nil for anything else or anything malformed.
    static func parseCallback(_ url: URL) -> Callback? {
        guard url.scheme == "lunta", url.host == "styrman-paired",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems else { return nil }
        func value(_ name: String) -> String? {
            items.first(where: { $0.name == name })?.value.flatMap { $0.isEmpty ? nil : $0 }
        }
        guard let code = value("code"), code.count <= 200,
              let macText = value("mac"), let mac = URL(string: macText),
              let scheme = mac.scheme?.lowercased(), ["http", "https", "ws", "wss"].contains(scheme),
              let host = mac.host, !host.isEmpty, mac.user == nil, mac.password == nil
        else { return nil }
        // dir must be absolute when present (the daemon's canonical path); anything else is ignored
        let dir = value("dir").flatMap { $0.hasPrefix("/") ? $0 : nil }
        return Callback(code: code, mac: mac, pin: value("pin")?.lowercased(), dir: dir, dirDisplay: value("dir_display"))
    }

    /// The error in Styrman's callback (`lunta://styrman-paired?error=refused`: the owner chose Cancel, or
    /// swiped the sheet away, in the Styrman app); nil for any other link or a callback with a code.
    static func callbackError(_ url: URL) -> String? {
        guard url.scheme == "lunta", url.host == "styrman-paired",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              !items.contains(where: { $0.name == "code" && !($0.value ?? "").isEmpty }) else { return nil }
        return items.first(where: { $0.name == "error" })?.value.flatMap { $0.isEmpty ? nil : String($0.prefix(40)) }
    }

    /// The Mac's HTTP base (for POST /v1/app/pair): ws → http, wss → https, no path.
    static func httpBase(_ mac: URL) -> URL? {
        guard var c = URLComponents(url: mac, resolvingAgainstBaseURL: false) else { return nil }
        switch c.scheme?.lowercased() {
        case "ws": c.scheme = "http"
        case "wss": c.scheme = "https"
        case "http", "https": break
        default: return nil
        }
        c.path = ""; c.query = nil; c.fragment = nil
        return c.url
    }

    /// The app WebSocket: `<base>/v1/app/ws`, http → ws, https → wss.
    static func socketURL(_ mac: URL) -> URL? {
        guard let base = httpBase(mac), var c = URLComponents(url: base, resolvingAgainstBaseURL: false) else { return nil }
        c.scheme = c.scheme == "https" ? "wss" : "ws"
        c.path = "/v1/app/ws"
        return c.url
    }

    static func pairURL(_ mac: URL) -> URL? { httpBase(mac)?.appendingPathComponent("v1/app/pair") }

    /// `POST <base>/v1/app/upload?name=<file name>`: a file for a message, sent before the message (docs/apps.md).
    static func uploadURL(_ mac: URL, name: String) -> URL? {
        guard let base = httpBase(mac), var c = URLComponents(url: base, resolvingAgainstBaseURL: false) else { return nil }
        let last = (name as NSString).lastPathComponent
        c.path = "/v1/app/upload"
        c.queryItems = [URLQueryItem(name: "name", value: last.isEmpty || last == ".." ? "file" : last)]
        return c.url
    }

    /// An upload's answer, `{"upload": "<name>"}`: the name a message's `attachments` give.
    static func uploadName(_ data: Data) -> String? {
        guard let o = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let name = o["upload"] as? String, !name.isEmpty else { return nil }
        return name
    }

    /// A `file` event's `url` (`/v1/app/file/<session>/<file>`) on the paired Mac. Nil for anything else: an absolute
    /// URL to another host or a path outside /v1/app/file/ never gets the token.
    static func fileURL(_ mac: URL, _ url: String) -> URL? {
        guard let base = httpBase(mac), url.hasPrefix("/v1/app/file/"), !url.contains(".."), !url.contains("//"),
              var c = URLComponents(url: base, resolvingAgainstBaseURL: false),
              let p = URLComponents(string: url) else { return nil }
        c.percentEncodedPath = p.percentEncodedPath
        c.query = nil
        return c.url
    }

    /// `lunta://open?id=<paper>`
    static func paper(_ id: String) -> String { "lunta://open?id=\(encode(id))" }

    /// The composer's start when the panel is opened from a paper.
    static func aboutPaper(title: String, id: String) -> String {
        let t = title.trimmingCharacters(in: .whitespacesAndNewlines)
        return "About \(t.isEmpty ? "this paper" : t) (\(paper(id))): "
    }

    /// A paper link in an agent's reply: (paper id, highlight id) for `lunta://open?id=…[&highlight=…]`.
    static func paperLink(_ url: URL) -> (id: String, highlight: String?)? {
        guard url.scheme == "lunta", url.host == "open", url.fragment == nil,
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              let id = items.first(where: { $0.name == "id" })?.value, !id.isEmpty else { return nil }
        let h = items.first(where: { $0.name == "highlight" })?.value
        return (id, h?.isEmpty == false ? h : nil)
    }

    /// `~/…` for a path in the home folder, for showing.
    static func displayDir(_ path: String, home: String = NSHomeDirectory()) -> String {
        if path.hasPrefix("~/") || path == "~" { return path }
        if !home.isEmpty, path == home { return "~" }
        if !home.isEmpty, path.hasPrefix(home + "/") { return "~" + path.dropFirst(home.count) }
        // a path on the Mac seen from the iPhone: /Users/<name>/…
        let parts = path.split(separator: "/", omittingEmptySubsequences: true)
        if parts.count >= 2, parts[0] == "Users" { return "~/" + parts.dropFirst(2).joined(separator: "/") }
        return path
    }
}

// MARK: pairing exchange

struct StyrmanPairRequest: Codable, Equatable {
    var code: String
    var verifier: String
}

/// `POST /v1/app/pair`'s answer: `{token, api, app, dir, agents, id}`. `id` is the pairing as Styrman lists it with
/// its devices (`styr devices revoke <id>`).
struct StyrmanPairResponse: Codable, Equatable {
    var token: String
    var api: Int
    var dir: String?
    var app: String?
    var agents: [String]?
    var id: String?
}

/// What Lunta says when `POST /v1/app/pair` fails (docs/apps.md: 403 for a wrong, used or expired code or a
/// verifier that doesn't match, which uses the code up; 400 when the folder stopped qualifying; 429 after too many
/// wrong codes, for a minute). Plain words; the server's own message only where it says more than the status.
enum StyrmanPairFailure {
    static func message(status: Int, body: Data?) -> String {
        let server = body.flatMap(StyrmanErrorBody.message)
        switch status {
        case 403:
            return "Styrman's pairing code had expired or was already used (it lasts 2 minutes). Choose Connect to Your Mac… again."
        case 400:
            return "Your Mac no longer accepts the agent folder" + (server.map { ": \($0)" } ?? ".")
                + " On the Mac, open Lunta › Set Up with Styrman… and check the folder, then connect again."
        case 429:
            return "Styrman is pausing pairings for a minute after too many tries. Wait a minute, then connect again."
        case 401:
            return "Your Mac refused the pairing. Choose Connect to Your Mac… again."
        default:
            if let server { return server }
            return status == 0 ? "Your Mac didn't answer. Try again." : "Your Mac refused the pairing (\(status)). Try again."
        }
    }
}

/// An error body from Styrman: `{message}` (or `{error}`); the phone protocol's `{type: error, id: app-pairing,
/// message}` reads the same way.
enum StyrmanErrorBody {
    static func message(_ data: Data) -> String? {
        guard let o = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return nil }
        let m = (o["message"] as? String) ?? (o["error"] as? String)
        return m?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false ? m : nil
    }
}

/// What a failed or closed connection means. docs/apps.md: a revoked token stops working at once and its sockets
/// close, so the reconnect is refused (401, or 403 when, in team mode, the person who allowed the pairing lost
/// access): Lunta unpairs. A socket closed because people, roles or workspaces changed reconnects as usual.
enum StyrmanSocketFailure: Equatable {
    /// Revoked (or the person's access is gone): forget the pairing.
    case revoked
    /// 429: wait longer before the next try.
    case rateLimited
    /// Anything else (Mac asleep, network, a closed socket): reconnect with backoff.
    case retry

    static func classify(httpStatus: Int?) -> StyrmanSocketFailure {
        switch httpStatus {
        case 401, 403: return .revoked
        case 429: return .rateLimited
        default: return .retry
        }
    }
}

// MARK: messages to the Mac

enum AgentKind: String, CaseIterable, Identifiable, Codable {
    case claude, codex
    var id: String { rawValue }
    var name: String { self == .claude ? "Claude" : "Codex" }
}

enum StyrmanClientMessage {
    case hello
    case list
    /// `uploads`: files sent before with `POST /v1/app/upload` (the names it returned), at most 10
    case start(agent: AgentKind, prompt: String, id: String?, uploads: [String] = [])
    case send(session: String, text: String, id: String?, uploads: [String] = [])
    case answer(request: String, decision: AgentDecision, note: String?, answers: [String: AgentAnswer]?, session: String?)
    case stop(session: String)
    case subscribe(session: String, afterSeq: UInt64?)
    case unsubscribe(session: String)

    static let api = 1

    var json: [String: Any] {
        switch self {
        case .hello: return ["type": "hello", "api": Self.api]
        case .list: return ["type": "list"]
        case let .start(agent, prompt, id, uploads):
            var o: [String: Any] = ["type": "start", "agent": agent.rawValue, "prompt": prompt]
            if let id { o["id"] = id }
            if !uploads.isEmpty { o["attachments"] = uploads.map { ["upload": $0] } }
            return o
        case let .send(session, text, id, uploads):
            var o: [String: Any] = ["type": "send", "session": session, "text": text]
            if let id { o["id"] = id }
            if !uploads.isEmpty { o["attachments"] = uploads.map { ["upload": $0] } }
            return o
        case let .answer(request, decision, note, answers, session):
            var o: [String: Any] = ["type": "answer", "request": request, "decision": decision.rawValue]
            if let note, !note.isEmpty { o["note"] = note }
            if let answers, !answers.isEmpty { o["answers"] = answers.mapValues(\.json) }
            if let session { o["session"] = session }
            return o
        case let .stop(session): return ["type": "stop", "session": session]
        case let .subscribe(session, after):
            var o: [String: Any] = ["type": "subscribe", "session": session]
            if let after, after > 0 { o["after_seq"] = after }
            return o
        case let .unsubscribe(session): return ["type": "unsubscribe", "session": session]
        }
    }

    /// The message as one line of JSON (keys sorted, so tests can compare it).
    var encoded: String {
        let data = (try? JSONSerialization.data(withJSONObject: json, options: [.sortedKeys, .withoutEscapingSlashes])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }
}

enum AgentDecision: String, Codable { case allow, deny }

/// Files that went with a message: Styrman adds their paths after its text ("Attached files:", then a "- path" line
/// each). The panel shows the text in the bubble and the files' names as chips under it.
enum AgentAttachedFiles {
    static let marker = "Attached files:"
    /// At most this many per message (docs/apps.md)
    static let limit = 10

    /// A message as the panel shows it before the Mac echoes it: the text, then the files' names.
    static func compose(_ text: String, names: [String]) -> String {
        guard !names.isEmpty else { return text }
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return (t.isEmpty ? "" : t + "\n\n") + marker + names.map { "\n- " + $0 }.joined()
    }

    /// The text and the files' names (a path's last part, without the upload's time stamp), if it has files.
    static func split(_ message: String) -> (text: String, files: [String])? {
        guard let r = message.range(of: "\n\n" + marker, options: .backwards) ?? (message.hasPrefix(marker) ? message.range(of: marker) : nil)
        else { return nil }
        let text = message[..<r.lowerBound].trimmingCharacters(in: .whitespacesAndNewlines)
        let files = message[r.upperBound...].split(separator: "\n").compactMap { line -> String? in
            let p = line.trimmingCharacters(in: .whitespaces)
            guard p.hasPrefix("- ") else { return nil }
            let name = (String(p.dropFirst(2)) as NSString).lastPathComponent
            // "20261226-101500-paper.pdf" → "paper.pdf"
            if let m = name.range(of: #"^\d{8}-\d{6}-"#, options: .regularExpression) { return String(name[m.upperBound...]) }
            return name
        }
        return (text, files)
    }

    /// The words of a message, without its files (to match a prompt sent from here with its echo).
    static func text(_ message: String) -> String { split(message)?.text ?? message.trimmingCharacters(in: .whitespacesAndNewlines) }
}

/// An answer to one of the agent's questions: the chosen label, or a list of labels (a multiple choice).
enum AgentAnswer: Equatable {
    case label(String)
    case labels([String])
    var json: Any {
        switch self {
        case .label(let l): return l
        case .labels(let ls): return ls
        }
    }
}

// MARK: messages from the Mac

struct AgentSession: Identifiable, Equatable {
    var id: String
    /// claude, codex (or another agent the owner started in the folder)
    var agent: String
    var title: String?
    /// working, needs_approval, waiting, error, done
    var status: String
    /// ms since 1970
    var updated: Int64
    var lastSeq: UInt64

    var agentName: String { AgentKind(rawValue: agent)?.name ?? agent.capitalized }

    /// A `session` update (docs/apps.md: it may leave out the title): what it leaves out keeps its old value.
    func updated(with new: AgentSession) -> AgentSession {
        var s = new
        if s.title == nil { s.title = title }
        if s.lastSeq < lastSeq { s.lastSeq = lastSeq }
        return s
    }
    var isRunning: Bool { status == "working" || status == "needs_approval" }
    var updatedDate: Date { Date(timeIntervalSince1970: TimeInterval(updated) / 1000) }
}

struct AgentChoice: Equatable {
    var decision: AgentDecision
    var label: String
}

/// The panel's words for Styrman's error codes (docs/apps.md: denied, not_found, bad_request, rate_limited,
/// storage_full, failed, unsupported_api); the server's message where it is the clearer one.
enum StyrmanErrorText {
    static func text(_ code: String, _ message: String) -> String {
        let m = message.trimmingCharacters(in: .whitespacesAndNewlines)
        switch code {
        case "denied": return m.isEmpty ? "Styrman didn't allow that for Lunta." : m
        case "not_found": return "That session or request is gone (it may have ended, or been answered elsewhere)."
        case "rate_limited": return "Too many at once. Try again in a minute."
        case "storage_full": return "Styrman's space for Lunta's files is full. Old files are removed after a week; try again later."
        case "unsupported_api": return "This Lunta is too old for Styrman on your Mac. Update Lunta."
        case "bad_request": return m.isEmpty ? "Styrman couldn't read Lunta's request. Update Lunta." : m
        default: return m.isEmpty ? "Something went wrong on your Mac." : m
        }
    }
}

/// One of the agent's questions (Claude's AskUserQuestion).
struct AgentQuestion: Equatable {
    var question: String
    var header: String?
    var options: [Option]
    var multiSelect: Bool
    struct Option: Equatable { var label: String; var description: String? }
}

struct AgentEvent: Equatable {
    var session: String
    var seq: UInt64
    var atMs: Int64
    var kind: Kind

    enum Kind: Equatable {
        case textDelta(message: String, text: String)
        case message(role: String, text: String, message: String?)
        case tool(call: String, title: String, status: String)
        case approval(request: String, title: String, detail: String?, choices: [AgentChoice])
        case question(request: String, title: String, questions: [AgentQuestion])
        case resolved(request: String, outcome: String)
        case turnEnd(reason: String, lastMessage: String?)
        case status(String)
        /// An image or PDF the agent showed (`styr show`): fetch `url` with the token.
        case file(file: String, name: String, mime: String, url: String)
        /// a kind this Lunta doesn't know: ignored
        case unknown(String)
    }
}

enum StyrmanServerMessage: Equatable {
    case hello(api: Int, features: [String], host: String?, dir: String?, agents: [String]?)
    case sessions([AgentSession])
    case session(AgentSession)
    case event(AgentEvent)
    case subscribed(session: String, lastSeq: UInt64)
    /// The app may no longer read the session (its agent left the folder, it isn't shared, rights changed):
    /// subscribe again from the last seq once `list` shows it.
    case unsubscribed(session: String, message: String)
    case started(session: String, id: String?)
    case queued(message: String, id: String?)
    case sent(session: String, queued: Bool, id: String?)
    case answered(request: String, id: String?)
    case stopped(session: String)
    case error(code: String, message: String, id: String?)
    /// a type this Lunta doesn't know: ignored
    case unknown(String)

    /// One WebSocket text frame; nil when it isn't a JSON object with a `type`.
    static func decode(_ text: String) -> StyrmanServerMessage? { decode(Data(text.utf8)) }

    static func decode(_ data: Data) -> StyrmanServerMessage? {
        guard let o = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let type = o["type"] as? String else { return nil }
        switch type {
        case "hello":
            return .hello(api: int(o["api"]) ?? 0, features: (o["features"] as? [String]) ?? [],
                          host: o["host"] as? String, dir: o["dir"] as? String, agents: o["agents"] as? [String])
        case "sessions":
            return .sessions(((o["sessions"] as? [Any]) ?? []).compactMap { session($0) })
        case "session":
            return session(o["session"]).map { .session($0) } ?? .unknown(type)
        case "event":
            return event(o).map { .event($0) }
        case "subscribed":
            guard let s = o["session"] as? String else { return nil }
            return .subscribed(session: s, lastSeq: uint(o["last_seq"]) ?? 0)
        case "unsubscribed":
            guard let s = o["session"] as? String else { return nil }
            return .unsubscribed(session: s, message: (o["message"] as? String) ?? "")
        case "started":
            guard let s = o["session"] as? String else { return nil }
            return .started(session: s, id: o["id"] as? String)
        case "queued":
            return .queued(message: (o["message"] as? String) ?? "", id: o["id"] as? String)
        case "sent":
            guard let s = o["session"] as? String else { return nil }
            return .sent(session: s, queued: (o["queued"] as? Bool) ?? false, id: o["id"] as? String)
        case "answered":
            guard let r = o["request"] as? String else { return nil }
            return .answered(request: r, id: o["id"] as? String)
        case "stopped":
            guard let s = o["session"] as? String else { return nil }
            return .stopped(session: s)
        case "error":
            return .error(code: (o["code"] as? String) ?? "failed", message: (o["message"] as? String) ?? "", id: o["id"] as? String)
        default:
            return .unknown(type)
        }
    }

    static func session(_ any: Any?) -> AgentSession? {
        guard let o = any as? [String: Any], let id = o["id"] as? String else { return nil }
        return AgentSession(id: id, agent: (o["agent"] as? String) ?? "claude", title: o["title"] as? String,
                            status: (o["status"] as? String) ?? "waiting", updated: int64(o["updated"]) ?? 0,
                            lastSeq: uint(o["last_seq"]) ?? 0)
    }

    /// An event's fields are flattened into the message: `{type: event, session, seq, at_ms, kind, …}`.
    static func event(_ o: [String: Any]) -> AgentEvent? {
        guard let session = o["session"] as? String, let seq = uint(o["seq"]), let kind = o["kind"] as? String else { return nil }
        func s(_ k: String) -> String? { o[k] as? String }
        let k: AgentEvent.Kind
        switch kind {
        case "text_delta":
            k = .textDelta(message: s("message") ?? "", text: s("text") ?? "")
        case "message":
            k = .message(role: s("role") ?? "assistant", text: s("text") ?? "", message: s("message"))
        case "tool":
            k = .tool(call: s("call") ?? "", title: s("title") ?? "Tool", status: s("status") ?? "")
        case "approval":
            guard let r = s("request") else { return nil }
            let choices = ((o["choices"] as? [Any]) ?? []).compactMap { c -> AgentChoice? in
                guard let c = c as? [String: Any], let d = (c["decision"] as? String).flatMap(AgentDecision.init(rawValue:)) else { return nil }
                return AgentChoice(decision: d, label: (c["label"] as? String) ?? (d == .allow ? "Allow" : "Deny"))
            }
            k = .approval(request: r, title: s("title") ?? "Approval", detail: s("detail"), choices: choices)
        case "question":
            guard let r = s("request") else { return nil }
            k = .question(request: r, title: s("title") ?? "Question", questions: questions(o["questions"]))
        case "resolved":
            guard let r = s("request") else { return nil }
            k = .resolved(request: r, outcome: s("outcome") ?? "")
        case "turn_end":
            k = .turnEnd(reason: s("reason") ?? "end_turn", lastMessage: s("last_message"))
        case "status":
            k = .status(s("status") ?? "")
        case "file":
            k = .file(file: s("file") ?? "", name: s("name") ?? "file", mime: s("mime") ?? "", url: s("url") ?? "")
        default:
            k = .unknown(kind)
        }
        return AgentEvent(session: session, seq: seq, atMs: int64(o["at_ms"]) ?? 0, kind: k)
    }

    /// Claude's AskUserQuestion `questions`: [{question, header, options: [{label, description}], multiSelect}].
    static func questions(_ any: Any?) -> [AgentQuestion] {
        ((any as? [Any]) ?? []).compactMap { q in
            guard let q = q as? [String: Any], let text = q["question"] as? String else { return nil }
            let options = ((q["options"] as? [Any]) ?? []).compactMap { o -> AgentQuestion.Option? in
                if let label = o as? String { return .init(label: label, description: nil) }
                guard let o = o as? [String: Any], let label = o["label"] as? String else { return nil }
                return .init(label: label, description: o["description"] as? String)
            }
            return AgentQuestion(question: text, header: q["header"] as? String, options: options,
                                 multiSelect: (q["multiSelect"] as? Bool) ?? (q["multi_select"] as? Bool) ?? false)
        }
    }

    private static func int(_ any: Any?) -> Int? { (any as? NSNumber)?.intValue }
    private static func int64(_ any: Any?) -> Int64? { (any as? NSNumber)?.int64Value }
    private static func uint(_ any: Any?) -> UInt64? {
        guard let n = any as? NSNumber, n.int64Value >= 0 else { return nil }
        return n.uint64Value
    }
}

// MARK: following sessions

/// The sessions a panel follows, and those Styrman stopped sending (`unsubscribed`: the agent left the folder, the
/// session isn't shared, rights changed). docs/apps.md: subscribe again from the last seq once `list` shows it.
struct AgentFollowing: Equatable {
    private(set) var watched: Set<String> = []
    private(set) var outOfReach: Set<String> = []

    mutating func watch(_ s: String) { watched.insert(s) }
    /// false when it wasn't watched
    @discardableResult mutating func unwatch(_ s: String) -> Bool { outOfReach.remove(s); return watched.remove(s) != nil }
    mutating func lost(_ s: String) { outOfReach.insert(s) }
    /// Watched and not out of reach: subscribed again after a reconnect.
    var following: [String] { watched.subtracting(outOfReach).sorted() }

    /// A `sessions` list came: the watched sessions it shows again, to subscribe to (no longer out of reach).
    mutating func back(in list: [AgentSession]) -> [String] {
        let ids = Set(list.map(\.id))
        let back = outOfReach.filter { watched.contains($0) && ids.contains($0) }
        outOfReach.subtract(back)
        return back.sorted()
    }

    mutating func reset() { watched = []; outOfReach = [] }
}

// MARK: a session's conversation

/// What the chat shows for one session, built from its events in order. Events at or below the last seq seen are
/// dropped, so a resubscribe after a reconnect can't show anything twice.
struct AgentTranscript: Equatable {
    enum Item: Equatable, Identifiable {
        case user(id: String, text: String, local: Bool)
        case assistant(id: String, text: String, final: Bool)
        case tool(id: String, title: String, status: String)
        case approval(id: String, title: String, detail: String?, choices: [AgentChoice], outcome: String?)
        case question(id: String, title: String, questions: [AgentQuestion], outcome: String?)
        case file(id: String, name: String, mime: String, url: String)
        case notice(id: String, text: String)

        var id: String {
            switch self {
            case .user(let id, _, _), .assistant(let id, _, _), .tool(let id, _, _), .approval(let id, _, _, _, _),
                 .question(let id, _, _, _), .file(let id, _, _, _), .notice(let id, _): return id
            }
        }
    }

    var items: [Item] = []
    var lastSeq: UInt64 = 0
    /// A turn is going on (from a prompt or the agent's work until turn_end).
    var running = false

    /// Applies one event; false when it was already seen (or for another kind this Lunta ignores).
    @discardableResult
    mutating func apply(_ e: AgentEvent) -> Bool {
        guard e.seq > lastSeq else { return false }
        lastSeq = e.seq
        switch e.kind {
        case let .textDelta(message, text):
            running = true
            let id = "m:" + message
            if let i = items.lastIndex(where: { $0.id == id }), case let .assistant(_, old, final) = items[i] {
                if !final { items[i] = .assistant(id: id, text: old + text, final: false) }
            } else {
                items.append(.assistant(id: id, text: text, final: false))
            }
        case let .message(role, text, message):
            if role == "user" {
                // the prompt sent from here, now on the Mac: replaces its stand-in
                let words = AgentAttachedFiles.text(text)
                if let i = items.firstIndex(where: { if case let .user(_, t, true) = $0 { return AgentAttachedFiles.text(t) == words } else { return false } }) {
                    items[i] = .user(id: "u:\(e.seq)", text: text, local: false)
                } else {
                    items.append(.user(id: "u:\(e.seq)", text: text, local: false))
                }
                running = true
            } else {
                let id = message.map { "m:" + $0 } ?? "m:seq\(e.seq)"
                if let i = items.lastIndex(where: { $0.id == id }) {
                    items[i] = .assistant(id: id, text: text, final: true)
                } else {
                    items.append(.assistant(id: id, text: text, final: true))
                }
            }
        case let .tool(call, title, status):
            running = true
            let id = "t:" + (call.isEmpty ? "seq\(e.seq)" : call)
            if let i = items.lastIndex(where: { $0.id == id }) {
                items[i] = .tool(id: id, title: title, status: status)
            } else {
                items.append(.tool(id: id, title: title, status: status))
            }
        case let .approval(request, title, detail, choices):
            items.append(.approval(id: "r:" + request, title: title, detail: detail, choices: choices, outcome: nil))
        case let .question(request, title, questions):
            items.append(.question(id: "r:" + request, title: title, questions: questions, outcome: nil))
        case let .resolved(request, outcome):
            resolve(request, outcome)
        case .turnEnd(let reason, _):
            running = false
            // a streamed message the agent never finalised stays as it is, marked done
            for (i, item) in items.enumerated() { if case let .assistant(id, t, false) = item { items[i] = .assistant(id: id, text: t, final: true) } }
            if reason == "failed" { items.append(.notice(id: "n:\(e.seq)", text: "The turn failed.")) }
            if reason == "interrupted" { items.append(.notice(id: "n:\(e.seq)", text: "Stopped.")) }
        case .status(let s):
            if s == "working" || s == "started" { running = true }
            if s == "ended" { running = false }
        case let .file(_, name, mime, url):
            items.append(.file(id: "f:\(e.seq)", name: name, mime: mime, url: url))
        case .unknown:
            return false
        }
        return true
    }

    /// An approval or question answered (here or anywhere else).
    mutating func resolve(_ request: String, _ outcome: String) {
        let id = "r:" + request
        guard let i = items.lastIndex(where: { $0.id == id }) else { return }
        switch items[i] {
        case let .approval(_, t, d, c, _): items[i] = .approval(id: id, title: t, detail: d, choices: c, outcome: outcome)
        case let .question(_, t, q, _): items[i] = .question(id: id, title: t, questions: q, outcome: outcome)
        default: break
        }
    }

    /// The prompt just sent, shown until the Mac echoes it.
    mutating func addLocalPrompt(_ text: String) {
        items.append(.user(id: "local:\(UUID().uuidString)", text: text, local: true))
        running = true
    }

    /// Requests still waiting for an answer.
    var openRequests: [String] {
        items.compactMap {
            switch $0 {
            case let .approval(id, _, _, _, nil), let .question(id, _, _, nil): return String(id.dropFirst(2))
            default: return nil
            }
        }
    }
}
