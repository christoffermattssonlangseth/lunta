import Foundation

/// The details the reading view's title page shows (TitlePage.swift, titlePageJS): the library's
/// title, authors, journal, date and DOI, as the JSON object the page script takes. Foundation
/// only, so the test driver (apple/titlepage-tests) can compile it on its own. The same object as
/// desktop/src/titlepage.ts and android TitlePage.kt make.
enum TitlePageDetails {
    /// A JSON object literal (keys sorted, no escaped slashes), trimmed, empty author names left
    /// out. Empty fields stay in as "": the page then keeps what is written for them. nil only if
    /// it can't be encoded.
    static func json(title: String, authors: [String], journal: String, date: String, doi: String) -> String? {
        let t = { (s: String) in s.trimmingCharacters(in: .whitespacesAndNewlines) }
        let obj: [String: Any] = [
            "title": t(title),
            "authors": authors.map(t).filter { !$0.isEmpty },
            "journal": t(journal),
            "date": t(date),
            "doi": t(doi),
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: obj, options: [.sortedKeys, .withoutEscapingSlashes]),
              var s = String(data: data, encoding: .utf8) else { return nil }
        // given to evaluateJavaScript as a literal: line and paragraph separators escaped, as older
        // engines don't take them in a string
        s = s.replacingOccurrences(of: "\u{2028}", with: "\\u2028").replacingOccurrences(of: "\u{2029}", with: "\\u2029")
        return s
    }
}
