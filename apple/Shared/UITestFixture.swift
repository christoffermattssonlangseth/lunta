#if DEBUG
import Foundation
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import LuntaCore

/// UI tests (apple/iOSUITests, scripts/ui-check.sh): `-uiTestFixture <folder>` opens a scratch
/// library made afresh at every launch from the fixture in <folder> (fixture.json, a reading view,
/// New for You's files), in the app's temporary folder. The real library, iCloud, Google Drive, the
/// feeds' runs and the notification prompt are left alone (LibraryModel.testLibrary, uiTesting);
/// the test also points the core's HTTP client at a closed port, so nothing goes online.
///
/// Other launch arguments, read here and by the screens' debug hooks:
/// - `-uiTestVariant empty`: an empty library and no New for You (the empty states)
/// - `-uiTestOnboarding`: the first launch's storage question (StorageChoiceView) first
/// - `-uiTestForYouProblem <text>`: New for You shows that run problem
/// - `-openPaper fx:<key>`, `-openInfo fx:<key>`: a fixture paper by its key in fixture.json
enum UITestFixture {
    static var folder: URL? {
        let a = ProcessInfo.processInfo.arguments
        guard let i = a.firstIndex(of: "-uiTestFixture"), i + 1 < a.count else { return nil }
        return URL(fileURLWithPath: a[i + 1], isDirectory: true)
    }

    static func argument(_ name: String) -> String? {
        let a = ProcessInfo.processInfo.arguments
        guard let i = a.firstIndex(of: name), i + 1 < a.count else { return nil }
        return a[i + 1]
    }

    static var variant: String { argument("-uiTestVariant") ?? "full" }

    /// Fixture key → paper id, once the library is made.
    private(set) static var ids: [String: String] = [:]

    /// "fx:<key>" → the paper's id; anything else as it is.
    static func resolve(_ s: String) -> String {
        guard s.hasPrefix("fx:") else { return s }
        return ids[String(s.dropFirst(3))] ?? s
    }

    // MARK: - the fixture's file

    /// A paper of fixture.json: its details (PaperMeta's names, "abstract" for abstractText), and
    /// "epub"/"fulltext" (files beside it), "pdf" (one drawn here), "tags", "collections",
    /// "starred", "mustRead", "read", "highlights" ([{quote, color, note, id?, daysOld?}]), "paperSummary" ({focus, by, text}: a
    /// model's summary of the whole paper), "summary" (summary.json's
    /// text, shown whatever it was made from: UI tests only), "updates" (PaperUpdates as the change
    /// log keeps them).
    struct FixturePaper {
        let d: [String: Any]
        func s(_ k: String) -> String { d[k] as? String ?? "" }
        func list(_ k: String) -> [String] { d[k] as? [String] ?? [] }
        func flag(_ k: String) -> Bool { d[k] as? Bool ?? false }
    }

    // MARK: - making the library

