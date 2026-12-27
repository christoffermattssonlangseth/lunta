// Test driver for apple/Shared/ReaderLinks.swift (run by reader-security.test.js): where the
// reading view's links may go, and that the paper's own scripts, and frames inside it, never reach
// the app's message handlers while Lunta's scripts still do.
import AppKit
import WebKit

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(got), want \(want)"); failures += 1 }
}

// MARK: links
let d = ReaderLinks.decision
let u = { (s: String) in URL(string: s) }
check(d(u("file:///x/all.xhtml#S2"), false, true, true), .allow, "the paper's own file loads")
check(d(u("about:blank"), false, true, true), .allow, "about:blank loads")
check(d(u("https://doi.org/10.1/x"), true, true, true), .openOutside, "a tapped web link opens in the browser")
check(d(u("mailto:a@b.c"), true, true, true), .openOutside, "a tapped mail link opens in Mail")
check(d(u("https://doi.org/10.1/x"), false, true, true), .cancel, "a web address the page goes to by itself: nothing")
check(d(u("https://evil.example/"), true, false, false), .cancel, "a link in a frame inside the paper: nothing")
check(d(u("lunta://cite?doi=10.1/x"), true, true, true), .lunta, "the citation card's Add to Lunta goes to the app")
check(d(u("lunta://settings?x=1"), true, true, true), .cancel, "other lunta:// links: nothing")
check(d(u("lunta://cite?doi=10.1/x"), false, true, true), .cancel, "Add to Lunta without a tap: nothing")
for s in ["javascript:alert(1)", "x-apple.systempreferences:com.apple.preference", "styrman://new?x", "vscode://file/etc/passwd", "smb://host/share", "tel:123", "ftp://host/x"] {
    check(d(u(s), true, true, true), .cancel, "a tapped \(s) link: nothing")
}
check(d(u("data:text/html,<p>x"), true, true, true), .cancel, "data: never replaces the paper")
check(d(u("blob:file:///x"), false, true, true), .cancel, "blob: never replaces the paper")
check(d(u("data:image/png;base64,AAAA"), false, false, false), .allow, "data: inside a frame (an image) loads")
check(d(nil, true, true, true), .cancel, "no address: nothing")

// MARK: scripts and frames, in a real web view
final class Handler: NSObject, WKScriptMessageHandler {
    var got: [String] = []
    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        guard m.fromReaderPage else { got.append("(dropped from a frame: \(m.body))"); return }
        got.append("\(m.body)")
    }
}
let dir = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("lunta-reader-security-\(getpid())")
try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
let page = dir.appendingPathComponent("all.xhtml")
try! """
<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body>
<p id="p">The paper's text. <a id="a" href="x-lunta-test://open">a link</a></p>
<script>window.webkit.messageHandlers.ann.postMessage('page script'); document.getElementById('a').click();</script>
<img src="missing.png" onerror="window.webkit.messageHandlers.ann.postMessage('page onerror')"/>
<math xmlns="http://www.w3.org/1998/Math/MathML"><mi onclick="window.webkit.messageHandlers.ann.postMessage('math onclick')">x</mi></math>
<iframe src="frame.xhtml"></iframe>
</body></html>
""".write(to: page, atomically: true, encoding: .utf8)
try! """
<html xmlns="http://www.w3.org/1999/xhtml"><body><p>in a frame</p></body></html>
""".write(to: dir.appendingPathComponent("frame.xhtml"), atomically: true, encoding: .utf8)

final class Nav: NSObject, WKNavigationDelegate {
    var asked: [String] = []
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        let r = ReaderLinks.decision(url: action.request.url, linkActivated: action.navigationType == .linkActivated,
                                     fromMainFrame: action.sourceFrame.isMainFrame, intoMainFrame: action.targetFrame?.isMainFrame ?? true)
        if r != .allow { asked.append("\(action.request.url?.absoluteString ?? "") -> \(r)") }
        decisionHandler(r == .allow ? .allow : .cancel)
    }
}

func run(luntaOnly: Bool) -> (messages: [String], navigations: [String], evaluated: String) {
    let cfg = WKWebViewConfiguration()
    if luntaOnly { cfg.onlyLuntasScripts() }
    let h = Handler()
    cfg.userContentController.add(h, name: "ann")
    // Lunta's own scripts: main frame only, as the reader's are; and one in every frame (what a
    // frame inside the paper could send)
    cfg.userContentController.addUserScript(WKUserScript(source: """
    window.luntaProbe = function(){ return document.getElementById('p').textContent; };
    document.addEventListener('click', function(e){ if (e.target.id === 'p') window.webkit.messageHandlers.ann.postMessage('lunta click'); });
    window.webkit.messageHandlers.ann.postMessage('lunta script');
    setTimeout(function(){ window.webkit.messageHandlers.ann.postMessage('lunta timer'); }, 10);
    """, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
    cfg.userContentController.addUserScript(WKUserScript(source: "if (window !== window.top) window.webkit.messageHandlers.ann.postMessage('frame');", injectionTime: .atDocumentEnd, forMainFrameOnly: false))
    let v = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 300), configuration: cfg)
    let nav = Nav()
    v.navigationDelegate = nav
    v.loadFileURL(page, allowingReadAccessTo: dir)
    RunLoop.main.run(until: Date().addingTimeInterval(2))
    var evaluated = ""
    v.evaluateJavaScript("luntaProbe()") { r, _ in evaluated = r as? String ?? "" }
    v.evaluateJavaScript("document.getElementById('p').click(); 1") { _, _ in }
    RunLoop.main.run(until: Date().addingTimeInterval(1))
    return (h.got.sorted(), nav.asked, evaluated)
}

_ = NSApplication.shared
let without = run(luntaOnly: false)
print("without onlyLuntasScripts:", without.messages, without.navigations)
check(without.messages.contains("page script"), true, "(before) the paper's script reaches the app")
check(without.navigations.contains("x-lunta-test://open -> cancel"), true, "(before) the paper's script clicks a link by itself")

let with = run(luntaOnly: true)
print("with onlyLuntasScripts:", with.messages, with.navigations)
check(with.messages.filter { !$0.hasPrefix("(dropped") }, ["lunta click", "lunta script", "lunta timer"], "only Lunta's scripts reach the app (its listeners and timers work)")
check(with.messages.contains("(dropped from a frame: frame)"), true, "a frame's message is dropped")
check(with.evaluated.hasPrefix("The paper's text."), true, "evaluateJavaScript still runs")
check(with.navigations, [], "the paper clicks no link by itself")

try? FileManager.default.removeItem(at: dir)
print(failures == 0 ? "all passed" : "\(failures) failed")
exit(failures == 0 ? 0 : 1)
