import Foundation
import CoreGraphics

// A journal's review build: the PDF an editorial system (Editorial Manager) makes of a submission for
// its reviewers (the core's review.rs). A form with the submission's details may come first
// ("Manuscript Number:", "Full Title:", "Article Type:", "Order of Authors:"), then each file of the
// submission, the first page of each under a banner that names it: the file's item type at the top
// left ("Manuscript", "Figure", "Table S1", "Supplemental figure"), and at the right "Click here to
// view linked References" or "Click here to access/download;Figure;Figures.pdf". The manuscript has
// its figure legends in the text ("Figure 1. …" under "Figure legends"); the figures follow one to a
// page without them, perhaps with "Figure 3" in a corner; declarations, a cover letter or the
// response to the reviewers may be files too.
//
// prepareReview leaves out the form and the files that are not the paper, takes the banners away, and
// makes each page of a figure file without a legend of its own one figure: the whole page but the
// banner, numbered by the label on the page, the file's name or the figures' order. The assembly
// (placeReviewFigures) puts each where its legend is in the text, with the legend as its caption.

private func rx(_ p: String) -> NSRegularExpression { try! NSRegularExpression(pattern: p, options: [.caseInsensitive]) }

private func groups(_ re: NSRegularExpression, _ s: String) -> [String]? {
    guard let m = re.firstMatch(in: s, range: NSRange(s.startIndex..., in: s)) else { return nil }
    return (0..<m.numberOfRanges).map { Range(m.range(at: $0), in: s).map { String(s[$0]) } ?? "" }
}

extension PDFAnalyzer {
    /// The banner at the top of a file's first page: the file's item type as the submission named it
    /// ("Figure", "Table S1", "Cover Letter"), the file's name when the banner gives it, its lines.
    struct ReviewBanner { var item: String; var file: String; var lines: [Int]; var bottom: CGFloat }

