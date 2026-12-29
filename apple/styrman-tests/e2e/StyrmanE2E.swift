// End-to-end check of the Agent panel's client (StyrmanWire.swift + StyrmanClient.swift, compiled as they are)
// against a real styrd: run by run-e2e.sh, which starts a throwaway daemon (its own HOME, STYR_HOME, socket and
// port, STYR_NO_LAUNCH=1). This driver plays both sides: Lunta (the real client) and the Styrman app on a phone
// (a phone token, then approve_app_pairing with the link Lunta made). Sessions are made with `styr hook claude …`,
// as Styrman's own tests do, so no agent runs. Its Keychain item and UserDefaults are its own and removed at the end.
import Foundation

var failures = 0
var notes: [String] = []
func check(_ ok: Bool, _ what: String, _ detail: @autoclosure () -> String = "") {
    if ok { print("ok   \(what)") } else { print("FAIL \(what) \(detail())"); failures += 1 }
}
func note(_ s: String) { print("note \(s)"); notes.append(s) }

let env = ProcessInfo.processInfo.environment
let styr = env["E2E_STYR"] ?? "styr"
/// the test daemon's HOME (the folders are in it); this process keeps the real one for its Keychain item
let home = env["E2E_HOME"] ?? ""

@discardableResult
func run(_ args: [String], stdin: String? = nil, wait: Bool = true) -> (Int32, String, Process) {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: styr)
    p.arguments = args
    var e = env
    e["HOME"] = home
    p.environment = e
    let out = Pipe(), inp = Pipe()
    p.standardOutput = out
    p.standardError = out
    p.standardInput = inp
    try! p.run()
    if let stdin { inp.fileHandleForWriting.write(Data(stdin.utf8)) }
    try? inp.fileHandleForWriting.close()
    guard wait else { return (0, "", p) }
    let data = out.fileHandleForReading.readDataToEndOfFile()
    p.waitUntilExit()
    return (p.terminationStatus, String(decoding: data, as: UTF8.self), p)
}

func json(_ s: String) -> [String: Any]? {
    let line = s.split(separator: "\n").last(where: { $0.hasPrefix("{") }).map(String.init) ?? s
    return (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any]
}

func post(_ url: URL, _ body: [String: Any]) async -> (Int, [String: Any]?, Data) {
    var r = URLRequest(url: url)
    r.httpMethod = "POST"
    r.setValue("application/json", forHTTPHeaderField: "Content-Type")
    r.httpBody = try! JSONSerialization.data(withJSONObject: body)
    guard let (d, resp) = try? await URLSession.shared.data(for: r) else { return (0, nil, Data()) }
    return ((resp as? HTTPURLResponse)?.statusCode ?? 0, (try? JSONSerialization.jsonObject(with: d)) as? [String: Any], d)
}

/// Waits up to `seconds` for `ok`.
@MainActor func until(_ seconds: Double = 8, _ ok: () -> Bool) async -> Bool {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end { if ok() { return true }; try? await Task.sleep(for: .milliseconds(100)) }
    return ok()
}

/// The Styrman app's side: a phone socket.
final class Phone {
    let task: URLSessionWebSocketTask
    init(url: URL, token: String) {
        var r = URLRequest(url: url)
        r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        task = URLSession.shared.webSocketTask(with: r)
        task.maximumMessageSize = 64 << 20
        task.resume()
    }
    func send(_ o: [String: Any]) async {
        let s = String(decoding: try! JSONSerialization.data(withJSONObject: o), as: UTF8.self)
        try? await task.send(.string(s))
    }
    /// The next message whose type is one of `types`.
    func next(_ types: Set<String>, seconds: Double = 8) async -> [String: Any]? {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            guard let m = try? await task.receive() else { return nil }
            var text = ""
            switch m { case .string(let s): text = s; case .data(let d): text = String(decoding: d, as: UTF8.self); @unknown default: break }
            if let o = json(text), let t = o["type"] as? String, types.contains(t) { return o }
        }
        return nil
    }
}

