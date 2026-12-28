// Test driver for apple/Mac/ExtensionPairing.swift (compiled with it by extension-pairing-swift.test.js):
// pairing with the code shown, the key on requests, Origin and Host, wrong codes, Unpair.
import Foundation
import SwiftUI

extension Color { static let luntaTeal = Color.teal }

func fail(_ r: Result<(key: String, paired: ExtensionPairing.Paired), ExtensionPairing.PairError>) -> ExtensionPairing.PairError? {
    if case .failure(let e) = r { return e }
    return nil
}

func expect(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { print("FAIL line \(line): \(what)"); exit(1) }
}

@main
struct PairingDriver {
    @MainActor static func main() {
        let defaults = UserDefaults(suiteName: "lunta-pairing-test-\(UUID().uuidString)")!
        let p = ExtensionPairing(store: defaults)
        let h = { (extra: [String: String]) -> [String: String] in
            ["host": "127.0.0.1:47480", "origin": "chrome-extension://abc"].merging(extra) { $1 }
        }
        // not paired: the old header alone gets 401 {pair}
        let refused = p.gate(method: "GET", path: "/status", headers: h(["x-margins-client": "extension"]), port: 47480)
        expect(refused?.0 == 401 && refused?.1["pair"] as? Bool == true, "401 pair before pairing")
        expect(p.gate(method: "POST", path: "/cite/bibliography", headers: ["host": "127.0.0.1:47480", "x-margins-client": "extension"], port: 47480)?.0 == 401, "Google Docs citing too")
        // pairing needs no key, but the extension's Origin and this Host
        expect(p.gate(method: "POST", path: "/pair/begin", headers: h([:]), port: 47480) == nil, "pair/begin open")
        expect(p.gate(method: "POST", path: "/pair", headers: ["host": "127.0.0.1:47480", "origin": "https://evil.example"], port: 47480)?.0 == 403, "web page refused")
        expect(p.gate(method: "POST", path: "/pair", headers: ["host": "evil.example:47480"], port: 47480)?.0 == 403, "rebound Host refused")
        expect(p.gate(method: "OPTIONS", path: "/save", headers: ["host": "127.0.0.1:47480", "origin": "null"], port: 47480)?.0 == 403, "null origin refused")
        // codes
        expect(fail(p.finish(code: "123456", browser: "Chrome", origin: "")) == .noCode, "no code shown")
        let shown = p.begin(browser: "Chrome", byUser: false)!
        expect(shown.code.count == 6 && shown.browser == "Chrome", "a 6-digit code")
        expect(p.begin(byUser: false)?.code == shown.code, "the same code while shown")
        let wrong = shown.code == "000000" ? "111111" : "000000"
        expect(fail(p.finish(code: wrong, browser: "Chrome", origin: "")) == .wrong(left: 4), "wrong code")
        guard case .success(let (key, paired)) = p.finish(code: String(shown.code.prefix(3)) + " " + String(shown.code.suffix(3)), browser: "Chrome", origin: "chrome-extension://abc") else {
            expect(false, "pairs"); return
        }
        expect(key.count == 64 && paired.keyHash != key && paired.origin == "chrome-extension://abc", "key and digest")
        expect(p.shown == nil && p.lastPaired == "Chrome", "code used once")
        expect(p.gate(method: "GET", path: "/status", headers: h(["x-lunta-key": key]), port: 47480) == nil, "key works")
        expect(p.gate(method: "GET", path: "/status", headers: ["host": "localhost:47480", "x-lunta-key": key], port: 47480) == nil, "no Origin with key")
        expect(p.gate(method: "GET", path: "/status", headers: h(["x-lunta-key": key, "origin": "chrome-extension://zzz"]), port: 47480)?.0 == 401, "another extension")
        expect(p.gate(method: "GET", path: "/status", headers: h(["x-lunta-key": String(key.dropLast()) + "0"]), port: 47480)?.0 == 401, "wrong key")
        expect(p.gate(method: "GET", path: "/status", headers: ["x-lunta-key": key], port: 47480)?.0 == 403, "no Host")
        // kept: a new instance (the app restarted) knows the pairing
        let again = ExtensionPairing(store: defaults)
        expect(again.check(key: key, origin: "") != nil, "kept in the settings")
        // too many wrong codes
        let c2 = again.begin(browser: "Firefox", byUser: false)!.code
        let w2 = c2 == "000000" ? "111111" : "000000"
        for _ in 0..<4 { _ = again.finish(code: w2, browser: "Firefox", origin: "") }
        expect(fail(again.finish(code: w2, browser: "Firefox", origin: "")) == .tooMany, "too many")
        expect(fail(again.finish(code: c2, browser: "Firefox", origin: "")) == .noCode, "gone after too many")
        // the extension (a program guessing) can't have another code shown; the app's own button can
        expect(again.begin(browser: "Firefox", byUser: false) == nil, "locked")
        expect(again.begin(byUser: true) != nil && again.begin(byUser: false) != nil, "unlocked by the user")
        again.cancel()
        // a code runs out
        let c3 = again.begin(now: Date().addingTimeInterval(-11 * 60))!.code
        expect(fail(again.finish(code: c3, browser: "Firefox", origin: "")) == .noCode, "ran out")
        // Origin and Host rules
        expect(ExtensionPairing.originAllowed(paired: "safari-web-extension://A", sent: "safari-web-extension://B"), "Safari's id changes")
        expect(!ExtensionPairing.originAllowed(paired: "moz-extension://a", sent: "moz-extension://b"), "Firefox's doesn't")
        expect(ExtensionPairing.hostAllowed("127.0.0.1", port: 47480) && !ExtensionPairing.hostAllowed("127.0.0.1:47481", port: 47480), "port")
        expect(!ExtensionPairing.hostAllowed("127.0.0.1.evil.example:47480", port: 47480), "name")
        // Unpair
        again.unpair(paired.id)
        expect(again.check(key: key, origin: "") == nil && ExtensionPairing(store: defaults).paired.isEmpty, "unpaired")
        print("OK")
    }
}
