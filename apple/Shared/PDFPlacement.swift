import Foundation
import PDFKit

/// Finds a highlight's passage in a PDF's text: the pages and the ranges of their text it covers.
/// The PDF view draws highlights where this finds them (PDFHighlighter), and an annotated copy of
/// the PDF (AnnotatedPDF.swift) writes them there; it uses PDFKit only, so it works off the main
/// thread on a document no view shows, and pdf-tests/ can compile it on its own. It keeps the
/// pages' text it has read, for the next passage of the same document: one placer per document,
/// used from one thread at a time.
final class PDFTextPlacer {
    /// What a highlight stores of its passage (Annotation's quote, prefix, suffix and spans).
    struct Passage {
        var quote: String
        var prefix = ""
        var suffix = ""
        /// Annotation.spans: JSON `[[page, start, length], …]`, "" when it has none.
        var spans = ""
        /// Where it was made in the PDF (PDFHighlighter.selection()'s `start`); nil for a
        /// highlight made in the reading view.
        var near: Int?
    }

    let document: PDFDocument
    private var pageText: [Int: (norm: NSString, map: [Int])] = [:]
    private var docText: (norm: NSString, starts: [Int])?
    private var pageCount: [Int: Int] = [:]

    init(_ document: PDFDocument) { self.document = document }
    private var doc: PDFDocument { document }

    /// The parts of the passage, a page and the range in its text for each page it covers.
    /// Empty: not in this PDF.
    func place(_ a: Passage) -> [(PDFPage, NSRange)] {
        spans(a) ?? locate(a)
    }

    private func text(_ i: Int) -> (norm: NSString, map: [Int])? {
        if let t = pageText[i] { return t }
        guard let s = doc.page(at: i)?.string else { return nil }
        let t = Self.normalize(s as NSString)
        pageText[i] = t
        return t
    }

    /// The pages and ranges the highlight was made over in the PDF (Annotation.spans), if they
    /// still hold its quote: another version of the PDF (or a quote changed since) has other text
    /// there, and the highlight is then found by its quote.
    private func spans(_ a: Passage) -> [(PDFPage, NSRange)]? {
        guard !a.spans.isEmpty, let d = a.spans.data(using: .utf8),
              let list = try? JSONDecoder().decode([[Int]].self, from: d), !list.isEmpty else { return nil }
        var out: [(PDFPage, NSRange)] = [], covered = ""
        for s in list {
            guard s.count == 3, s[0] >= 0, s[0] < doc.pageCount, s[1] >= 0, s[2] > 0, let page = doc.page(at: s[0]) else { return nil }
            let str = (page.string ?? "") as NSString
            guard s[1] + s[2] <= str.length else { return nil }
            let r = NSRange(location: s[1], length: s[2])
            covered += str.substring(with: r)
            out.append((page, r))
        }
        let want = Self.normalize(a.quote as NSString).norm as String
        let got = Self.normalize(covered as NSString).norm as String
        return !want.isEmpty && want.caseInsensitiveCompare(got) == .orderedSame ? out : nil
    }

    /// The text of all the pages, normalized, one after the other, and where each page's starts in
    /// it: a quote is looked for in the whole, so one that runs over a page break is found.
    private func documentText() -> (norm: NSString, starts: [Int]) {
        if let t = docText { return t }
        let all = NSMutableString()
        var starts: [Int] = []
        for i in 0..<doc.pageCount {
            starts.append(all.length)
            if let t = text(i) { all.append(t.norm as String) }
        }
        docText = (all, starts)
        return (all, starts)
    }

