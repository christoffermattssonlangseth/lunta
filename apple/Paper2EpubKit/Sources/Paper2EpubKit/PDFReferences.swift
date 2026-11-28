import Foundation
import CoreGraphics

/// The reference list of a PDF: found from its heading, or, without one, from the entries
/// themselves, and cut into one entry per reference. The Rust converter does the same in
/// `core/src/convert/pdf/refs.rs`; the two must agree.
///
/// A heading the layout analysis missed is found when it is followed by entries: "References" in
/// the reference type (smaller than the body, so not taken for a heading), on the first line of
/// the list's first paragraph ("References 1. Hanahan D. …"), set off by an ornament ("❚
/// REFERENCES"), numbered ("6 References") or in another language ("Literatur", "Références").
/// Without any reference heading in the paper, a run of at least six paragraphs that each start
/// like a reference ("1.", "[1]", "Smith JA,", "Smith, J. A.,", "J. A. Smith,") and look like one
/// (a year, volume and pages, a DOI or web address, "et al.", initials), numbered in order or
/// sorted by author, after the first third of the text and with almost no running text in body
/// type after it, is a reference list.
///
/// Entries: in a numbered list each paragraph that starts with a number is an entry, a line that
/// starts with the next number (or a number at the hanging indent) starts the next one, and
/// anything else continues the current one (an entry broken across columns or pages); in an
/// author–year list each paragraph is an entry unless it plainly continues the one before, and a
/// paragraph holding several entries is cut where a line starts at the hanging indent or after a
/// short line that ends an entry.
///
/// A number the PDF gives as a line of its own beside its entry's first line ("10" left of
/// "Mina Y, …") goes back in front of it (`joinLabels`, before the page numbers are dropped), and
/// figures between a list's entries go after its last one, so that the list stays one list.
enum PDFReferences {
    private static func rx(_ p: String) -> NSRegularExpression { try! NSRegularExpression(pattern: p) }
    private static func has(_ r: NSRegularExpression, _ s: String) -> Bool { r.test(s) }
    private static func n(_ r: NSRegularExpression, _ s: String) -> Int {
        r.numberOfMatches(in: s, range: NSRange(location: 0, length: (s as NSString).length))
    }