    /// Makes `<root>/Library` afresh from the fixture. Returns the library's folder.
    static func build(into root: URL) throws -> URL {
        let fm = FileManager.default
        try? fm.removeItem(at: root)
        let lib = root.appendingPathComponent("Library", isDirectory: true)
        try fm.createDirectory(at: lib, withIntermediateDirectories: true)
        guard let src = folder else { return lib }
        // the app's own New for You pools (Application Support): none from an earlier run
        // (not on the Mac: there it is the user's own, not a simulator's)
        #if !os(macOS)
        let pools = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Margins/ForYou", isDirectory: true)
        try? fm.removeItem(at: pools)
        #endif
        if variant == "empty" { return lib }

        let spec = try JSONSerialization.jsonObject(with: Data(contentsOf: src.appendingPathComponent("fixture.json"))) as? [String: Any] ?? [:]
        let library = try Library.open(root: lib.path, cacheDir: LibraryModel.cacheURL.path, deviceId: LibraryModel.deviceID)

        var folders: [String: String] = [:]
        for f in spec["collections"] as? [[String: Any]] ?? [] {
            guard let name = f["name"] as? String else { continue }
            let c = try library.createCollection(name: name, parent: (f["parent"] as? String).flatMap { folders[$0] })
            folders[name] = c.id
        }
        var updates: [[String: Any]] = []
        var highlights: [String: String] = [:]   // a highlight's "id" in fixture.json → its id
        for p in (spec["papers"] as? [[String: Any]] ?? []).map(FixturePaper.init) {
            let meta = PaperMeta(title: p.s("title"), authors: p.list("authors"), date: p.s("date"), journal: p.s("journal"),
                                 volume: p.s("volume"), issue: p.s("issue"), pages: p.s("pages"), publisher: p.s("publisher"),
                                 doi: p.s("doi"), pmid: p.s("pmid"), pmcid: p.s("pmcid"), arxiv: p.s("arxiv"), url: p.s("url"),
                                 abstractText: p.s("abstract"), keywords: p.list("keywords"), license: p.s("license"), workType: p.s("workType"))
            let epub = p.s("epub").isEmpty ? nil : try Data(contentsOf: src.appendingPathComponent(p.s("epub")))
            let text = p.s("fulltext").isEmpty ? nil : try String(contentsOf: src.appendingPathComponent(p.s("fulltext")), encoding: .utf8)
            let paper = try library.addPaper(meta: meta, pdf: p.flag("pdf") ? pdf(p.s("title")) : nil, epub: epub, fulltext: text)
            ids[p.s("key")] = paper.id
            for t in p.list("tags") { try library.setTag(id: paper.id, tag: t, present: true) }
            for c in p.list("collections") { if let cid = folders[c] { try library.setMembership(collection: cid, paper: paper.id, present: true) } }
            if p.flag("starred") { try library.setStarred(id: paper.id, starred: true) }
            if p.flag("mustRead") { try library.setMustRead(id: paper.id, mustRead: true) }
            try library.setRead(id: paper.id, read: p.flag("read"))
            for h in p.d["highlights"] as? [[String: String]] ?? [] {
                // (a paper without a reading view: the quote kept as it is, as a PDF's would be)
                var a = epub == nil && text == nil
                    ? try library.saveAnnotation(a: Annotation(
                        id: "", paperId: paper.id, kind: .highlight, color: h["color"] ?? "yellow", location: "", position: "",
                        quote: h["quote"] ?? "", prefix: "", suffix: "", note: h["note"] ?? "", created: 0, modified: 0))
                    : try library.addHighlight(paper: paper.id, quote: h["quote"] ?? "", before: nil, color: h["color"] ?? "yellow", note: h["note"] ?? "")
                // "daysOld": made that many days ago (Review shows highlights a week old or more)
                if let days = h["daysOld"].flatMap(Int64.init) {
                    a.created -= days * 86_400_000
                    a = try library.saveAnnotation(a: a)
                }
                if let name = h["id"] { highlights[name] = a.id }
            }
            // a model's summary of the whole paper, on the paper's page and in the reading view
            if let sum = p.d["paperSummary"] as? [String: String], let text = sum["text"] {
                _ = try library.saveAnnotation(a: Annotation(
                    id: "", paperId: paper.id, kind: .explanation, color: sum["by"] ?? "a language model",
                    location: "paper", position: "", quote: "", prefix: sum["focus"] ?? "", suffix: "",
                    note: text, created: 0, modified: 0))
            }
            if !p.s("summary").isEmpty, epub != nil {
                let u = URL(fileURLWithPath: library.expectedFilePath(id: paper.id, kind: .epub)).deletingLastPathComponent()
                    .appendingPathComponent(SummaryStore.fileName)
                let enc = JSONEncoder(); enc.dateEncodingStrategy = .iso8601
                try enc.encode(PaperSummary(text: p.s("summary"), model: SummaryModel.apple.rawValue, created: Date(), source: "ui-test fixture"))
                    .write(to: u)
            }
            if let u = p.d["updates"] as? [String: Any] {
                updates.append(["device": "ui-test", "op": "set_updates", "paper": paper.id, "updates": u])
            }
        }
        // "links": two highlights linked as findings (LinkedFindings.swift), by their "id"s
        for l in spec["links"] as? [[String: String]] ?? [] {
            guard let from = l["from"].flatMap({ highlights[$0] }), let to = l["to"].flatMap({ highlights[$0] }) else { continue }
            let relation: LinkRelation = l["relation"] == "disagrees" ? .disagrees : l["relation"] == "agrees" ? .agrees : .extends
            _ = try library.addLink(from: from, to: to, relation: relation, note: l["note"] ?? "")
        }
        // "agentChanges": what an AI agent changed, through its own change log (Agent Changes)
        if let changes = spec["agentChanges"] as? [[String: Any]], !changes.isEmpty {
            let cache = root.appendingPathComponent("agent-cache", isDirectory: true)
            try fm.createDirectory(at: cache, withIntermediateDirectories: true)
            let agent = try Library.open(root: lib.path, cacheDir: cache.path, deviceId: "agent-1a2b3c4d")
            for c in changes {
                guard let id = (c["paper"] as? String).flatMap({ ids[$0] }) else { continue }
                if let t = c["tag"] as? String { try agent.setTag(id: id, tag: t, present: true) }
                if let r = c["read"] as? Bool { try agent.setRead(id: id, read: r) }
            }
            _ = try library.refresh()
        }
        // what the checks found: written to the change log as the checks would (no setter in the API)
        if !updates.isEmpty {
            // (after the papers' own ops: the logs are replayed in time order)
            let at = Int64(Date().timeIntervalSince1970 * 1000) + 1000
            updates = updates.map { var u = $0; u["at"] = at; return u }
            let lines = try updates.map { String(decoding: try JSONSerialization.data(withJSONObject: $0), as: UTF8.self) }
            try (lines.joined(separator: "\n") + "\n").write(to: lib.appendingPathComponent("ops/ui-test.jsonl"), atomically: true, encoding: .utf8)
            _ = try library.refresh()
        }
        for name in spec["files"] as? [String] ?? [] {
            let text = try String(contentsOf: src.appendingPathComponent(name), encoding: .utf8)
            try dated(text).write(to: lib.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        return lib
    }

    /// @NOW@, @NOW-3D@ (ISO 8601 times) and @TODAY@, @TODAY-7D@ (days): so the feeds are today's.
    static func dated(_ text: String) -> String {
        let iso = ISO8601DateFormatter()
        let day = DateFormatter()
        day.dateFormat = "yyyy-MM-dd"
        day.locale = Locale(identifier: "en_US_POSIX")
        var out = text
        let re = try! NSRegularExpression(pattern: #"@(NOW|TODAY)(?:-(\d+)D)?@"#)
        for m in re.matches(in: text, range: NSRange(text.startIndex..., in: text)).reversed() {
            let ns = text as NSString
            let kind = ns.substring(with: m.range(at: 1))
            let days = m.range(at: 2).location == NSNotFound ? 0 : Int(ns.substring(with: m.range(at: 2))) ?? 0
            let d = Date().addingTimeInterval(-Double(days) * 86400 - 60)
            let s = kind == "NOW" ? iso.string(from: d) : day.string(from: d)
            out = (out as NSString).replacingCharacters(in: m.range, with: s)
        }
        return out
    }

    /// `-uiTestSlowAdd`: adding a paper goes through LibraryModel.addStub, each step slow (as on
    /// a bad connection), to see what the paper's row, page and reader show meanwhile: its details
    /// after 4 s, no open XML version (4.2 s), its PDF 2 s after that, the reading view made from
    /// the PDF 5 s after that (the fixture's). An input with "notfound" in it has no details.
    static func installSlowAdd() {
        guard ProcessInfo.processInfo.arguments.contains("-uiTestSlowAdd"), let src = folder else { return }
        let epub = try? Data(contentsOf: src.appendingPathComponent("reading.epub"))
        let text = (try? String(contentsOf: src.appendingPathComponent("reading.txt"), encoding: .utf8)) ?? ""
        LibraryModel.addStub = LibraryModel.AddStub(
            details: { input in
                try? await Task.sleep(for: .seconds(4))
                guard !input.contains("notfound") else { return nil }
                var m = PaperMeta.empty
                m.title = "A slowly added paper about spatial transcriptomics"
                m.authors = ["Ada Lovelace", "Rosalind Franklin"]
                m.journal = "Journal of Slow Connections"
                m.date = "2026-11-01"
                m.doi = input.replacingOccurrences(of: "https://doi.org/", with: "")
                return m
            },
            readingView: { input in
                if input.hasPrefix("pdf:") {
                    try? await Task.sleep(for: .seconds(5))
                    guard let epub else { return nil }
                    return LibraryModel.Converted(epub: epub, text: text, meta: .empty)
                }
                try? await Task.sleep(for: .seconds(4.2))
                return nil
            },
            pdf: { _ in
                try? await Task.sleep(for: .seconds(2))
                return await MainActor.run { pdf("A slowly added paper about spatial transcriptomics") }
            })
    }

    /// A small PDF: the title and a few lines on each of three pages.
    static func pdf(_ title: String) -> Data {
        #if canImport(UIKit)
        let r = UIGraphicsPDFRenderer(bounds: CGRect(x: 0, y: 0, width: 595, height: 842))
        return r.pdfData { ctx in
            for page in 1...3 {
                ctx.beginPage()
                let body = (page == 1 ? title + "\n\n" : "") + String(repeating: "Page \(page) of the fixture PDF. ", count: 40)
                (body as NSString).draw(in: CGRect(x: 60, y: 60, width: 475, height: 720),
                                        withAttributes: [.font: UIFont.systemFont(ofSize: 12)])
            }
        }
        #else
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 595, height: 842)
        guard let consumer = CGDataConsumer(data: data as CFMutableData), let ctx = CGContext(consumer: consumer, mediaBox: &box, nil) else { return Data() }
        for page in 1...3 {
            ctx.beginPDFPage(nil)
            let g = NSGraphicsContext(cgContext: ctx, flipped: true)
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = g
            ctx.translateBy(x: 0, y: 842); ctx.scaleBy(x: 1, y: -1)
            let body = (page == 1 ? title + "\n\n" : "") + String(repeating: "Page \(page) of the fixture PDF. ", count: 40)
            (body as NSString).draw(in: CGRect(x: 60, y: 60, width: 475, height: 720),
                                    withAttributes: [.font: NSFont.systemFont(ofSize: 12)])
            NSGraphicsContext.restoreGraphicsState()
            ctx.endPDFPage()
        }
        ctx.closePDF()
        return data as Data
        #endif
    }
}
#endif