    /// A passage without spans (made in the reading view, or in the PDF by an earlier version):
    /// found by its quote. Of the places the quote is, the one whose text before and after match
    /// the highlight's best, then (a highlight made in the PDF) the one nearest where it was made.
    private func locate(_ a: Passage) -> [(PDFPage, NSRange)] {
        var quote = Self.normalize(a.quote as NSString).norm as String
        quote = quote.trimmingCharacters(in: .whitespaces)
        guard quote.count >= 3 else { return [] }
        let before = String((Self.normalize(a.prefix as NSString).norm as String).suffix(16)).lowercased()
        let after = String((Self.normalize(a.suffix as NSString).norm as String).prefix(16)).lowercased()
        // where it was made, as PDFHighlighter.selection() counts (a reading view's offset is another text's)
        let near = a.near
        let (all, starts) = documentText()
        // a long quote may not match whole (the reading view's text of it, a page's header in the middle): its start
        let candidates = quote.count > 140 ? [quote, String(quote.prefix(100))] : [quote]
        for q in candidates {
            var best: (NSRange, Int, Int)?   // range in the whole text, score, distance from where it was made
            var from = 0
            while from < all.length {
                let r = all.range(of: q, options: [.caseInsensitive], range: NSRange(location: from, length: all.length - from))
                if r.location == NSNotFound { break }
                var score = 1
                if !before.isEmpty {
                    let start = max(0, r.location - before.count - 2)
                    if all.substring(with: NSRange(location: start, length: r.location - start)).lowercased().hasSuffix(before) { score += 2 }
                }
                if !after.isEmpty, q.count == quote.count {
                    let end = r.location + r.length
                    if all.substring(with: NSRange(location: end, length: min(after.count + 2, all.length - end))).lowercased().hasPrefix(after) { score += 2 }
                }
                let distance = near.map { abs(rawOffset(all: r.location, starts: starts) - $0) } ?? 0
                if best == nil || score > best!.1 || (score == best!.1 && distance < best!.2) { best = (r, score, distance) }
                from = r.location + max(1, r.length)
            }
            if let (r, _, _) = best { return parts(r, starts: starts) }
        }
        return []
    }

    /// A range of the whole normalized text as a range on each page it covers.
    private func parts(_ r: NSRange, starts: [Int]) -> [(PDFPage, NSRange)] {
        var out: [(PDFPage, NSRange)] = []
        for i in 0..<starts.count {
            guard let t = text(i), let page = doc.page(at: i) else { continue }
            let lo = max(r.location, starts[i]), hi = min(r.location + r.length, starts[i] + t.norm.length)
            guard lo < hi else { continue }
            let start = t.map[lo - starts[i]], end = t.map[hi - 1 - starts[i]] + 1
            out.append((page, NSRange(location: start, length: end - start)))
        }
        return out
    }

    /// A place in the whole normalized text as PDFHighlighter.selection() gives a highlight's
    /// `position` (the characters of the pages before, then the offset on its page).
    private func rawOffset(all at: Int, starts: [Int]) -> Int {
        guard let i = starts.lastIndex(where: { $0 <= at }), let t = text(i) else { return 0 }
        var n = 0
        for k in 0..<i { n += pageCharacters(k) }
        return n + (at - starts[i] < t.map.count ? t.map[at - starts[i]] : 0)
    }

    private func pageCharacters(_ i: Int) -> Int {
        if let n = pageCount[i] { return n }
        let n = doc.page(at: i)?.string?.count ?? 0
        pageCount[i] = n
        return n
    }

    /// The text with all whitespace left out (the reading view and the PDF space things differently:
    /// "( Figure 4C )" vs "(Figure 4C)"), words broken across lines ("tran-\nscription") joined,
    /// ligatures spelled out and look-alike characters folded (µ/μ, curly quotes, dashes). `map`
    /// gives, for each unit of the result, its index in the original text.
    static func normalize(_ s: NSString) -> (norm: NSString, map: [Int]) {
        var out: [unichar] = [], map: [Int] = []
        out.reserveCapacity(s.length); map.reserveCapacity(s.length)
        let ligatures: [unichar: String] = [0xFB00: "ff", 0xFB01: "fi", 0xFB02: "fl", 0xFB03: "ffi", 0xFB04: "ffl"]
        let fold: [unichar: unichar] = [0x00B5: 0x03BC, 0x2018: 39, 0x2019: 39, 0x201C: 34, 0x201D: 34,
                                        0x2010: 45, 0x2011: 45, 0x2012: 45, 0x2013: 45, 0x2014: 45, 0x2212: 45]
        let n = s.length
        var i = 0
        func isSpace(_ c: unichar) -> Bool { c == 32 || c == 9 || c == 10 || c == 13 || c == 0xA0 || c == 0x2028 }
        while i < n {
            let c = s.character(at: i)
            if c == 0x2D || c == 0xAD {   // a hyphen at the end of a line followed by a lowercase letter
                var j = i + 1, newline = false
                while j < n, isSpace(s.character(at: j)) { if s.character(at: j) == 10 || s.character(at: j) == 13 { newline = true }; j += 1 }
                if newline, j < n, let u = UnicodeScalar(s.character(at: j)), CharacterSet.lowercaseLetters.contains(u) {
                    i = j
                    continue
                }
            }
            if isSpace(c) || c == 0x200B {
                i += 1
                continue
            }
            if let lig = ligatures[c] {
                for u in lig.utf16 { out.append(u); map.append(i) }
            } else {
                out.append(fold[c] ?? c); map.append(i)
            }
            i += 1
        }
        return (NSString(characters: out, length: out.count), map)
    }
}