    private static let clickRE = rx(#"\bclick here to (?:access/)?(?:download|view)\b"#)
    private static let clickTailRE = rx(#"\s*\bclick here\b.*$"#)
    private static let fileRE = rx(#"access/download\s*;[^;]*;\s*(.+)$"#)
    private static let formFieldRE = rx(#"(?:^|[\s-])(Manuscript Number|Full Title|Article Type|Section/Category|Corresponding Author|Order of Authors|"#
        + #"First Author|Manuscript Region of Origin|Suggested Reviewers|Opposed Reviewers|Funding Information|"#
        + #"Additional Information|Manuscript Classifications)\s*:"#)
    private static let notThePaperRE = rx(#"cover\s*letter|response\s+to\s+(?:the\s+)?(?:reviewers?|referees?|editors?|comments)|rebuttal|"#
        + #"repl(?:y|ies)\s+to\s+(?:the\s+)?(?:reviewers?|referees?)|reviewers?'?\s+comments|declaration|"#
        + #"competing\s+interests?|conflicts?\s+of\s+interests?|interests?\s+form|checklist|reporting\s+summary|"#
        + #"author\s+agreement|copyright|licen[cs]e\s+(?:form|agreement)|permissions?\b"#)
    private static let mainFiguresRE = rx(#"^(?:main\s+|revised\s+)?fig(?:ure)?s?\.?(?:\s*\d+[a-z]?)?$"#)
    private static let suppFiguresRE = rx(#"^(?:supplementa(?:l|ry)|supporting|extended\s+data)\s+(?:fig(?:ure)?s?|information|materials?)\b"#)
    private static let pageLabelRE = rx(#"^(?:supplementa(?:l|ry)\s+)?(?:figure|fig\.?)\s*(S?\d+[A-Za-z]?)\.?$"#)
    private static let ownLegendRE = rx(#"^(?:supplementa(?:l|ry)\s+|extended\s+data\s+)?(?:figure|fig\.?)\s*S?\d+[A-Za-z]?\s*(?:[.:|—–-]\s*\S|\s+\(?[A-Z])"#)
    private static let itemNumberRE = rx(#"fig(?:ure)?s?\.?[\s_\-]*(S?\d+)\b"#)
    private static let fileNumberRE = rx(#"fig(?:ure)?[\s_\-]*(S?\d+)"#)
    private static let labelNumberRE = try! NSRegularExpression(pattern: #"^Figure (S?)(\d+)"#)

    /// The banner on a page: lines in the top 4% of the page in small type with "Click here to
    /// access/download" or "Click here to view linked References"; in a review build (`review`) the
    /// item type alone at the top left corner too.
    static func reviewBanner(_ lines: [PLine], width: CGFloat, height: CGFloat, review: Bool) -> ReviewBanner? {
        let top = lines.indices.filter { lines[$0].bbox.y1 <= 0.04 * height && lines[$0].size <= 12 }
            .sorted { (lines[$0].bbox.y0, lines[$0].bbox.x0) < (lines[$1].bbox.y0, lines[$1].bbox.x0) }
        guard !top.isEmpty else { return nil }
        let all = top.map { lines[$0].text.trimmingCharacters(in: .whitespaces) }.joined(separator: " ")
        let click = clickRE.test(all)
        let left = top.filter { lines[$0].bbox.x0 < 0.1 * width && lines[$0].bbox.y0 < 0.025 * height && lines[$0].text.count <= 80 }
            .min { lines[$0].bbox.x0 < lines[$1].bbox.x0 }
        guard click || (review && left != nil) else { return nil }
        let item = left.map { i -> String in
            let t = lines[i].text
            return clickTailRE.stringByReplacingMatches(in: t, range: NSRange(t.startIndex..., in: t), withTemplate: "")
                .trimmingCharacters(in: .whitespaces)
        } ?? ""
        let file = groups(fileRE, all).map { $0[1].trimmingCharacters(in: .whitespaces) } ?? ""
        return ReviewBanner(item: item, file: file, lines: top, bottom: top.map { lines[$0].bbox.y1 }.max() ?? 0)
    }

    /// The editorial system's form with the submission's details: three of its fields or more.
    static func isFormPage(_ lines: [PLine]) -> Bool {
        var seen = Set<String>()
        for l in lines {
            for m in formFieldRE.matches(in: l.text, range: NSRange(l.text.startIndex..., in: l.text)) {
                if let r = Range(m.range(at: 1), in: l.text) { seen.insert(l.text[r].lowercased()) }
            }
        }
        return seen.count >= 3
    }

    /// A file of the submission that is not the paper: a cover letter, the response to the reviewers,
    /// a declaration or form.
    static func notThePaper(_ item: String) -> Bool { notThePaperRE.test(item) }

    /// A file of figures: the paper's ("Figure", "Figures", "Figure 3"; false) or supplementary ones (true).
    static func figureItem(_ item: String) -> Bool? {
        if mainFiguresRE.test(item) { return false }
        if suppFiguresRE.test(item) { return true }
        return nil
    }

    /// "Figure 3" (or "Fig. S2") on a line of its own: a figure page's label.
    static func figurePageLabel(_ t: String) -> String? {
        groups(pageLabelRE, t.trimmingCharacters(in: .whitespaces)).map { "Figure " + $0[1].uppercased() }
    }

    /// A legend on the page itself ("Figure S1. Experimental design…"): the page is not a figure alone.
    static func ownLegend(_ t: String) -> Bool { ownLegendRE.test(t.trimmingCharacters(in: .whitespaces)) }

    /// A page of a figure file that is one figure: pictures or drawings over much of it, no legend of
    /// its own and (in a supplementary file) no running text. Its label if the page gives one, and the
    /// part of the page it is in: all of the page but the banner and the label (what is drawn there may
    /// not all be found, so the picture is cut to its ink when it is rendered).
    static func reviewFigurePage(_ lines: [PLine], _ g: PageGraphics, width: CGFloat, height: CGFloat,
                                 bannerBottom: CGFloat, supp: Bool) -> (label: String?, rect: R)? {
        // (clear of the 4 pt the crop is rendered with around it)
        var page = R(x0: 0, y0: bannerBottom + 6, x1: width, y1: height)
        let parea = width * height
        let marks = (g.images + g.drawings).filter { $0.area < 0.9 * parea }.map { $0.intersection(page) }.filter { $0.w > 0 && $0.h > 0 }
        guard !marks.isEmpty, !lines.contains(where: { ownLegend($0.text) }) else { return nil }
        if supp && lines.filter({ $0.text.count > 60 && isProse($0.text) }).count >= 4 { return nil }
        let drawn = R.union(marks)
        // (over much of the page, and pictures, several shapes or a few large ones: not a couple of rules)
        let solid = marks.reduce(0, { $0 + $1.area }) >= 0.05 * parea
        guard drawn.area >= 0.15 * parea, !g.images.isEmpty || marks.count >= 3 || solid else { return nil }
        // (the label in the top or bottom margin, left out when nothing else is beyond it)
        var label: (text: String, box: R)?
        for l in lines where l.bbox.y0 < 0.12 * height || l.bbox.y1 > 0.88 * height {
            if let t = figurePageLabel(l.text) { label = (t, l.bbox); break }
        }
        if let b = label?.box {
            let rest = marks + lines.map(\.bbox).filter { $0 != b }
            if b.y0 > 0.5 * height && !rest.contains(where: { $0.y1 > b.y0 }) {
                page.y1 = b.y0 - 6
            } else if b.y1 < 0.5 * height && !rest.contains(where: { $0.y0 < b.y1 }) {
                page.y0 = max(page.y0, b.y1 + 6)
            }
        }
        return (label?.text, page)
    }

    /// Finds a review build's banners, form and files and makes its figure pages figures (see above):
    /// pages left out go from `pagesLines`, `graphics` and `boxes` (`pageMap` gives each kept page's
    /// page in the PDF), the figure pages' lines are cleared and they go into `reviewFigures`.
    func prepareReview() {
        let n = pagesLines.count
        let banners = (0..<n).map { Self.reviewBanner(pagesLines[$0], width: boxes[$0].width, height: boxes[$0].height, review: false) != nil }
        let review = banners.contains(true)
        let form0 = n > 0 && Self.isFormPage(pagesLines[0])
        guard review || form0 else { return }
        var drop = [Bool](repeating: false, count: n)
        var figures: [Int: (label: String, rect: R)] = [:]
        // (the form and its continuation, up to the first banner)
        if form0 {
            for k in 0..<max(1, banners.firstIndex(of: true) ?? 1) { drop[k] = true }
        }
        var item: (label: String, file: String)?
        var firstOfItem = false
        var mainNo = 0, suppNo = 0
        for pno in 0..<n where !drop[pno] {
            var bannerBottom: CGFloat = 0
            if review {
                if let b = Self.reviewBanner(pagesLines[pno], width: boxes[pno].width, height: boxes[pno].height, review: true) {
                    bannerBottom = b.bottom
                    pagesLines[pno] = pagesLines[pno].enumerated().filter { !b.lines.contains($0.offset) }.map(\.element)
                    item = (b.item, b.file)
                    firstOfItem = true
                } else {
                    firstOfItem = false
                }
            }
            guard let (label, file) = item else { continue }
            if Self.notThePaper(label) { drop[pno] = true; continue }
            guard let supp = Self.figureItem(label),
                  let (fig, crop) = Self.reviewFigurePage(pagesLines[pno], graphics[pno], width: boxes[pno].width, height: boxes[pno].height,
                                                          bannerBottom: bannerBottom, supp: supp) else { continue }
            // its number: on the page, in the item's name or the file's, or the next one
            var name = fig
            if name == nil, firstOfItem, let g = groups(Self.itemNumberRE, label) ?? groups(Self.fileNumberRE, file) {
                name = "Figure " + g[1].uppercased()
            }
            let figLabel = name ?? (supp ? "Figure S\(suppNo + 1)" : "Figure \(mainNo + 1)")
            if let g = groups(Self.labelNumberRE, figLabel) {
                if g[1].isEmpty { mainNo = Int(g[2]) ?? 0 } else { suppNo = Int(g[2]) ?? 0 }
            }
            pagesLines[pno] = []
            figures[pno] = (figLabel, crop)
        }
        // (never all of it)
        if !drop.contains(false) { drop = drop.map { _ in false } }
        let kept = (0..<n).filter { !drop[$0] }
        var lines: [[PLine]] = [], gs: [PageGraphics] = [], bs: [CGRect] = []
        for k in kept {
            let at = lines.count
            for l in pagesLines[k] { l.page = at }
            lines.append(pagesLines[k]); gs.append(graphics[k]); bs.append(boxes[k])
            if let f = figures[k] { reviewFigures[at] = f }
        }
        log("Review build: \(kept.count) of \(n) pages, \(reviewFigures.count) pages of figure")
        guard kept.count < n else { return }
        pagesLines = lines; graphics = gs; boxes = bs
        pageMap = kept
    }
}

extension PDFBook {
    /// The figure pages of a review build (`Para.figureLabel`), each put where its legend is in the
    /// text, with the legend as its caption: the paragraph that starts it ("Figure 3. …") and those that
    /// go on with it (text, or a line that only looks like a caption, "Table 2. …", after a
    /// paragraph that stops mid-sentence), up to a heading or the next legend. Returns the paragraphs
    /// and each figure's caption; a figure without a legend in the text stays where it is.
    static func placeReviewFigures(_ paras: [Para]) -> ([Para], [Int: Int]) {
        let figs = paras.indices.filter { paras[$0].figureLabel != nil }
        guard let firstFigPage = figs.map({ paras[$0].page }).min() else { return (paras, [:]) }
        func endsSentence(_ t: String) -> Bool {
            let t = t.trimmingCharacters(in: .whitespaces)
            return t.hasSuffix(".") || t.hasSuffix("?") || t.hasSuffix("!") || t.hasSuffix(":")
        }
        // legend start → (figure, the legend's paragraphs)
        var legend: [Int: (fig: Int, parts: [Int])] = [:]
        var taken = Set<Int>()
        for f in figs {
            guard let key = paras[f].figureLabel.flatMap(figureKey) else { continue }
            func starts(_ j: Int) -> Bool {
                let p = paras[j]
                guard !taken.contains(j), p.page < firstFigPage, p.kind == .caption || p.kind == .text else { return false }
                return figureKey(p.text) == key && PDFAnalyzer.ownLegend(p.lines[0].text)
            }
            guard let start = paras.indices.first(where: starts) else { continue }
            var parts = [start]
            var k = start + 1
            while k < paras.count && k < start + 60 {
                let q = paras[k], prev = paras[parts.last!]
                if q.page > prev.page + 1 || q.page >= firstFigPage { break }
                var goesOn = false
                switch q.kind {
                case .text: goesOn = figureKey(q.text) == nil || !PDFAnalyzer.ownLegend(q.lines[0].text)
                case .caption: goesOn = figureKey(q.text) == nil && !endsSentence(prev.text)
                // (a running head or page number between: past it)
                case .front, .footnote: k += 1; continue
                default: goesOn = false
                }
                if !goesOn { break }
                parts.append(k)
                k += 1
            }
            taken.formUnion(parts)
            legend[start] = (f, parts)
        }
        guard !legend.isEmpty else { return (paras, [:]) }
        let moved = Set(legend.values.map(\.fig))
        let taking = Set(legend.values.flatMap(\.parts))
        var out: [Para] = []
        var pairs: [Int: Int] = [:]
        for i in paras.indices {
            if let (f, parts) = legend[i] {
                let lines = parts.flatMap { paras[$0].lines }
                out.append(paras[f])
                out.append(Para(lines, page: lines.first?.page ?? paras[f].page, kind: .caption))
                pairs[out.count - 2] = out.count - 1
                continue
            }
            if moved.contains(i) || taking.contains(i) { continue }
            out.append(paras[i])
        }
        return (out, pairs)
    }
}
