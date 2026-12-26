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
        check(StyrmanClientMessage.answer(request: "R", decision: .deny, note: "no", answers: nil, session: "S").encoded,
              #"{"decision":"deny","note":"no","request":"R","session":"S","type":"answer"}"#, "answer deny")
        check(StyrmanClientMessage.answer(request: "R", decision: .allow, note: nil, answers: ["Which?": "A"], session: nil).encoded,
              #"{"answers":{"Which?":"A"},"decision":"allow","request":"R","type":"answer"}"#, "answer a question")
        check(StyrmanClientMessage.stop(session: "S").encoded, #"{"session":"S","type":"stop"}"#, "stop")
        check(StyrmanClientMessage.subscribe(session: "S", afterSeq: 12).encoded, #"{"after_seq":12,"session":"S","type":"subscribe"}"#, "subscribe after seq")
        check(StyrmanClientMessage.subscribe(session: "S", afterSeq: 0).encoded, #"{"session":"S","type":"subscribe"}"#, "subscribe from the start")

        // server messages
        check(StyrmanServerMessage.decode(#"{"type":"hello","api":1,"features":["list","start"],"app":"lunta","dir":"/Users/me/Lunta Agent","agents":["claude","codex"],"host":"Studio","later":true}"#),
              .hello(api: 1, features: ["list", "start"], host: "Studio", dir: "/Users/me/Lunta Agent"), "hello (unknown field ignored)")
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

        if failures > 0 { print("\(failures) failed"); exit(1) }
        print("all passed")
    }
}
