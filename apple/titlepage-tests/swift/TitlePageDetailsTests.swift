// Test driver for the title page's details (TitlePageDetails in apple/Shared/TitlePageDetails.swift;
// run by titlepage-details.test.js).
import Foundation

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(String(describing: got)), want \(String(describing: want))"); failures += 1 }
}

func decode(_ s: String?) -> [String: Any]? {
    guard let s, let d = s.data(using: .utf8) else { return nil }
    return (try? JSONSerialization.jsonObject(with: d)) as? [String: Any]
}

@main
struct Main {
    static func main() {
        // trimmed, empty names left out, keys sorted, slashes as they are
        let s = TitlePageDetails.json(title: "  A corrected title ", authors: [" Ann Author", "", "  ", "Ben Author"],
                                      journal: "J Things", date: "2024-03", doi: " 10.1/x ")
        check(s, #"{"authors":["Ann Author","Ben Author"],"date":"2024-03","doi":"10.1/x","journal":"J Things","title":"A corrected title"}"#, "the object")

        // empty fields stay in as "" (the page keeps what is written for them)
        let e = decode(TitlePageDetails.json(title: "", authors: [], journal: "", date: "", doi: ""))
        check(e?["title"] as? String, "", "empty title kept as \"\"")
        check((e?["authors"] as? [String])?.count, 0, "no authors: an empty list")
        check(e?.keys.sorted(), ["authors", "date", "doi", "journal", "title"], "every key there")

        // quotes, backslashes, line breaks and line separators: escaped, and read back as they were
        let odd = "It's \"x\" \\ y\n\u{2028}z"
        let o = TitlePageDetails.json(title: odd, authors: [], journal: "", date: "", doi: "")
        check(o?.contains("\u{2028}"), false, "no raw line separator in the literal")
        check(o?.contains("\\u2028"), true, "the line separator escaped")
        check(o?.contains("\n"), false, "no raw line break in the literal")
        check(decode(o)?["title"] as? String, odd.trimmingCharacters(in: .whitespacesAndNewlines), "read back as it was")

        if failures == 0 { print("all passed") } else { print("\(failures) failed"); exit(1) }
    }
}