    static let headingRE = rx(
        #"(?i)^(references?(\s+and\s+notes)?|references\s+cited|cited\s+references|reference\s+list|list\s+of\s+references|"#
        + #"bibliography|literature\s+cited|cited\s+literature|works\s+cited|referenzen|literatur|literaturverzeichnis|"#
        + #"références(\s+bibliographiques)?|referencias(\s+bibliográficas)?|bibliografía|bibliografia|"#
        + #"referências(\s+bibliográficas)?|riferimenti(\s+bibliografici)?|literatuur|referenser|litteratur|referanser)\s*[:.]?$"#)
    private static let ornamentRE = rx(#"^[^\p{L}\p{N}]+"#)
    private static let numberRE = rx(#"^(\d+(\.\d+)*\.?|[IVX]+\.)\s+"#)
    private static let spacedRE = rx(#"^(\p{L} )+\p{L}$"#)
    static let labelRE = rx(#"^\s*(?:\[(\d{1,4})\]|\((\d{1,4})\)\s|(\d{1,4})[.)](?:\s|$|\p{Lu}\p{Ll})|"#
        + #"(\d{1,3})\s+(?:(?:van|von|de|der|den|di|da|du|del|della|la|le|dos|das|ten|ter|el|al)\s+|d['’])*\p{Lu}[\p{L}.:])"#)
    static let authorRE = rx(
        #"^\s*(?:(?:van|von|de|der|den|di|da|du|del|la|le|dos|das|ten|ter|el|al)\s+)*\p{Lu}[\p{L}'’\-]+(?:[\s\-]\p{Lu}[\p{L}'’\-]+)?"#
        + #"(?:,\s*(?:\p{Lu}\.\s?-?){1,3}|,?\s+\p{Lu}{1,3}(?:-\p{Lu}{1,2})?(?:\s+(?:van|von|de|der|den|da|du|dos|del|la|le|ten|ter)\b)*(?:[,.:]|\s+(?:and|&)\s|\s+\((?:1[89]|20)\d{2})|,?\s+(?:\p{Lu}\.\s?-?){1,3}[,\s])"#
        + #"|^\s*(?:\p{Lu}\.\s?-?){1,3}\s*\p{Lu}[\p{L}'’\-]+(?:\s\p{Lu}[\p{L}'’\-]+)?,"#)
    private static let yearRE = rx(#"\b(1[89]|20)\d{2}[a-z]?\b"#)
    private static let yearPlaceRE = rx(#"\((1[89]|20)\d{2}[a-z]?\)|\b(1[89]|20)\d{2}[a-z]?\s*[;:]\s*\d|\b(1[89]|20)\d{2}[a-z]?\s*,\s*\d{1,4}\s*[,:(]"#)
    private static let volPagesRE = rx(#"\b\d{1,4}\s*(\([\dS\s–\-]+\))?\s*[:,]\s*[A-Za-z]?\d{1,6}\s*[–\-]\s*[A-Za-z]?\d{1,6}\b|\b\d{1,4}\s*\(\d{1,4}\)\s*:|\b(1[89]|20)\d{2},\s*\d{1,4},\s*[A-Za-z]?\d{1,6}\b"#)
    private static let linkRE = rx(#"(?i)\bdoi\b|https?://|www\.|\bpmid\b|\b10\.\d{4,9}/"#)
    private static let etAlRE = rx(#"\bet\s+al\b"#)
    private static let initialsRE = rx(#"\b\p{Lu}\.\s?(\p{Lu}\.\s?)*"#)
    private static let initials2RE = rx(#"\b\p{Lu}[\p{Ll}'’\-]+\s\p{Lu}{1,3}[,.]"#)
    private static let wordRE = rx(#"\p{L}+"#)
    private static let commonRE = rx(#"(?i)\b(we|our|was|were|is|are|this|these|that|which|have|has|had|been|showed|shown|found|suggest|suggests|however|thus|therefore|could|would|may|might|should|also|than|there)\b"#)
    private static let continuesRE = rx(#"^\s*([\p{Ll}\d(,;:.–\-&]|and\s)"#)
    private static let yearLabelRE = rx(#"^\s*\((1[89]|20)\d{2}[a-z]?\)"#)
    private static let lineEndsEntryRE = rx(#"([.)\]]|\d|\S/\S*)$"#)
    private static let authorsEndRE = rx(#"(,|&|\band)$"#)
    private static let authorsGoOnRE = rx(#"(,|&|\band)\s*$"#)
    private static let nameInitialsRE = rx(#"\p{Lu}[\p{L}'’\-]+,?\s+(?:\p{Lu}\.?\s?-?){1,3}\s*[,&]"#)
    private static let capitalRE = rx(#"^[\p{Lu}“"‘'(\[]"#)
    private static let endsRE = rx(#"[.)\]>]\s*$"#)
    private static let lineEndsRE = rx(#"[.)]$"#)
    private static let copyrightRE = rx(#"^\s*(©|\([cC]\)\s|Copyright\b)"#)

    /// A reference-list heading: "References", "REFERENCES", "6 References", "❚ REFERENCES",
    /// "R E F E R E N C E S", "Literature Cited", "References and Notes", "Literatur", "Références".
    static func isHeading(_ t: String) -> Bool { has(headingRE, headingText(t)) }

    /// A heading's words without an ornament or a number in front and without letter spacing.
    static func headingText(_ t: String) -> String {
        func strip(_ r: NSRegularExpression, _ s: String) -> String {
            r.stringByReplacingMatches(in: s, range: NSRange(location: 0, length: (s as NSString).length), withTemplate: "")
        }
        let s = strip(numberRE, strip(ornamentRE, t.trimmingCharacters(in: .whitespacesAndNewlines)))
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return has(spacedRE, s) ? s.replacingOccurrences(of: " ", with: "") : s
    }

    /// The number an entry starts with: "12.", "12.Smith", "[12]", "(12)", "12)", "12 Smith", "12 J. Smith",
    /// "12 de Boer A", "12 van der Vliet D", "12 d'Amico E" or "12 R: A Language…".
    static func label(_ t: String) -> Int? {
        let ns = t as NSString
        guard let m = labelRE.firstMatch(in: t, range: NSRange(location: 0, length: ns.length)) else { return nil }
        for i in 1...4 where m.range(at: i).location != NSNotFound { return Int(ns.substring(with: m.range(at: i))) }
        return nil
    }

    private static let bareLabelLineRE = rx(#"^\s*(\[\d{1,4}\]|\d{1,4}[.)]?)\s*$"#)
    private static let textStartRE = rx(#"^\s*[\p{L}“"‘'(]"#)

    /// An entry's number that the PDF gives as a line of its own on its entry's first row ("10" left
    /// of "Mina Y, Azodi S, …" at the hanging indent, where "9 Keegan BM, …" is one line): put back in
    /// front of that line, rather than dropped with the page numbers (and the entry run into the one
    /// before it). Also a number a tab away from its entry whose next lines start under the number
    /// (Word's "1.<tab>Valletta M, …" with the entry's other lines at the margin: a bioRxiv
    /// preprint's list was cut one line late, each entry ending with the next one's number). Not a
    /// column of line numbers (another bare number a row above or below) and not a number far from
    /// the text.
    static func joinLabels(_ lines: [PLine]) -> [PLine] {
        func bare(_ l: PLine) -> Bool { has(bareLabelLineRE, l.text) }
        var gone = Set<ObjectIdentifier>()
        for l in lines where bare(l) {
            let lb = l.bbox, size = max(l.size, 1)
            func row(_ m: PLine) -> Bool { m.page == l.page && min(m.bbox.y1, lb.y1) - max(m.bbox.y0, lb.y0) > 0.6 * min(lb.h, m.bbox.h) }
            // the entry's next line, under the number
            func under(_ m: PLine) -> Bool {
                lines.contains { k in
                    k !== l && k.page == l.page && !bare(k) && abs(k.bbox.x0 - lb.x0) < 3
                        && k.bbox.y0 > lb.y0 + 0.5 * lb.h && k.bbox.y0 - lb.y0 < 1.6 * max(lb.h, m.bbox.h)
                }
            }
            guard let m = lines.filter({ m in
                m !== l && !gone.contains(ObjectIdentifier(m)) && !bare(m) && row(m)
                    && m.bbox.x0 >= lb.x1 - 0.5 && abs(m.size - l.size) < 1 && has(textStartRE, m.text)
                    && (m.bbox.x0 - lb.x1 < 1.6 * size || (m.bbox.x0 - lb.x1 < 6 * size && authorStart(m.text) && under(m)))
            }).min(by: { $0.bbox.x0 < $1.bbox.x0 }) else { continue }
            // the text's line pitch: from its line to the next one below it in its column (or under the number)
            let text = m.bbox
            let below = lines.filter {
                $0.page == l.page && $0.bbox.y0 > text.y0 + 0.5 * text.h && (abs($0.bbox.x0 - text.x0) < 3 || (abs($0.bbox.x0 - lb.x0) < 3 && !bare($0)))
            }.map { $0.bbox.y0 - text.y0 }.min()
            let pitch = below ?? 1.2 * lb.h
            let column = lines.contains { k in
                k !== l && k.page == l.page && bare(k) && abs(k.bbox.x1 - lb.x1) < 3 && k.bbox.y0 != lb.y0 && abs(k.bbox.y0 - lb.y0) < 1.5 * pitch
            }
            if column { continue }
            let number = l.text.trimmingCharacters(in: .whitespaces)
            m.text = number + " " + m.text
            m.spans.insert(Span(text: number + " "), at: 0)
            m.bbox = m.bbox.union(lb)
            gone.insert(ObjectIdentifier(l))
        }
        return gone.isEmpty ? lines : lines.filter { !gone.contains(ObjectIdentifier($0)) }
    }

    /// Starts with an author: "Smith JA,", "Smith, J. A.,", "Smith J.A.", "van der Berg, A.", "J. A. Smith,",
    /// "Tsai H-H,", "Brink SC van den," (the particle after the initials), "Sturrock RR (1980)".
    static func authorStart(_ t: String) -> Bool { has(authorRE, t) }

    /// Starts like a reference: a number or an author.
    static func entryStart(_ t: String) -> Bool { label(t) != nil || authorStart(t) }

    /// How much a piece of text looks like a reference: a year, a year in brackets or before volume
    /// and pages, volume and pages, a DOI or web address, "et al.", several initials; less for
    /// running text.
    static func score(_ t: String) -> Int {
        var s = 0
        if has(yearRE, t) { s += 1 }
        if has(yearPlaceRE, t) { s += 1 }
        if has(volPagesRE, t) { s += 1 }
        if has(linkRE, t) { s += 1 }
        if has(etAlRE, t) { s += 1 }
        if n(initialsRE, t) + n(initials2RE, t) >= 2 { s += 1 }
        if prose(t) { s -= 2 }
        return s
    }

    /// Running text: many words of a sentence ("we", "was", "were", "these", "however") or very long.
    static func prose(_ t: String) -> Bool {
        let words = n(wordRE, t), common = n(commonRE, t)
        return t.count > 1500 || (words >= 20 && Double(common) > 0.08 * Double(words))
    }

    private static func strong(_ t: String) -> Bool { entryStart(t) && score(t) >= 3 }

    /// Continues the entry before it: starts in lower case, with a digit or punctuation (a year in
    /// brackets, "(2019) Aberrant …", is the entry's year, not its number).
    private static func continues(_ t: String) -> Bool { has(continuesRE, t) && (label(t) == nil || has(yearLabelRE, t)) }

    /// Whether a line ends like a reference: a full stop or bracket, a number (pages, a volume, an
    /// article number), or a DOI or web address; not a comma, "&" or "and" in a list of authors.
    static func lineEndsEntry(_ t: String) -> Bool {
        let t = t.trimmingCharacters(in: .whitespaces)
        return has(lineEndsEntryRE, t) && !has(authorsEndRE, t)
    }

    /// A line of authors: with a year, or two names with their initials ("Barres BA, Hart IK,", "Feng,
    /// H.-H., Zhu, Z.-X.,"); not a journal that looks like a name ("Plant J. 50, 649–659.").
    static func authorsLine(_ t: String) -> Bool { has(yearRE, t) || n(nameInitialsRE, t) >= 2 }

    /// The authors of the entry being built go on: it ends with a comma, "&" or "and", and has no year
    /// yet ("Buchanan J, …, Bleckert AA," at the foot of a page, "Bodor AL, Brittan D, et al (2021) …"
    /// at the head of the next).
    static func authorsGoOn(_ t: String) -> Bool { has(authorsGoOnRE, t) && !has(yearRE, t) }

    private static func textPara(_ p: Para) -> Bool { p.kind == .text && p.boxed == nil && !p.lines.isEmpty }
    private static func neutral(_ p: Para) -> Bool { [.figure, .table, .caption, .equation].contains(p.kind) }

    private static func headingPara(_ lines: [PLine], page: Int) -> Para {
        let ls = lines.map { l -> PLine in
            let t = headingText(l.text)
            return PLine(text: t, bbox: l.bbox, size: l.size, bold: 1, math: 0, spans: [Span(text: t, bold: true)], page: l.page)
        }
        let h = Para(ls, page: page, kind: .heading)
        h.level = 1
        return h
    }

    /// The analysed paragraphs with the reference lists marked: their headings are level-1
    /// headings, and each entry is one paragraph, flagged in the second array.
    static func mark(_ input: [Para], body: CGFloat) -> ([Para], [Bool]) {
        // 1. headings: known ones, and "References" in small type or on the first line of the list
        var out: [Para] = []
        var anyHeading = false
        for (i, p) in input.enumerated() {
            let text = p.text
            func nextEntry() -> Bool {
                guard let q = input[(i + 1)...].first(where: { !neutral($0) }) else { return false }
                return q.kind == .text && q.boxed == nil && entryStart(q.text)
            }
            if p.kind == .heading && isHeading(text) {
                out.append(headingPara(p.lines, page: p.page)); anyHeading = true; continue
            }
            if (p.kind == .text || p.kind == .heading) && p.boxed == nil && p.lines.count <= 2 && isHeading(text) && nextEntry() {
                out.append(headingPara(p.lines, page: p.page)); anyHeading = true; continue
            }
            if p.kind == .text && p.boxed == nil && p.lines.count >= 2 && isHeading(p.lines[0].text) && entryStart(p.lines[1].text) {
                out.append(headingPara([p.lines[0]], page: p.page))
                let rest = Para(Array(p.lines.dropFirst()), page: p.lines[1].page, kind: .text)
                out.append(rest)
                anyHeading = true
                continue
            }
            out.append(p)
        }
        var paras = out
        // 2. a list without a heading
        if !anyHeading { paras = findRuns(paras, body: body) }
        // 2b. an author–year list's entries that the reading order put after the sections following it
        paras = gatherStrays(paras)
        // 3. the entries of each list
        var result: [Para] = [], flags: [Bool] = []
        var i = 0
        while i < paras.count {
            let p = paras[i]
            result.append(p); flags.append(false)
            i += 1
            guard p.kind == .heading && p.level <= 1 && isHeading(p.text) else { continue }
            var section: [Para] = []
            while i < paras.count {
                let q = paras[i]
                let t = q.text
                let entryLike = entryStart(t) && score(t) >= 2
                if q.kind == .heading && q.level <= 1 && !entryLike { break }
                if q.kind == .heading && q.boxed == nil && entryLike { q.kind = .text; q.level = 0 }
                section.append(q)
                i += 1
            }
            for (q, f) in figuresAfter(entries(section)) { result.append(q); flags.append(f) }
        }
        return (result, flags)
    }

    /// Inserts a "References" heading before each run of paragraphs that is a reference list.
    private static func findRuns(_ paras: [Para], body: CGFloat) -> [Para] {
        let total = paras.filter(textPara).reduce(0) { $0 + $1.text.count }
        var runs: [(start: Int, last: Int)] = []
        var before = 0
        var i = 0
        while i < paras.count {
            let p = paras[i]
            guard textPara(p) && strong(p.text) else {
                if textPara(p) { before += p.text.count }
                i += 1
                continue
            }
            // the run: entries, pieces that continue one, figures and captions in between
            var j = i, nStrong = 0, nCont = 0, authors = 0, last = i
            var labels: [Int] = [], firsts: [Character] = []
            while j < paras.count {
                let q = paras[j]
                if neutral(q) { j += 1; continue }
                if !textPara(q) { break }
                let t = q.text
                if strong(t) {
                    nStrong += 1
                    if let l = label(t) { labels.append(l) }
                    else if authorStart(t) {
                        authors += 1
                        if let c = t.trimmingCharacters(in: .whitespaces).lowercased().first { firsts.append(c) }
                    }
                } else if (entryStart(t) && score(t) >= 2) || (!entryStart(t) && (continues(t) || score(t) >= 2) && !prose(t)) {
                    nCont += 1
                } else {
                    break
                }
                last = j
                j += 1
            }
            func inOrder(_ v: [Int]) -> Bool {
                v.count >= 6 && Double(zip(v, v.dropFirst()).filter { $1 > $0 && $1 <= $0 + 5 }.count) >= 0.8 * Double(v.count - 1)
            }
            func sorted(_ v: [Character]) -> Bool {
                Double(zip(v, v.dropFirst()).filter { $1 >= $0 }.count) >= 0.7 * Double(max(v.count, 2) - 1)
            }
            let okList = labels.count >= nStrong / 2 ? inOrder(labels) : (authors >= 8 && sorted(firsts))
            // running text after the list, up to the next section (notes in small type do not count)
            var after = 0
            for q in paras[(last + 1)...] {
                if q.kind == .heading && q.level <= 1 { break }
                if textPara(q) && q.text.count >= 100 && q.size > body - 1 { after += 1 }
            }
            if nStrong >= 6 && Double(nStrong) >= 0.6 * Double(nStrong + nCont) && okList && paras[i].page >= 1
                && Double(before) >= 0.3 * Double(total) && after <= 2 {
                // (a list broken by an entry that does not look like one goes on)
                if let r = runs.last, i <= r.last + 2 { runs[runs.count - 1].last = last } else { runs.append((i, last)) }
            }
            for q in paras[i...last] where textPara(q) { before += q.text.count }
            i = last + 1
        }
        guard !runs.isEmpty else { return paras }
        var out: [Para] = []
        for (k, p) in paras.enumerated() {
            if runs.contains(where: { $0.start == k }) {
                let l = p.lines[0]
                let r = R(x0: l.bbox.x0, y0: l.bbox.y0, x1: l.bbox.x0 + 5 * l.size, y1: l.bbox.y1)
                out.append(headingPara([PLine(text: "References", bbox: r, size: l.size, bold: 1, math: 0, spans: [], page: l.page)], page: p.page))
            }
            out.append(p)
        }
        return out
    }

    /// The first letter of an entry (lower case, without an accent), for its place in an alphabetical list.
    private static func initial(_ t: String) -> Character? {
        guard let c = t.drop(while: { $0.isWhitespace }).first else { return nil }
        return String(c).folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil).lowercased().first
    }

    /// Entries of an author–year list that the reading order put after the sections that follow it
    /// (Frontiers: the list's next column read after "Data Availability Statement", "Author
    /// Contributions" or "Supplementary Material", each entry a paragraph of one of those sections),
    /// moved back to the end of the list: runs of at least two paragraphs that start with an author
    /// and look like references, with what continues them, in alphabetical order after the list's
    /// last entry. Not into a numbered list, and not past another reference list.
    private static func gatherStrays(_ paras: [Para]) -> [Para] {
        func listHeading(_ p: Para) -> Bool { p.kind == .heading && p.level <= 1 && isHeading(p.text) }
        func endsSection(_ q: Para) -> Bool { q.kind == .heading && q.level <= 1 && !(entryStart(q.text) && score(q.text) >= 2) }
        guard let h = paras.firstIndex(where: listHeading), !paras[(h + 1)...].contains(where: listHeading) else { return paras }
        let end = paras[(h + 1)...].firstIndex(where: endsSection) ?? paras.count
        let texts = paras[(h + 1)..<end].filter(textPara).map(\.text)
        // (an author–year list: lines that start with an author, a paragraph of several entries counting each)
        let authors = paras[(h + 1)..<end].filter(textPara).flatMap(\.lines).filter { authorStart($0.text) }.count
        if texts.isEmpty || texts.filter({ label($0) != nil && !continues($0) }).count * 2 >= texts.count || authors < 3 { return paras }
        guard var last = paras[(h + 1)..<end].reversed().filter({ textPara($0) && authorStart($0.text) }).lazy.compactMap({ initial($0.text) }).first
        else { return paras }
        // (a paragraph of several entries is long: running text by its words only)
        func head(_ p: Para) -> String { String(p.text.prefix(1000)) }
        func strongAuthor(_ p: Para) -> Bool { textPara(p) && authorStart(p.text) && score(head(p)) >= 3 }
        var moved: [Int] = []
        var i = end
        while i < paras.count {
            if !strongAuthor(paras[i]) || initial(paras[i].text).map({ $0 < last }) == true { i += 1; continue }
            // the run, with the pieces that continue its entries
            var j = i, n = 0
            var run: [Int] = []
            while j < paras.count {
                let q = paras[j]
                if strongAuthor(q) && initial(q.text).map({ $0 >= last }) != false {
                    n += 1
                } else if !(textPara(q) && n > 0 && (continues(q.text) || score(head(q)) >= 2)) {
                    break
                }
                run.append(j)
                j += 1
            }
            if n >= 2 {
                if let c = run.reversed().filter({ authorStart(paras[$0].text) }).lazy.compactMap({ initial(paras[$0].text) }).first { last = c }
                moved += run
            }
            i = max(j, i + 1)
        }
        if moved.isEmpty { return paras }
        let set = Set(moved)
        var out: [Para] = []
        for (k, p) in paras.enumerated() where !set.contains(k) {
            if k == end { out += moved.map { paras[$0] } }
            out.append(p)
        }
        return out
    }

    /// One paragraph per entry, flagged; other paragraphs of the section (notes after the list, a
    /// publisher's box) stay as they are.
    private static let bareLabelRE = rx(#"^\s*(\[\d{1,4}\]|\d{1,4}[.)]?)\s*$"#)

    private static func entries(_ input: [Para]) -> [(Para, Bool)] {
        // a number set apart from its entry ("1." on a line of its own) goes with the entry
        // (and one that ended the entry before it, the next number read after that entry's last line)
        var section = input
        var k = 0
        while k + 1 < section.count {
            if textPara(section[k]) && textPara(section[k + 1]) && section[k].lines.count >= 2,
               let last = section[k].lines.last, has(bareLabelRE, last.text), label(section[k + 1].text) == nil,
               let a = label(section[k].text), label(last.text) == a + 1 {
                section[k].lines.removeLast()
                section[k + 1].lines.insert(last, at: 0)
            }
            if textPara(section[k]) && textPara(section[k + 1]) && has(bareLabelRE, section[k].text) {
                let next = section.remove(at: k + 1)
                section[k].lines += next.lines
            }
            k += 1
        }
        let texts = section.filter(textPara).map(\.text)
        // numbered: most paragraphs start with a number, or the lines that start with one count up,
        // more often than there are paragraphs (a list in a few paragraphs, broken where a page starts
        // inside an entry)
        let lineLabels = section.filter(textPara).flatMap(\.lines).compactMap { label($0.text) }
        let steps = zip(lineLabels, lineLabels.dropFirst()).filter { $1 == $0 + 1 }.count
        let numbered = !texts.isEmpty && (texts.filter { label($0) != nil }.count * 2 >= texts.count || (steps >= 5 && steps >= texts.count))
        // whether an entry with a number starts later in the section
        var startsLater = Array(repeating: false, count: section.count)
        var seen = false
        for k in stride(from: section.count - 1, through: 0, by: -1) {
            startsLater[k] = seen
            if textPara(section[k]) && label(section[k].text) != nil { seen = true }
        }
        var out: [(Para, Bool)] = []
        var cur: Int?
        // the index in `out` of the entry being built, while no other paragraph came after it
        var open: Int?
        for (k, p) in section.enumerated() {
            if !textPara(p) {
                if !neutral(p) { open = nil }
                out.append((p, false))
                continue
            }
            let t = p.text
            // at the hanging indent of the entry before it, in the same column (or left of its first line
            // where entries start indented, Frontiers', when it doesn't start like an entry)
            let indented = open.map { o -> Bool in
                let a = out[o].0.lines[0], b = p.lines[0]
                return a.page == b.page && ((b.bbox.x0 > a.bbox.x0 + 3 && b.bbox.x0 < a.bbox.x0 + 40)
                    || (!numbered && b.bbox.x0 < a.bbox.x0 - 3 && a.bbox.x0 - b.bbox.x0 < 20 && !entryStart(b.text)))
            } ?? false
            // the entry before it unfinished: its authors go on, or it stops mid-sentence ("… Oligodendrocyte
            // Precursor" at the foot of a page) and this one doesn't start with an author or a number ("Cells
            // Sculpt the …")
            let unfinished = open.map { o -> Bool in
                let q = out[o].0
                let a = q.lines[0], b = p.lines[0]
                // (at the edge its entry's other lines are set in from: the next entry, whatever it starts with)
                let atEdge = a.page == b.page && abs(b.bbox.x0 - a.bbox.x0) < 1.5 && q.lines.contains { $0.bbox.x0 > a.bbox.x0 + 3 }
                return authorsGoOn(q.text)
                    || (!atEdge && !(q.lines.last.map { lineEndsEntry($0.text) } ?? false) && !authorStart(b.text)
                        && !(label(b.text) != nil && !continues(b.text)))
            } ?? false
            let starts = numbered ? label(t) != nil : (entryStart(t) || score(t) >= 2) && !(open != nil && (continues(t) || indented || unfinished))
            if !starts {
                let prevEnds = open.map { has(endsRE, out[$0].0.text) } ?? true
                // (not a copyright line after the list: "© 2018 by the authors. Licensee MDPI…")
                let goesOn = open != nil && !has(copyrightRE, t) && (numbered ? (startsLater[k] || continues(t) || score(t) >= 1) : (continues(t) || indented || !prevEnds))
                if goesOn {
                    var units = split(p.lines, numbered: numbered, cur: &cur)
                    if let o = open, !units.isEmpty { out[o].0.lines += units.removeFirst() }
                    for u in units {
                        out.append((Para(u, page: u[0].page, kind: .text), true))
                        open = out.count - 1
                    }
                    continue
                }
                open = nil
                out.append((p, false))
                continue
            }
            if numbered { cur = label(t) }
            for u in split(p.lines, numbered: numbered, cur: &cur) {
                out.append((Para(u, page: u[0].page, kind: .text), true))
            }
            open = out.count - 1
        }
        return out
    }

    /// Figures, tables, their captions and equations between a list's entries (a page of figures
    /// between two pages of references) moved after its last entry: one list, not one per page, so
    /// that every number the text cites is in it.
    private static func figuresAfter(_ items: [(Para, Bool)]) -> [(Para, Bool)] {
        guard let last = items.lastIndex(where: { $0.1 }) else { return items }
        var out: [(Para, Bool)] = [], moved: [(Para, Bool)] = []
        for (k, x) in items.enumerated() {
            if k < last && !x.1 && neutral(x.0) { moved.append(x); continue }
            out.append(x)
            if k == last { out += moved }
        }
        return out
    }

    /// A paragraph's lines cut into entries: at the next number (or a number at the hanging
    /// indent) in a numbered list; in an author–year list at the hanging indent (a line at the
    /// column's left edge when the others are indented), at an indented first line (Frontiers: the
    /// first line indented, the others at the edge), or, with all lines at one edge (a bioRxiv
    /// preprint from Word), where a line starts with an author after a line that ends an entry with
    /// its year, or after a short line that ends an entry.
    private static func split(_ lines: [PLine], numbered: Bool, cur: inout Int?) -> [[PLine]] {
        // per line, the column it is in (the lines of the paragraph starting within 40 pt of it): its
        // left and right edge, whether lines in it are indented (a hanging indent), and whether the
        // indented lines are the entries' first lines (they start with authors more often than the
        // lines at the edge do)
        let cols: [(left: CGFloat, right: CGFloat, hanging: Bool, firstIndented: Bool)] = lines.map { l in
            let same = lines.filter { abs($0.bbox.x0 - l.bbox.x0) < 40 }
            let left = same.map(\.bbox.x0).min() ?? l.bbox.x0
            let right = same.map(\.bbox.x1).max() ?? l.bbox.x1
            let edge = same.filter { $0.bbox.x0 <= left + 3 }, inner = same.filter { $0.bbox.x0 > left + 3 }
            func share(_ v: [PLine]) -> Double {
                Double(v.filter { entryStart($0.text.trimmingCharacters(in: .whitespaces)) }.count) / Double(max(v.count, 1))
            }
            // (and the entries' other lines at the edge: not bullets there)
            let linesAtEdge = edge.filter { $0.text.trimmingCharacters(in: .whitespaces).count >= 10 }.count
            // (or, with one entry and the beginning of the next, the column's first line indented)
            let firstIn = same.first.map { $0.bbox.x0 > left + 3 } ?? false
            let firstIndented = !numbered && linesAtEdge >= inner.count && share(inner) >= 0.5
                && ((inner.count >= 2 && share(inner) > share(edge) + 0.3) || (firstIn && share(inner) >= share(edge)))
            return (left, right, !inner.isEmpty, firstIndented)
        }
        var units: [[PLine]] = []
        for (k, l) in lines.enumerated() {
            let t = l.text.trimmingCharacters(in: .whitespaces)
            var new = false
            if k > 0 {
                let c = cols[k]
                if numbered {
                    if let n = label(t), let cu = cur {
                        new = n == cu + 1 || (c.hanging && abs(l.bbox.x0 - c.left) < 1.5 && n > cu && n <= cu + 20)
                    }
                } else if let unit = units.last, let prev = unit.last {
                    let p = cols[k - 1]
                    // the entry so far has its year and ends like one ("… Cell 70: 31–46")
                    let done = lineEndsEntry(prev.text) && has(yearRE, unit.map(\.text).joined(separator: " "))
                    let capital = has(capitalRE, t)
                    if c.firstIndented {
                        new = l.bbox.x0 > c.left + 3 && (entryStart(t) || (capital && done))
                    } else if c.hanging {
                        new = abs(l.bbox.x0 - c.left) < 1.5 && (entryStart(t) || (capital && done))
                    } else {
                        new = (authorStart(t) && done && authorsLine(t))
                            || (has(lineEndsRE, prev.text.trimmingCharacters(in: .whitespaces))
                                && p.right - prev.bbox.x1 > 0.15 * max(p.right - p.left, 1) && authorStart(t))
                    }
                }
            }
            if new {
                if numbered { cur = label(t) }
                units.append([l])
            } else if units.isEmpty {
                units.append([l])
            } else {
                units[units.count - 1].append(l)
            }
        }
        return units
    }
}