func hook(_ native: String, _ cwd: String, _ event: String, _ extra: [String: Any] = [:], wait: Bool = true) -> (Int32, String, Process) {
    var o: [String: Any] = ["session_id": native, "cwd": cwd, "hook_event_name": event]
    for (k, v) in extra { o[k] = v }
    return run(["hook", "claude", event], stdin: String(decoding: try! JSONSerialization.data(withJSONObject: o), as: UTF8.self), wait: wait)
}

@main
struct E2E {
    @MainActor static func main() async {
        StyrmanKeychain.service = "com.cmlangseth.lunta.styrman.e2e"
        StyrmanKeychain.delete()
        let defaultsDomain = Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName
        UserDefaults.standard.removePersistentDomain(forName: defaultsDomain)
        let client = StyrmanClient.shared
        check(client.pairing == nil, "starts unpaired")
        let folder = (home as NSString).appendingPathComponent("Lunta Agent")
        // realpath, as Styrman does: Foundation's resolvingSymlinksInPath turns /private/tmp/… into /tmp/…, so
        // the hooks' cwd looked outside the paired folder and the session list stayed empty (28 Dec run)
        let canonical = realpath(folder, nil).map { p in defer { free(p) }; return String(cString: p) } ?? folder

        // 1. Lunta makes the pairing link, as on iPhone and iPad (dir ~/Lunta Agent)
        check(client.pairLink(dir: "~") == nil, "no link for a bare ~")
        guard let link = client.pairLink(dir: "~/Lunta Agent"),
              let items = URLComponents(url: link, resolvingAgainstBaseURL: false)?.queryItems else { check(false, "pair-app link"); return finish() }
        func q(_ n: String) -> String { items.first { $0.name == n }?.value ?? "" }
        check(q("dir") == "~/Lunta Agent" && q("app") == "lunta" && q("callback") == "lunta://styrman-paired" && q("challenge").count == 43, "pair-app link: app, ~/ dir, challenge, callback")
        let challenge = q("challenge")

        // 2. The Styrman app: a phone token on this daemon
        let (_, pairOut, _) = run(["pair", "--json"])
        guard let ph = json(pairOut), let code = ph["code"] as? String, let wsText = ph["url"] as? String,
              let wsURL = URL(string: wsText) else { check(false, "styr pair --json", pairOut); return finish() }
        let base = URL(string: wsText.replacingOccurrences(of: "ws://", with: "http://").replacingOccurrences(of: "/v1/ws", with: ""))!
        let (ps, pb, _) = await post(base.appendingPathComponent("v1/pair"), ["code": code, "device_name": "E2E phone"])
        guard ps == 200, let phoneToken = pb?["token"] as? String else { check(false, "phone pairing", "\(ps) \(String(describing: pb))"); return finish() }
        let phone = Phone(url: wsURL, token: phoneToken)

        // 3. approve_app_pairing refusals: the error shape
        for (what, app, dir, cb) in [("unknown app", "bogus", "~/Lunta Agent", "lunta://styrman-paired"),
                                     ("wrong callback", "lunta", "~/Lunta Agent", "evil://x"),
                                     ("bare ~", "lunta", "~", "lunta://styrman-paired"),
                                     ("not a checkout", "lunta", "~/plain", "lunta://styrman-paired"),
                                     ("~user", "lunta", "~root/x", "lunta://styrman-paired")] {
            await phone.send(["type": "approve_app_pairing", "app": app, "dir": dir, "challenge": challenge, "callback": cb])
            let m = await phone.next(["error", "app_pairing_code"])
            let shapeOK = m?["type"] as? String == "error" && m?["id"] as? String == "app-pairing" && !((m?["message"] as? String) ?? "").isEmpty
            check(shapeOK, "refused (\(what)): {type:error,id:app-pairing,message}", "\(String(describing: m))")
            if let m { print("     message: \(m["message"] ?? "")  keys: \(m.keys.sorted())") }
        }

        // 4. Allow: app_pairing_code, then its callback_url opened in Lunta
        await phone.send(["type": "approve_app_pairing", "app": "lunta", "dir": "~/Lunta Agent", "challenge": challenge, "callback": "lunta://styrman-paired"])
        guard let pc = await phone.next(["error", "app_pairing_code"]), pc["type"] as? String == "app_pairing_code",
              let cbText = pc["callback_url"] as? String, let cbURL = URL(string: cbText) else { check(false, "app_pairing_code"); return finish() }
        print("     app_pairing_code keys: \(pc.keys.sorted())")
        check(pc["dir"] as? String == canonical, "app_pairing_code dir is canonical", "\(pc["dir"] ?? "nil") vs \(canonical)")
        check(pc["dir_display"] as? String == "~/Lunta Agent", "app_pairing_code dir_display", "\(pc["dir_display"] ?? "nil")")
        let cbItems = URLComponents(url: cbURL, resolvingAgainstBaseURL: false)?.queryItems ?? []
        print("     callback_url: \(cbText.replacingOccurrences(of: #"code=[A-Z0-9]+"#, with: "code=…", options: .regularExpression))")
        check(cbItems.first { $0.name == "dir" }?.value == canonical, "callback has dir (canonical)")
        if !cbItems.contains(where: { $0.name == "dir_display" }) { note("callback_url has no dir_display (only app_pairing_code has it)") }
        let parsed = StyrmanLinks.parseCallback(cbURL)
        check(parsed != nil, "Lunta parses the callback")
        check(client.handleCallback(cbURL), "Lunta takes the callback")
        check(await until { client.connection == .connected }, "paired and connected", "\(client.connection) \(client.pairingState)")
        let p = client.pairing
        check(p?.dir == canonical, "pairing dir from the answer", "\(p?.dir ?? "nil")")
        // the callback has no dir_display, so Lunta shortens the path against its own home. This driver keeps the
        // real HOME (for its Keychain item) while the folder is in the test daemon's HOME, so here it is shown whole.
        let shown = canonical.hasPrefix(NSHomeDirectory() + "/") ? "~/Lunta Agent" : canonical
        check(p?.displayDir == shown, "pairing shows the folder", "\(p?.displayDir ?? "nil") vs \(shown)")
        check(p?.id?.isEmpty == false, "pairing id kept")
        check(p?.allowedAgents == [.claude, .codex], "agents claude, codex", "\(p?.agents ?? [])")
        check(client.features.contains("files") && client.features.contains("start"), "hello features", "\(client.features)")
        check(StyrmanKeychain.load()?.hasPrefix("sa1.") == true, "token in the (test) Keychain")

        // the used code again: 403 and Lunta's words for it
        if let parsed, let url = StyrmanLinks.pairURL(parsed.mac) {
            let (s, _, d) = await post(url, ["code": parsed.code, "verifier": "x".padding(toLength: 43, withPad: "x", startingAt: 0)])
            check(s == 403, "a used code: 403", "\(s)")
            print("     403 body: \(String(decoding: d, as: UTF8.self)) -> \(StyrmanPairFailure.message(status: s, body: d))")
        }
        // a code for a folder that isn't a checkout, from the terminal
        let (_, bad, _) = run(["pair", "--app", "lunta", "--dir", "~/plain", "--json"])
        print("     styr pair --app for ~/plain: \(bad.trimmingCharacters(in: .whitespacesAndNewlines))")
        let (_, good, _) = run(["pair", "--app", "lunta", "--dir", "~/Lunta Agent", "--json"])
        if let g = json(good) { print("     styr pair --app --json keys: \(g.keys.sorted())"); if g["dir_display"] == nil { note("styr pair --app --json has no dir_display (the text output shows it)") } }

        // 5. Sessions in the folder (from hooks, as the agent would make them) and one outside
        _ = hook("e2e-1", canonical, "SessionStart", ["source": "startup"])
        _ = hook("e2e-1", canonical, "UserPromptSubmit", ["prompt": "/styr"])
        _ = hook("e2e-1", canonical, "UserPromptSubmit", ["prompt": "Find papers on sleep"])
        let other = (home as NSString).appendingPathComponent("other")
        _ = hook("e2e-2", other, "SessionStart", ["source": "startup"])
        _ = hook("e2e-2", other, "UserPromptSubmit", ["prompt": "/styr"])
        client.refresh()
        check(await until { !client.sessions.isEmpty }, "list shows the folder's session", "\(client.sessions)")
        check(client.sessions.count == 1, "only the folder's session (not ~/other)", "\(client.sessions.map(\.id))")
        guard let session = client.sessions.first?.id else { return finish() }
        print("     session: \(client.sessions[0])")
        client.watch(session)
        check(await until { client.transcripts[session]?.items.contains { if case .user(_, let t, _) = $0 { return t.contains("sleep") } else { return false } } == true },
              "history: the user's message", "\(client.transcripts[session]?.items ?? [])")

        // an approval, answered from Lunta
        let (_, _, waiting) = hook("e2e-1", canonical, "PermissionRequest", ["tool_name": "Bash", "tool_input": ["command": "ls drafts"]], wait: false)
        check(await until(10) { client.transcripts[session]?.openRequests.isEmpty == false }, "an approval card", "\(client.transcripts[session]?.items ?? [])")
        if let req = client.transcripts[session]?.openRequests.first {
            if case let .approval(_, title, detail, choices, _)? = client.transcripts[session]?.items.last(where: { $0.id == "r:" + req }) {
                print("     approval: \(title) | \(detail ?? "") | \(choices.map(\.label))")
                check(!choices.isEmpty, "the approval has choices")
            }
            client.answer(req, in: session, .allow)
            check(await until(10) { client.transcripts[session]?.openRequests.isEmpty == true }, "resolved after Allow")
            let deadline = Date().addingTimeInterval(10)
            while waiting.isRunning, Date() < deadline { try? await Task.sleep(for: .milliseconds(100)) }
            check(!waiting.isRunning, "the agent's hook got the answer")
            if waiting.isRunning { waiting.terminate() }
        }
        // a reply and an assistant message
        client.send("Use the PDF too", to: session)
        try? await Task.sleep(for: .seconds(1))
        if let n = client.notice { print("     after send: notice \(n)") }
        _ = hook("e2e-1", canonical, "Stop", ["last_assistant_message": "Two papers: lunta://open?id=P1"])
        _ = await until(4) { client.transcripts[session]?.items.contains { if case .assistant = $0 { return true } else { return false } } == true }
        print("     transcript: \(client.transcripts[session]?.items.map(\.id) ?? [])")

        // 6. start: this daemon launches nothing (STYR_NO_LAUNCH), so it is refused; how it is said
        client.notice = nil
        _ = client.start(.claude, prompt: "Summarize the new papers")
        _ = await until(6) { client.notice != nil || client.startedSession != nil }
        print("     start (no launching): notice \(client.notice ?? "nil"), started \(String(describing: client.startedSession))")
        check(client.notice != nil || client.startedSession != nil, "start answered")

        // 7. Revoke on the Mac: Lunta forgets the pairing at once
        let id = client.pairing?.id ?? ""
        // run-e2e.sh runs the revoke (styrd refuses it from this driver, which it counts as the hooks' agent)
        let dir = env["E2E_DIR"] ?? ""
        try? String(id.suffix(8)).write(toFile: dir + "/revoke-id", atomically: true, encoding: .utf8)
        _ = await until(15) { FileManager.default.fileExists(atPath: dir + "/revoke-rc") }
        let rc = (try? String(contentsOfFile: dir + "/revoke-rc", encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines)
        let rout = (try? String(contentsOfFile: dir + "/revoke-out.txt", encoding: .utf8)) ?? ""
        check(rc == "0", "styr devices revoke <end of the id> (from the script)", "rc \(rc ?? "none"): \(rout)")
        check(await until(15) { client.pairing == nil }, "revoked: Lunta unpaired", "\(client.connection)")
        if case .failed(let why) = client.pairingState { print("     says: \(why)") }
        check(StyrmanKeychain.load() == nil, "revoked: token gone from the Keychain")
        check(client.sessions.isEmpty && client.transcripts.isEmpty, "revoked: nothing left of the sessions")
        finish()
    }

    @MainActor static func finish() {
        StyrmanKeychain.delete()
        UserDefaults.standard.removePersistentDomain(forName: Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName)
        for n in notes { print("NOTE \(n)") }
        print(failures == 0 ? "e2e all passed" : "e2e \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
