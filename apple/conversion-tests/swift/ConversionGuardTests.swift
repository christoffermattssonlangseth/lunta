// Test driver for apple/Shared/ConversionGuard.swift (run by conversion-guard.test.js).
// A new ConversionGuard on the same file stands for the next launch; not calling end stands for a crash.
import Foundation

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(got), want \(want)"); failures += 1 }
}

@main
struct Main {
    static func main() {
        let dir = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        let file = dir.appendingPathComponent("converting.json")

        // nothing written yet
        var g = ConversionGuard(file: file)
        check(g.current, ConversionGuard.State(), "a first launch: nothing marked")

        // made, and made not: nothing left over
        g.begin("a"); g.end("a")
        g.begin("b"); g.end("b")
        check(ConversionGuard(file: file).current, ConversionGuard.State(), "finished conversions leave nothing")

        // the app stops while six are made at once: all six are suspects, none marked yet
        g = ConversionGuard(file: file)
        for id in ["p1", "p2", "p3", "p4", "p5", "p6"] { g.begin(id) }
        g.end("p2")   // (one finished before the crash)
        g = ConversionGuard(file: file)
        check(g.suspects, ["p1", "p3", "p4", "p5", "p6"], "several left over: suspects")
        check(g.stoppedApp("p1"), false, "a suspect isn't marked")
        check(g.current.inFlight, [], "left-over ids are settled at launch")

        // made one at a time: p1 is fine, p3 stops the app again
        g.begin("p1"); g.end("p1")
        g.begin("p3")
        g = ConversionGuard(file: file)
        check(g.stoppedApp("p3"), true, "the one being made alone is marked")
        check(g.suspects, ["p4", "p5", "p6"], "the rest stay suspects; p1 and p3 aren't")
        check(g.stoppedApp("p1"), false, "a suspect that was made is cleared")

        // the remaining suspects made
        for id in ["p4", "p5", "p6"] { g.begin(id); g.end(id) }
        check(ConversionGuard(file: file).suspects, [], "suspects made: none left")
        check(ConversionGuard(file: file).stoppedApp("p3"), true, "the mark is kept across launches")

        // trying again by hand: a crash keeps it marked, an ordinary end clears it
        g = ConversionGuard(file: file)
        g.begin("p3")
        g = ConversionGuard(file: file)
        check(g.stoppedApp("p3"), true, "stopped again by hand: still marked")
        g.begin("p3"); g.end("p3")
        check(g.stoppedApp("p3"), false, "made (or failed) by hand: cleared")
        check(ConversionGuard(file: file).stoppedApp("p3"), false, "cleared in the file too")

        // quitting while reading views are made isn't a crash
        g = ConversionGuard(file: file)
        g.begin("q1"); g.begin("q2")
        g.quitting()
        g = ConversionGuard(file: file)
        check(g.current, ConversionGuard.State(), "a quit leaves no suspects")
        g.begin("q1")
        g.quitting()
        check(ConversionGuard(file: file).stoppedApp("q1"), false, "a quit with one being made doesn't mark it")

        // the same paper made twice at once (a hand retry during the automatic pass): one end keeps it in flight
        g = ConversionGuard(file: file)
        g.begin("d"); g.begin("d"); g.end("d")
        check(g.current.inFlight, ["d"], "still being made once")
        g.end("d")
        check(g.current.inFlight, [], "then done")

        // a marked paper left over with others doesn't become a suspect again
        // a lone paper left over may not be the cause (iOS ended the app, Force Quit): tried once more alone first
        g = ConversionGuard(file: file)
        g.begin("x")
        g = ConversionGuard(file: file)
        check(g.stoppedApp("x"), false, "one left over once: not marked yet")
        check(g.suspects, ["x"], "one left over once: a suspect")
        g.begin("x")
        g = ConversionGuard(file: file)
        check(g.stoppedApp("x"), true, "a suspect made alone stops the app again: marked")
        g.begin("x"); g.begin("y")
        g = ConversionGuard(file: file)
        check(g.stoppedApp("x"), true, "still marked")
        check(g.suspects, ["y"], "only the other is a suspect")

        // an unreadable file: started afresh
        try? Data("not json".utf8).write(to: file)
        check(ConversionGuard(file: file).current, ConversionGuard.State(), "a damaged file is ignored")

        print(failures == 0 ? "all passed" : "\(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
