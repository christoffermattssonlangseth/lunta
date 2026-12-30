// Test driver for apple/Shared/StyrmanWire.swift (run by wire.test.js): PKCE, the pairing link and its callback,
// client messages, server messages (unknown types and kinds ignored), and the transcript built from events.
import Foundation

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(got), want \(want)"); failures += 1 }
}

func event(_ json: String) -> AgentEvent? {
    if case .event(let e)? = StyrmanServerMessage.decode(json) { return e }
    return nil
}

@main
struct Main {
    static func main() {
        // PKCE: RFC 7636 appendix B
        check(StyrmanPKCE.challenge(for: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
              "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", "S256 challenge of the RFC 7636 verifier")
        let v = StyrmanPKCE.verifier()
        check(v.count, 43, "a verifier is 43 characters")
        check(v.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }, true, "a verifier is base64url")
        check(StyrmanPKCE.verifier() != v, true, "verifiers differ")
        check(StyrmanPKCE.challenge(for: v).count, 43, "a challenge is 43 characters")

        // percent-encoding and the pairing link
        check(StyrmanLinks.encode("A-z_0.9~"), "A-z_0.9~", "unreserved characters stay")
        check(StyrmanLinks.encode("/Users/me/Lunta Agent"), "%2FUsers%2Fme%2FLunta%20Agent", "path encoded")
        check(StyrmanLinks.encode("~/Lunta Agent"), "~%2FLunta%20Agent", "~/ path encoded")
        check(StyrmanLinks.encode("å&=+?#"), "%C3%A5%26%3D%2B%3F%23", "reserved and non-ASCII encoded")
        check(StyrmanLinks.pairApp(dir: "~/Lunta Agent", challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")?.absoluteString,
              "styrman://pair-app?app=lunta&dir=~%2FLunta%20Agent&challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&callback=lunta%3A%2F%2Fstyrman-paired",
              "pair-app link")
        check(StyrmanLinks.pairApp(dir: "/Users/me/Lunta Agent", challenge: "x")?.absoluteString,
              "styrman://pair-app?app=lunta&dir=%2FUsers%2Fme%2FLunta%20Agent&challenge=x&callback=lunta%3A%2F%2Fstyrman-paired",
              "pair-app link, Mac path")

        // the callback (as Styrman's callback_url writes it)
        let cb = StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?code=ABCDE23456&mac=http%3A%2F%2Fmac.tail.ts.net%3A4719&pin=AB%3Acd&dir=%2FUsers%2Fme%2FLunta%20Agent")!)
        check(cb?.code, "ABCDE23456", "callback code")
        check(cb?.mac.absoluteString, "http://mac.tail.ts.net:4719", "callback mac")
        check(cb?.pin, "ab:cd", "callback pin (lowercased)")
        check(cb?.dir, "/Users/me/Lunta Agent", "callback dir")
        check(StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?code=X&mac=http%3A%2F%2Fh%3A1")!)?.pin, nil, "no pin")
        check(StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?mac=http%3A%2F%2Fh")!), nil, "no code: refused")
        check(StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?code=X&mac=file%3A%2F%2F%2Fetc")!), nil, "file URL: refused")
        check(StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?code=X&mac=http%3A%2F%2Fu%3Ap%40h")!), nil, "credentials in mac: refused")
        check(StyrmanLinks.parseCallback(URL(string: "lunta://open?id=X")!), nil, "another link: not a callback")
        // Cancel in the Styrman app (docs/apps.md, Styrman 1ae40a4d)
        check(StyrmanLinks.callbackError(URL(string: "lunta://styrman-paired?error=refused")!), "refused", "refused: the error")
        check(StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?error=refused")!), nil, "refused: no code to trade")
        check(StyrmanLinks.callbackError(URL(string: "lunta://styrman-paired?code=X&mac=http%3A%2F%2Fh%3A1")!), nil, "a code: no error")
        check(StyrmanLinks.callbackError(URL(string: "lunta://open?error=refused")!), nil, "another link: no error")
        check(StyrmanLinks.socketURL(URL(string: "http://mac.tail.ts.net:4719")!)?.absoluteString, "ws://mac.tail.ts.net:4719/v1/app/ws", "ws URL from http")
        check(StyrmanLinks.socketURL(URL(string: "https://mac.tail.ts.net/")!)?.absoluteString, "wss://mac.tail.ts.net/v1/app/ws", "wss URL from https")
        check(StyrmanLinks.socketURL(URL(string: "wss://192.168.1.2:4720/v1/ws")!)?.absoluteString, "wss://192.168.1.2:4720/v1/app/ws", "wss URL from a ws URL")
        check(StyrmanLinks.pairURL(URL(string: "ws://mac.tail.ts.net:4719")!)?.absoluteString, "http://mac.tail.ts.net:4719/v1/app/pair", "pair URL")

        // paper links
        check(StyrmanLinks.aboutPaper(title: "A paper", id: "01ABC"), "About A paper (lunta://open?id=01ABC): ", "composer prefill")
        check(StyrmanLinks.paperLink(URL(string: "lunta://open?id=01ABC&highlight=h1")!)?.id, "01ABC", "paper link id")
        check(StyrmanLinks.paperLink(URL(string: "lunta://open?id=01ABC&highlight=h1")!)?.highlight, "h1", "paper link highlight")
        check(StyrmanLinks.paperLink(URL(string: "lunta://open?id=01ABC#x")!) == nil, true, "a fragment: not a paper link")
        check(StyrmanLinks.paperLink(URL(string: "lunta://cite?doi=1")!) == nil, true, "another lunta link: not a paper link")
        check(StyrmanLinks.displayDir("/Users/me/Lunta Agent", home: "/Users/me"), "~/Lunta Agent", "home dir shown as ~")
        check(StyrmanLinks.displayDir("/Users/other/Lunta Agent", home: "/var/mobile"), "~/Lunta Agent", "Mac dir seen from the iPhone")

        // client messages
        check(StyrmanClientMessage.hello.encoded, #"{"api":1,"type":"hello"}"#, "hello")
        check(StyrmanClientMessage.list.encoded, #"{"type":"list"}"#, "list")
        check(StyrmanClientMessage.start(agent: .codex, prompt: "Hi", id: "r1").encoded, #"{"agent":"codex","id":"r1","prompt":"Hi","type":"start"}"#, "start")
        check(StyrmanClientMessage.send(session: "S", text: "go", id: nil).encoded, #"{"session":"S","text":"go","type":"send"}"#, "send")
        check(StyrmanClientMessage.send(session: "S", text: "go", id: "m1", uploads: ["20261226-101500-paper.pdf"]).encoded,
              #"{"attachments":[{"upload":"20261226-101500-paper.pdf"}],"id":"m1","session":"S","text":"go","type":"send"}"#, "send with an upload")
        check(StyrmanClientMessage.start(agent: .claude, prompt: "Hi", id: nil, uploads: ["a.png", "b.pdf"]).encoded,
              #"{"agent":"claude","attachments":[{"upload":"a.png"},{"upload":"b.pdf"}],"prompt":"Hi","type":"start"}"#, "start with uploads")
        check(StyrmanLinks.uploadURL(URL(string: "ws://my-mac.tail.ts.net:4719")!, name: "fig 1.png")?.absoluteString,
              "http://my-mac.tail.ts.net:4719/v1/app/upload?name=fig%201.png", "upload url")
        check(StyrmanLinks.uploadURL(URL(string: "http://127.0.0.1:4719")!, name: "../../etc/x.pdf")?.absoluteString,
              "http://127.0.0.1:4719/v1/app/upload?name=x.pdf", "upload url: the name only")
        check(StyrmanLinks.uploadName(Data(#"{"upload":"20261226-101500-paper.pdf"}"#.utf8)), "20261226-101500-paper.pdf", "upload answer")
        check(StyrmanLinks.uploadName(Data(#"{"error":"no"}"#.utf8)) == nil, true, "upload error: no name")

        // attached files
        let sentWithFiles = "Use the PDF too\n\nAttached files:\n- /Users/me/Library/Styrman/uploads/20261226-101500-paper.pdf\n- /x/20261226-101501-fig.png"
        check(AgentAttachedFiles.split(sentWithFiles)?.text, "Use the PDF too", "attached: the text")
        check(AgentAttachedFiles.split(sentWithFiles)?.files ?? [], ["paper.pdf", "fig.png"], "attached: the names")
        check(AgentAttachedFiles.split("Just words") == nil, true, "no files")
        check(AgentAttachedFiles.compose("Look", names: ["fig.png"]), "Look\n\nAttached files:\n- fig.png", "compose")
        check(AgentAttachedFiles.split(AgentAttachedFiles.compose("", names: ["fig.png"]))?.files ?? [], ["fig.png"], "files only")
        var withFiles = AgentTranscript()
        withFiles.addLocalPrompt(AgentAttachedFiles.compose("Use the PDF too", names: ["paper.pdf"]))
        withFiles.apply(AgentEvent(session: "S", seq: 1, atMs: 0, kind: .message(role: "user", text: sentWithFiles, message: nil)))
        check(withFiles.items.count, 1, "a prompt with files: its echo replaces it")
        check(StyrmanClientMessage.answer(request: "R", decision: .deny, note: "no", answers: nil, session: "S").encoded,
              #"{"decision":"deny","note":"no","request":"R","session":"S","type":"answer"}"#, "answer deny")
        check(StyrmanClientMessage.answer(request: "R", decision: .allow, note: nil, answers: ["Which?": .label("A")], session: nil).encoded,
              #"{"answers":{"Which?":"A"},"decision":"allow","request":"R","type":"answer"}"#, "answer a question")
        check(StyrmanClientMessage.stop(session: "S").encoded, #"{"session":"S","type":"stop"}"#, "stop")
        check(StyrmanClientMessage.subscribe(session: "S", afterSeq: 12).encoded, #"{"after_seq":12,"session":"S","type":"subscribe"}"#, "subscribe after seq")
        check(StyrmanClientMessage.subscribe(session: "S", afterSeq: 0).encoded, #"{"session":"S","type":"subscribe"}"#, "subscribe from the start")

        // server messages
        check(StyrmanServerMessage.decode(#"{"type":"hello","api":1,"features":["list","start"],"app":"lunta","dir":"/Users/me/Lunta Agent","agents":["claude","codex"],"host":"Studio","later":true}"#),
              .hello(api: 1, features: ["list", "start"], host: "Studio", dir: "/Users/me/Lunta Agent", agents: ["claude", "codex"]), "hello (unknown field ignored)")
        check(StyrmanServerMessage.decode(#"{"type":"sessions","sessions":[{"id":"S1","agent":"claude","title":"Reading list","status":"working","updated":1798286377006,"last_seq":9},{"id":"S2","agent":"codex","status":"done","updated":5},{"agent":"claude"}]}"#),
              .sessions([AgentSession(id: "S1", agent: "claude", title: "Reading list", status: "working", updated: 1798286377006, lastSeq: 9),
                         AgentSession(id: "S2", agent: "codex", title: nil, status: "done", updated: 5, lastSeq: 0)]),
              "sessions (one without an id dropped)")
        check(StyrmanServerMessage.decode(#"{"type":"started","session":"S3","id":"r1"}"#), .started(session: "S3", id: "r1"), "started")
        check(StyrmanServerMessage.decode(#"{"type":"queued","message":"waits for usage"}"#), .queued(message: "waits for usage", id: nil), "queued")
        check(StyrmanServerMessage.decode(#"{"type":"sent","session":"S","queued":true}"#), .sent(session: "S", queued: true, id: nil), "sent")
        check(StyrmanServerMessage.decode(#"{"type":"subscribed","session":"S","last_seq":40}"#), .subscribed(session: "S", lastSeq: 40), "subscribed")
        check(StyrmanServerMessage.decode(#"{"type":"error","code":"denied","message":"Not allowed"}"#), .error(code: "denied", message: "Not allowed", id: nil), "error")
        check(StyrmanServerMessage.decode(#"{"type":"brand_new","x":1}"#), .unknown("brand_new"), "unknown type: ignored")
        check(StyrmanServerMessage.decode("not json"), nil, "not JSON")
        check(StyrmanServerMessage.decode(#"[1,2]"#), nil, "not an object")
        check(event(#"{"type":"event","session":"S","seq":3,"at_ms":7,"kind":"text_delta","message":"M1","text":"Hel"}"#),
              AgentEvent(session: "S", seq: 3, atMs: 7, kind: .textDelta(message: "M1", text: "Hel")), "text_delta")
        check(event(#"{"type":"event","session":"S","seq":4,"at_ms":7,"kind":"approval","request":"R1","title":"Run git status","detail":"git status","choices":[{"decision":"allow","label":"Yes"},{"decision":"deny","label":"No"},{"decision":"maybe","label":"?"}]}"#)?.kind,
              .approval(request: "R1", title: "Run git status", detail: "git status", choices: [AgentChoice(decision: .allow, label: "Yes"), AgentChoice(decision: .deny, label: "No")]),
              "approval (an unknown decision dropped)")
        check(event(#"{"type":"event","session":"S","seq":5,"at_ms":7,"kind":"question","request":"R2","title":"Ask","questions":[{"question":"Which?","header":"Pick","options":[{"label":"A","description":"first"},{"label":"B"}],"multiSelect":true}]}"#)?.kind,
              .question(request: "R2", title: "Ask", questions: [AgentQuestion(question: "Which?", header: "Pick", options: [.init(label: "A", description: "first"), .init(label: "B", description: nil)], multiSelect: true)]),
              "question")
        check(event(#"{"type":"event","session":"S","seq":6,"at_ms":7,"kind":"hologram","beam":1}"#)?.kind, .unknown("hologram"), "unknown kind: kept as unknown")
        check(event(#"{"type":"event","session":"S","kind":"tool"}"#), nil, "an event without a seq: dropped")

        // the transcript
        var t = AgentTranscript()
        t.addLocalPrompt("Find papers")
        check(t.running, true, "a sent prompt runs")
        let events = [
            #"{"type":"event","session":"S","seq":1,"at_ms":1,"kind":"status","status":"started"}"#,
            #"{"type":"event","session":"S","seq":2,"at_ms":1,"kind":"message","role":"user","text":"Find papers"}"#,
            #"{"type":"event","session":"S","seq":3,"at_ms":1,"kind":"tool","call":"C1","title":"Search papers","status":"pending"}"#,
            #"{"type":"event","session":"S","seq":4,"at_ms":1,"kind":"tool","call":"C1","title":"Search papers","status":"completed"}"#,
            #"{"type":"event","session":"S","seq":5,"at_ms":1,"kind":"text_delta","message":"M1","text":"Two "}"#,
            #"{"type":"event","session":"S","seq":6,"at_ms":1,"kind":"text_delta","message":"M1","text":"papers"}"#,
            #"{"type":"event","session":"S","seq":7,"at_ms":1,"kind":"approval","request":"R1","title":"Tag papers","choices":[{"decision":"allow","label":"Allow"}]}"#,
            #"{"type":"event","session":"S","seq":8,"at_ms":1,"kind":"resolved","request":"R1","outcome":"allow"}"#,
            #"{"type":"event","session":"S","seq":9,"at_ms":1,"kind":"something_new"}"#,
            #"{"type":"event","session":"S","seq":10,"at_ms":1,"kind":"message","role":"assistant","text":"Two papers: [A](lunta://open?id=P1)","message":"M1"}"#,
        ]
        for e in events { if let e = event(e) { t.apply(e) } }
        check(t.items.count, 4, "user, one tool row, one message, one approval")
        check(t.items.first, .user(id: "u:2", text: "Find papers", local: false), "the echo replaces the local prompt")
        check(t.items[1], .tool(id: "t:C1", title: "Search papers", status: "completed"), "a tool row updated in place")
        check(t.items[2], .assistant(id: "m:M1", text: "Two papers: [A](lunta://open?id=P1)", final: true), "deltas appended, the message finalises")
        check(t.openRequests, [], "the approval was resolved")
        check(t.lastSeq, 10, "last seq (an unknown kind still counts)")
        check(t.running, true, "running until turn_end")
        // a resubscribe after a reconnect sends some of it again
        check(t.apply(event(events[5])!), false, "an event seen before: dropped")
        check(t.items.count, 4, "nothing doubled")
        t.apply(event(#"{"type":"event","session":"S","seq":11,"at_ms":1,"kind":"question","request":"R2","title":"Ask","questions":[]}"#)!)
        check(t.openRequests, ["R2"], "an open question")
        t.apply(event(#"{"type":"event","session":"S","seq":12,"at_ms":1,"kind":"turn_end","reason":"end_turn"}"#)!)
        check(t.running, false, "turn_end ends the spinner")
        var s = AgentTranscript()
        s.apply(event(#"{"type":"event","session":"S","seq":1,"at_ms":1,"kind":"text_delta","message":"M","text":"half"}"#)!)
        s.apply(event(#"{"type":"event","session":"S","seq":2,"at_ms":1,"kind":"turn_end","reason":"interrupted"}"#)!)
        check(s.items, [.assistant(id: "m:M", text: "half", final: true), .notice(id: "n:2", text: "Stopped.")], "interrupted: the partial text kept, said so")

        finalAPI()
        if failures > 0 { print("\(failures) failed"); exit(1) }
        print("all passed")
    }
}

/// The final API (Styrman docs/apps.md on styrman/batch1227): its own examples, recorded in fixtures/apps-v1.json,
/// and what changed from the first spec.
func finalAPI() {
    let args = CommandLine.arguments
    guard args.count > 1, let data = FileManager.default.contents(atPath: args[1]),
          let root = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
          let all = root["messages"] as? [[String: Any]] else { print("FAIL no fixture"); failures += 1; return }
    func text(_ o: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: o, options: [.sortedKeys]), as: UTF8.self)
    }
    func same(_ a: String, _ b: [String: Any]) -> Bool {
        guard let x = (try? JSONSerialization.jsonObject(with: Data(a.utf8))) as? NSDictionary else { return false }
        return x.isEqual(to: b)
    }
    func doc(_ type: String, _ nth: Int = 0, kind: String? = nil) -> [String: Any] {
        all.filter { ($0["type"] as? String) == type && (kind == nil || ($0["kind"] as? String) == kind) }[nth]
    }

    // the pairing exchange: the request and the answer as the doc writes them
    let pairReq = all[0], pairResp = all[1]
    check(same(String(decoding: try! JSONEncoder().encode(StyrmanPairRequest(code: "K7M2Q9X4RT", verifier: "<verifier>")), as: UTF8.self), pairReq),
          true, "doc: POST /v1/app/pair body")
    let r = try? JSONDecoder().decode(StyrmanPairResponse.self, from: Data(text(pairResp).utf8))
    check(r?.token, "sa1.01JH…", "doc: pair answer token")
    check(r?.dir, "/Users/me/Lunta Agent", "doc: pair answer dir")
    check(r?.agents, ["claude", "codex"], "doc: pair answer agents")
    check(r?.id, "01JH…", "doc: pair answer id (for styr devices revoke)")
    check(r?.app, "lunta", "doc: pair answer app")

    // the callback, exactly as the doc writes it, and the shape app_pairing_code's callback_url has
    let cb = StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?code=K7M2Q9X4RT&mac=http%3A%2F%2Fmy-mac.tail1234.ts.net%3A4719&pin=<sha256>".replacingOccurrences(of: "<sha256>", with: "ab12") + "&dir=%2FUsers%2Fme%2FLunta%20Agent")!)
    check(cb?.dir, "/Users/me/Lunta Agent", "doc: callback dir (canonical, absolute)")
    check(cb?.mac.absoluteString, "http://my-mac.tail1234.ts.net:4719", "doc: callback mac")
    check(StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?code=K&mac=http%3A%2F%2Fh%3A1&dir=~%2FLunta%20Agent&dir_display=~%2FLunta%20Agent")!)?.dir, nil,
          "a callback dir that isn't absolute is ignored")
    check(StyrmanLinks.parseCallback(URL(string: "lunta://styrman-paired?code=K&mac=http%3A%2F%2Fh%3A1&dir_display=~%2FLunta%20Agent")!)?.dirDisplay, "~/Lunta Agent",
          "dir_display read when the link has it")

    // dir: absolute, or exactly ~/ (the daemon expands it; a bare ~ and ~user are refused)
    check(StyrmanLinks.validPairDir("~/Lunta Agent"), true, "dir ~/Lunta Agent")
    check(StyrmanLinks.validPairDir("/Users/me/Lunta Agent"), true, "dir absolute")
    check(StyrmanLinks.validPairDir("~"), false, "dir bare ~ refused")
    check(StyrmanLinks.validPairDir("~/"), false, "dir ~/ alone refused")
    check(StyrmanLinks.validPairDir("~me/Lunta Agent"), false, "dir ~user refused")
    check(StyrmanLinks.validPairDir("Lunta Agent"), false, "dir relative refused")
    check(StyrmanLinks.pairApp(dir: "~", challenge: "x"), nil, "no pair-app link for a bare ~")

    // every app → Styrman example, as Lunta encodes it
    check(same(StyrmanClientMessage.hello.encoded, doc("hello", 0)), true, "doc: hello")
    check(same(StyrmanClientMessage.list.encoded, doc("list")), true, "doc: list")
    check(same(StyrmanClientMessage.subscribe(session: "01JH…", afterSeq: 42).encoded, doc("subscribe")), true, "doc: subscribe")
    check(same(StyrmanClientMessage.unsubscribe(session: "01JH…").encoded, doc("unsubscribe")), true, "doc: unsubscribe")
    var start = doc("start"); start["attachments"] = nil   // Lunta sends none (an empty list is the same)
    check(same(StyrmanClientMessage.start(agent: .claude, prompt: "Summarize the new papers", id: "s1").encoded, start), true, "doc: start")
    check(same(StyrmanClientMessage.answer(request: "01JR…", decision: .allow, note: nil, answers: nil, session: nil).encoded.replacingOccurrences(of: "}", with: #","id":"a1"}"#), doc("answer", 0)),
          true, "doc: answer allow (with the doc's echo id)")
    check(same(StyrmanClientMessage.answer(request: "01JR…", decision: .deny, note: "Don't touch the bibliography", answers: nil, session: nil).encoded, doc("answer", 1)), true, "doc: answer deny with a note")
    check(same(StyrmanClientMessage.answer(request: "01JR…", decision: .allow, note: nil, answers: ["Which paper?": .label("Lee 2021")], session: nil).encoded, doc("answer", 2)), true, "doc: answer a question")
    check(StyrmanClientMessage.answer(request: "R", decision: .allow, note: nil, answers: ["Which?": .labels(["A", "B"])], session: nil).encoded,
          #"{"answers":{"Which?":["A","B"]},"decision":"allow","request":"R","type":"answer"}"#, "a multiple choice answers with a list of labels")
    check(same(StyrmanClientMessage.stop(session: "01JH…").encoded, doc("stop")), true, "doc: stop")

    // every Styrman → app example decodes to what Lunta knows (none ignored as unknown)
    let helloAt = all.lastIndex { ($0["type"] as? String) == "hello" }!
    for o in all[helloAt...] {
        let m = StyrmanServerMessage.decode(text(o))
        var known = m != nil
        if case .unknown? = m { known = false }
        if case .event(let e)? = m, case .unknown = e.kind { known = false }
        check(known, true, "doc: decodes \(o["type"]!)\(o["kind"].map { " " + String(describing: $0) } ?? "")")
    }
    check(StyrmanServerMessage.decode(text(all[helloAt])), .hello(api: 1, features: ["list", "start", "send", "answer", "stop", "subscribe", "attachments", "files"],
                                                                   host: "my-mac", dir: "/Users/me/Lunta Agent", agents: ["claude", "codex"]), "doc: hello from Styrman")
    check(StyrmanServerMessage.decode(text(doc("unsubscribed"))), .unsubscribed(session: "01JH…", message: "Not allowed: that session isn't in this app's folder."), "doc: unsubscribed")
    check(StyrmanServerMessage.decode(text(doc("error"))), .error(code: "denied", message: "Not allowed: that session isn't in this app's folder.", id: "m1"), "doc: error")
    check(StyrmanServerMessage.decode(text(doc("event", kind: "file"))), .event(AgentEvent(session: "01JH…", seq: 65, atMs: 1798300001700,
          kind: .file(file: "a1b2.png", name: "plot.png", mime: "image/png", url: "/v1/app/file/01JH…/a1b2.png"))), "doc: file event")
    // the phone protocol's pairing error reads as an error, its message kept
    check(StyrmanServerMessage.decode(#"{"type":"error","id":"app-pairing","message":"Unknown app."}"#), .error(code: "failed", message: "Unknown app.", id: "app-pairing"),
          "pairing error shape {type:error,id:app-pairing,message}")
    check(StyrmanErrorBody.message(Data(#"{"type":"error","id":"app-pairing","message":"Unknown app."}"#.utf8)), "Unknown app.", "pairing error message")

    // the whole conversation from the doc's events
    var t = AgentTranscript()
    for o in all where (o["type"] as? String) == "event" { if case .event(let e)? = StyrmanServerMessage.decode(text(o)) { t.apply(e) } }
    check(t.items.map(\.id), ["m:msg_1", "t:toolu_1", "r:01JR…", "r:01JS…", "f:65"], "doc events: message, tool, approval, question, file")
    check(t.items[0], .assistant(id: "m:msg_1", text: "Reading the PDFs.", final: true), "doc events: the message replaces its delta")
    check(t.openRequests, ["01JS…"], "doc events: the approval resolved, the question open")
    check(t.running, false, "doc events: turn_end")

    // an approval with no choices: answered only on the phone
    check(event(#"{"type":"event","session":"S","seq":1,"at_ms":1,"kind":"approval","request":"R","title":"Read your mail"}"#)?.kind,
          .approval(request: "R", title: "Read your mail", detail: nil, choices: []), "approval without choices (phone only)")

    // a session update that leaves out the title keeps it
    let old = AgentSession(id: "S", agent: "claude", title: "Summarize papers", status: "waiting", updated: 1, lastSeq: 57)
    if case .session(let s)? = StyrmanServerMessage.decode(text(doc("session"))) {
        let merged = old.updated(with: AgentSession(id: "S", agent: s.agent, title: s.title, status: s.status, updated: s.updated, lastSeq: s.lastSeq))
        check(merged.title, "Summarize papers", "session update keeps the title")
        check(merged.status, "working", "session update takes the status")
        check(merged.lastSeq, 58, "session update takes the newer seq")
    } else { check(false, true, "doc: session decodes") }

    // unsubscribed, then back once list shows it
    var f = AgentFollowing()
    f.watch("S1"); f.watch("S2")
    f.lost("S1")
    check(f.following, ["S2"], "an unsubscribed session isn't resubscribed on reconnect")
    check(f.back(in: [AgentSession(id: "S2", agent: "claude", title: nil, status: "working", updated: 1, lastSeq: 0)]), [], "list without it: still out of reach")
    check(f.back(in: [AgentSession(id: "S1", agent: "claude", title: nil, status: "working", updated: 1, lastSeq: 0)]), ["S1"], "list shows it: subscribe again")
    check(f.following, ["S1", "S2"], "followed again")
    f.lost("S2"); f.unwatch("S2")
    check(f.back(in: [AgentSession(id: "S2", agent: "claude", title: nil, status: "working", updated: 1, lastSeq: 0)]), [], "closed in the panel: not resubscribed")

    // revoke and limits: what a refused socket means
    check(StyrmanSocketFailure.classify(httpStatus: 401), .revoked, "401: revoked, unpair")
    check(StyrmanSocketFailure.classify(httpStatus: 403), .revoked, "403: access gone, unpair")
    check(StyrmanSocketFailure.classify(httpStatus: 429), .rateLimited, "429: rate limited, wait")
    check(StyrmanSocketFailure.classify(httpStatus: 101), .retry, "a socket closed after the upgrade: reconnect")
    check(StyrmanSocketFailure.classify(httpStatus: nil), .retry, "no answer: reconnect")

    // pairing failures in plain words
    check(StyrmanPairFailure.message(status: 403, body: nil).contains("expired or was already used"), true, "pair 403")
    check(StyrmanPairFailure.message(status: 400, body: Data(#"{"message":"not a git checkout"}"#.utf8)).contains("not a git checkout"), true, "pair 400 keeps the reason")
    check(StyrmanPairFailure.message(status: 429, body: nil).contains("a minute"), true, "pair 429")
    check(StyrmanPairFailure.message(status: 500, body: Data(#"{"message":"disk full"}"#.utf8)), "disk full", "pair other: the server's message")

    // error codes
    for code in ["denied", "not_found", "bad_request", "rate_limited", "storage_full", "failed", "unsupported_api"] {
        check(StyrmanErrorText.text(code, "").isEmpty, false, "error text for \(code)")
    }
    check(StyrmanErrorText.text("denied", "Not allowed: viewer"), "Not allowed: viewer", "denied keeps Styrman's reason (team mode)")

    // files: only /v1/app/file/ on the paired Mac gets the token
    let mac = URL(string: "http://my-mac.tail1234.ts.net:4719")!
    check(StyrmanLinks.fileURL(mac, "/v1/app/file/01JH/a1b2.png")?.absoluteString, "http://my-mac.tail1234.ts.net:4719/v1/app/file/01JH/a1b2.png", "file URL on the Mac")
    check(StyrmanLinks.fileURL(mac, "https://elsewhere.example/v1/app/file/x"), nil, "file URL on another host: refused")
    check(StyrmanLinks.fileURL(mac, "/v1/app/ws"), nil, "another path: refused")
    check(StyrmanLinks.fileURL(mac, "/v1/app/file/../ws"), nil, "dot-dot: refused")
}
