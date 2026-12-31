import Foundation
import Network
import LuntaCore
import Paper2EpubKit

/// Local endpoint for the Lunta browser extension, on 127.0.0.1:47480 only.
///
///   GET  /status?doi=…&title=…   → {"inLibrary":bool,"id":…,"hasPdf":bool,"hasReadingView":bool,"title":…}
///   GET /folders, /tags → [{id, name, path}], [name]
///   POST /save   {doi,pmid,pmcid,title,authors,journal,date,url,abstract,findPdf?,folder?,tags?,note?} → status
///   POST /lookup {items:[{doi?,pmid?,title?}]} → {results:[status]}
///   POST /save-many {items:[meta],folder?,tags?} → {results:[status or {error}]} (up to 50)
///   POST /findpdf?id=…  → looks for a free, legal PDF of the paper; status JSON
///   POST /pdf?id=…   (body: PDF bytes)                          → status JSON
///   POST /pdf?name=… (no id: add / match a standalone PDF)        → status JSON
///   POST /fulltext[?dryRun=1]  {url, html, liveHtml?, doi?, title?, images:[{urls:[…], base64}],
///                               imagesSkipped?, dryRun?}
///        "Use this page's full text": the article page (as the server sent it; `liveHtml` as the
///        browser shows it, tried if `html` can't be converted) becomes the paper's reading view;
///        figures come from `images` (fetched by the browser with the reader's access).
///        → status JSON + {outcome: added|attached|replaced|kept|unchanged, message, words, images,
///          highlights, unmatched:[quotes], backup?, notes, reader, dryRun}; 422 + {error} if the
///          page can't be made into a reading view.
///   GET  /cite/status, /cite/search?q=…, /cite/styles?q=…; POST /cite/bibliography, /cite/render,
///        and for Resolve Citations /cite/placeholders, /cite/suggest, /cite/add
///        Citing in Google Docs from the extension: the citation API's answers (CitationAPI, as
///        the Word and Google Docs add-ins get them on https://localhost:47481/api/…).
///   POST /gdocs {op, docId, …}  Citing in Google Docs from Safari, which can't sign in to Google
///        itself: the extension's panel requests (status, connect, disconnect, state, update,
///        prepareInsert, finishInsert, details, editCitation), answered by this app signed in to
///        Google (GoogleDocsAuth) with the extension's own code (GoogleDocsScript). 200 + the
///        answer, or {error, kind} as the extension's background script gives them.
///
///   POST /pair/begin {browser}, POST /pair {code, browser} → {key}, GET /pair/status → {paired},
///        POST /pair/forget: pairing the extension (ExtensionPairing)
///
/// Only the paired browser extension is answered: every request but /pair… must carry the key it
/// got when it paired (X-Lunta-Key; 401 {error, pair: true} without it), a request with a web
/// page's Origin is refused, and so is any Host but 127.0.0.1 / localhost on this port (a web
/// page's own name pointed here, DNS rebinding).
@MainActor
final class ExtensionServer {
    /// 47480; a Debug build may be given another with `-extensionPort <n>` (to test beside the real app).
    static let port: UInt16 = {
        #if DEBUG
        let a = ProcessInfo.processInfo.arguments
        if let i = a.firstIndex(of: "-extensionPort"), i + 1 < a.count, let p = UInt16(a[i + 1]) { return p }
        #endif
        return 47480
    }()
    private var listener: NWListener?
    private var pagesInProgress = Set<String>()
    private weak var model: LibraryModel?
    private var citationAPI: CitationAPI?
    private var googleDocs: GoogleDocsSafari?

    init(model: LibraryModel) {
        self.model = model
    }

    func start() {
        let params = NWParameters.tcp
        params.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: Self.port)!)
        params.allowLocalEndpointReuse = true
        guard let l = try? NWListener(using: params) else { return }
        l.newConnectionHandler = { [weak self] conn in
            Task { @MainActor in self?.handle(conn) }
        }
        l.start(queue: .main)
        listener = l
    }

    // MARK: - HTTP plumbing

    private struct Request {
        var method = ""
        var path = ""
        var query: [String: String] = [:]
        var headers: [String: String] = [:]
        var body = Data()
    }

    private func handle(_ conn: NWConnection) {
        conn.start(queue: .main)
        receive(conn, buffer: Data())
    }

    private func receive(_ conn: NWConnection, buffer: Data) {
        conn.receive(minimumIncompleteLength: 1, maximumLength: 1 << 20) { [weak self] data, _, done, error in
            Task { @MainActor in
                guard let self else { return }
                var buf = buffer
                if let data { buf.append(data) }
                if let req = Self.parse(buf) {
                    let (status, json) = await self.route(req)
                    self.respond(conn, status: status, json: json, origin: req.headers["origin"])
                } else if done || error != nil || buf.count > 300 * 1024 * 1024 {
                    conn.cancel()
                } else {
                    self.receive(conn, buffer: buf)
                }
            }
        }
    }

    /// Returns a request once headers and the full body (per Content-Length) have arrived.
    private static func parse(_ d: Data) -> Request? {
        guard let headEnd = d.range(of: Data("\r\n\r\n".utf8)) else { return nil }
        let head = String(decoding: d[..<headEnd.lowerBound], as: UTF8.self)
        var lines = head.components(separatedBy: "\r\n")
        let first = lines.removeFirst().split(separator: " ")
        guard first.count >= 2 else { return nil }
        var r = Request()
        r.method = String(first[0])
        let target = String(first[1])
        let comps = URLComponents(string: "http://x\(target)")
        r.path = comps?.path ?? target
        for q in comps?.queryItems ?? [] { r.query[q.name] = q.value ?? "" }
        for l in lines {
            if let i = l.firstIndex(of: ":") {
                r.headers[l[..<i].lowercased()] = l[l.index(after: i)...].trimmingCharacters(in: .whitespaces)
            }
        }
        let len = Int(r.headers["content-length"] ?? "0") ?? 0
        let bodyStart = headEnd.upperBound
        guard d.count - bodyStart >= len else { return nil }
        r.body = d.subdata(in: bodyStart..<(bodyStart + len))
        return r
    }

    private func respond(_ conn: NWConnection, status: Int, json: Any, origin: String?) {
        let body = (try? JSONSerialization.data(withJSONObject: json)) ?? Data("{}".utf8)
        var head = "HTTP/1.1 \(status) \(status == 200 ? "OK" : "Error")\r\n"
        head += "Content-Type: application/json\r\nContent-Length: \(body.count)\r\nConnection: close\r\n"
        if let origin, origin.hasPrefix("chrome-extension://") || origin.hasPrefix("safari-web-extension://") || origin.hasPrefix("moz-extension://") {
            head += "Access-Control-Allow-Origin: \(origin)\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\n"
            head += "Access-Control-Allow-Headers: Content-Type, X-Margins-Client, X-Lunta-Key\r\nAccess-Control-Allow-Private-Network: true\r\n"
        }
        head += "\r\n"
        var out = Data(head.utf8)
        out.append(body)
        conn.send(content: out, completion: .contentProcessed { _ in conn.cancel() })
    }

    // MARK: - Routes

    /// /pair…: the extension asks for the code to be shown, sends the code typed, checks or forgets its key.
    private func pairRoute(_ r: Request) -> (Int, Any) {
        let pairing = ExtensionPairing.shared
        let body = (try? JSONSerialization.jsonObject(with: r.body)) as? [String: Any] ?? [:]
        let browser = body["browser"] as? String ?? ""
        let origin = r.headers["origin"] ?? ""
        let key = r.headers["x-lunta-key"] ?? ""
        switch (r.method, r.path) {
        case ("GET", "/pair/status"):
            return (200, ["pairing": true, "paired": pairing.check(key: key, origin: origin) != nil])
        case ("POST", "/pair/begin"):
            guard let shown = pairing.showCodeWindow(browser: browser, byUser: false) else {
                return (403, ["error": ExtensionPairing.PairError.locked.message, "kind": "again"])
            }
            return (200, ["ok": true, "expiresIn": max(0, Int(shown.expires.timeIntervalSinceNow))])
        case ("POST", "/pair"):
            switch pairing.finish(code: body["code"] as? String ?? "", browser: browser, origin: origin) {
            case .success(let (key, p)): return (200, ["key": key, "id": p.id, "browser": p.browser])
            case .failure(let e): return (403, ["error": e.message, "kind": e == .tooMany || e == .locked ? "again" : "code"])
            }
        case ("POST", "/pair/forget"):
            if let p = pairing.check(key: key, origin: origin) { pairing.unpair(p.id) }
            return (200, ["ok": true])
        default:
            return (404, ["error": "not found"])
        }
    }

    private func route(_ r: Request) async -> (Int, Any) {
        #if DEBUG
        // test hook, scratch library only (`-testLibrary`): the code shown, for scripted checks
        if r.method == "GET", r.path == "/debug/paircode", LibraryModel.testLibrary != nil {
            return (200, ["code": ExtensionPairing.shared.shown?.code ?? ""])
        }
        #endif
        if let refused = ExtensionPairing.shared.gate(method: r.method, path: r.path, headers: r.headers, port: Self.port) { return refused }
        if r.path == "/pair" || r.path.hasPrefix("/pair/") { return pairRoute(r) }
        guard let model else { return (503, ["error": "library not open"]) }
        if r.path.hasPrefix("/cite/") { return await cite(model, r) }
        if r.method == "POST", r.path == "/gdocs" {
            guard let msg = try? JSONSerialization.jsonObject(with: r.body) as? [String: Any] else { return (400, ["error": "bad JSON"]) }
            return (200, await docs(model).answer(msg))
        }
        switch (r.method, r.path) {
        case ("GET", "/status"):
            let url = r.query["url"] ?? ""
            return (200, status(of: model.findPaper(doi: r.query["doi"] ?? "", title: r.query["title"] ?? "", pmid: r.query["pmid"] ?? "")
                                 ?? (url.isEmpty ? nil : model.lib.findByUrl(url: url).flatMap { $0.keepFromAi || $0.noLookups ? nil : $0 })))
        case ("POST", "/webpage"):
            // a web page or blog post (no paper on it): saved with the page as the browser has it
            guard let j = try? JSONSerialization.jsonObject(with: r.body) as? [String: Any],
                  let url = j["url"] as? String, url.hasPrefix("http") else { return (400, ["error": "Expected the page's address."]) }
            switch await model.addWebPage(url, html: j["html"] as? String) {
            case .success(let id):
                var out = status(of: model.paper(id))
                out["message"] = model.paper(id)?.hasEpub == true ? "Saved as a web page, with a reading view." : "Saved as a web page (too little text for a reading view)."
                return (200, out)
            case .failure(let e):
                return (422, ["error": e.readable])
            }
        case ("GET", "/folders"):
            return (200, model.extensionFolders)
        case ("GET", "/tags"):
            return (200, model.tags)
        case ("POST", "/lookup"), ("POST", "/save-many"):
            guard let j = try? JSONSerialization.jsonObject(with: r.body) as? [String: Any],
                  let items = j["items"] as? [[String: Any]] else { return (400, ["error": "Expected a list of papers."]) }
            if r.path == "/lookup" {
                let queries = items.map { item in
                    let str = { (k: String) in (item[k] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
                    return BrowserPaperQuery(doi: str("doi"), pmid: str("pmid"), title: str("title"))
                }
                let lib = model.lib
                let matches = await Task.detached { lib.lookupBrowserPapers(items: queries) }.value
                let results = matches.map { status(of: $0) }
                return (200, ["results": results])
            }
            guard items.count <= 50 else { return (400, ["error": "Save up to 50 papers at a time."]) }
            let options = j.filter { $0.key == "folder" || $0.key == "tags" }
            var results: [[String: Any]] = []
            for item in items {
                // Space out online lookups, including across successive requests from the panel.
                try? await Task.sleep(nanoseconds: 350_000_000)
                let (_, result) = await saveOne(model, item, options: options)
                results.append(result)
            }
            return (200, ["results": results])
        case ("POST", "/save"):
            guard let j = try? JSONSerialization.jsonObject(with: r.body) as? [String: Any] else { return (400, ["error": "bad JSON"]) }
            return await saveOne(model, j, options: j)
        case ("POST", "/open"):
            // the panel's Open: no lunta:// link, which Safari asks about on every site
            guard let id = r.query["id"], model.paper(id) != nil else { return (404, ["error": "unknown paper"]) }
            NotificationCenter.default.post(name: .luntaOpenPaper, object: id)
            return (200, ["ok": true])
        case ("POST", "/findpdf"):
            guard let id = r.query["id"], model.paper(id) != nil else { return (404, ["error": "unknown paper"]) }
            if model.paper(id)?.hasPdf == false { _ = await model.findPDF(id) }
            return (200, status(of: model.paper(id)))
        case ("POST", "/pdf"):
            guard r.body.starts(with: Data("%PDF".utf8)) else { return (400, ["error": "not a PDF"]) }
            guard let id = r.query["id"], !id.isEmpty else {
                // a PDF on its own (e.g. open in Chrome's viewer): add it as a new paper or match it by DOI
                let name = r.query["name"] ?? "paper.pdf"
                let p = await model.addPDF(r.body, name: name)
                model.reload()
                return (p == nil ? 500 : 200, status(of: p))
            }
            guard model.paper(id) != nil else { return (404, ["error": "unknown paper"]) }
            let lib = model.lib
            let data = r.body
            // (only if it has none: saving from the browser never replaces a PDF, which has its
            // highlights; Replace PDF in Lunta does, after asking)
            _ = try? await Task.detached { try lib.addMissingFiles(id: id, pdf: data, epub: nil, fulltext: nil) }.value
            model.reload()
            Task { if model.paper(id)?.hasEpub == false { await model.makeReadingView(id); model.reload() } }
            return (200, status(of: model.paper(id)))
        case ("POST", "/fulltext"):
            return await fullText(model, r)
        #if DEBUG
        // test hooks, scratch library only (`-testLibrary`): highlight a quote, inspect a paper
        case ("POST", "/debug/highlight") where LibraryModel.testLibrary != nil:
            guard let j = try? JSONSerialization.jsonObject(with: r.body) as? [String: Any],
                  let id = j["id"] as? String, let quote = j["quote"] as? String else { return (400, ["error": "bad JSON"]) }
            do {
                let a = try model.lib.addHighlight(paper: id, quote: quote, before: nil, color: "yellow", note: "")
                return (200, ["id": a.id, "position": a.position, "location": a.location])
            } catch { return (422, ["error": error.readable]) }
        case ("GET", "/debug/paper") where LibraryModel.testLibrary != nil:
            guard let id = r.query["id"], let p = model.paper(id) else { return (404, ["error": "unknown paper"]) }
            let epubSize = model.fileURL(id, .epub).flatMap { try? FileManager.default.attributesOfItem(atPath: $0.path)[.size] as? Int } ?? 0
            return (200, ["title": p.meta.title, "doi": p.meta.doi, "hasEpub": p.hasEpub, "epubBytes": epubSize,
                          "annotations": model.lib.annotations(paper: id).count])
        #endif
        default:
            return (404, ["error": "not found"])
        }
    }

    private func saveOne(_ model: LibraryModel, _ meta: [String: Any], options: [String: Any]) async -> (Int, [String: Any]) {
        if let folder = options["folder"] as? String, !folder.isEmpty, !model.collections.contains(where: { $0.id == folder }) {
            return (422, ["error": "That folder is gone. Choose another folder."])
        }
        let p: Paper
        switch await model.saveFromPageExplained(meta) {
        case .success(let saved): p = saved
        case .failure(let why): return (422, ["error": why.message])
        }
        if options["folder"] != nil || options["tags"] != nil || options["note"] != nil {
            defer { model.reload() }
            do { try model.fileFromBrowser(p.id, options: options) }
            catch { return (422, ["error": "The paper was saved, but Lunta couldn't file it: \(error.readable)"]) }
        }
        if !p.hasPdf, meta["findPdf"] as? Bool == true { _ = await model.findPDF(p.id) }
        return (200, status(of: model.paper(p.id)))
    }

    /// Citing in Google Docs: /cite/… answered by the citation API as /api/… (off the main thread:
    /// the first use of a journal style downloads it).
    private func cite(_ model: LibraryModel, _ r: Request) async -> (Int, Any) {
        let out = await citeAnswer(model, method: r.method, path: String(r.path.dropFirst("/cite/".count)), query: r.query, body: r.body)
        let json = (try? JSONSerialization.jsonObject(with: out.body)) ?? ["error": "Lunta’s answer couldn’t be read."]
        return (out.status, json)
    }

    private func citeAnswer(_ model: LibraryModel, method: String, path: String, query: [String: String] = [:], body: Data) async -> CitationResponse {
        let api = citationAPI ?? CitationAPI(library: model.lib, cacheDir: CitationServer.cslCache, token: "")
        if citationAPI == nil { api.paperAdded = CitationServer.paperAdded(model) }
        citationAPI = api
        let req = CitationRequest(method: method, path: "/api/" + path, query: query, body: body)
        let count = model.counts.all
        return await Task.detached { api.answerTrusted(req, paperCount: count) }.value
    }

    /// Google Docs for Safari: the app's Google account, the extension's code, Lunta's citation API.
    private func docs(_ model: LibraryModel) -> GoogleDocsSafari {
        if let googleDocs { return googleDocs }
        let g = GoogleDocsSafari(account: GoogleDocsAuth.shared, scripts: { Self.googleDocsScripts() },
            lunta: { [weak self, weak model] path, body in
                guard let self, let model else { return (503, Data("{\"error\":\"library not open\"}".utf8)) }
                let p = path.hasPrefix("/") ? String(path.dropFirst()) : path
                let out = await self.citeAnswer(model, method: body == nil ? "GET" : "POST", path: p, body: body ?? Data())
                return (out.status, out.body)
            },
            papers: { [weak model] in model?.counts.all ?? 0 })
        g.luntaAPI = CitationAPI.version
        googleDocs = g
        return g
    }

    /// The extension's gdocs/ folder, as the Safari extension in this app has it (copied there from
    /// extension/ at build time). Debug: `-gdocsScripts <folder>` (e.g. the repository's extension/gdocs).
    static func googleDocsScripts() -> URL? {
        #if DEBUG
        let a = ProcessInfo.processInfo.arguments
        if let i = a.firstIndex(of: "-gdocsScripts"), i + 1 < a.count { return URL(fileURLWithPath: a[i + 1], isDirectory: true) }
        #endif
        let fm = FileManager.default
        guard let plugins = Bundle.main.builtInPlugInsURL,
              let list = try? fm.contentsOfDirectory(at: plugins, includingPropertiesForKeys: nil) else { return nil }
        for appex in list where appex.pathExtension == "appex" {
            let dir = appex.appendingPathComponent("Contents/Resources/gdocs", isDirectory: true)
            if fm.fileExists(atPath: dir.appendingPathComponent("app-host.js").path) { return dir }
        }
        return nil
    }

    private func fullText(_ model: LibraryModel, _ r: Request) async -> (Int, Any) {
        let body = r.body
        // large (the page and its figures): decoded off the main thread
        let parsed: (PageSubmission, Bool)? = await Task.detached { () -> (PageSubmission, Bool)? in
            guard let j = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
                  let html = j["html"] as? String ?? j["liveHtml"] as? String, !html.isEmpty else { return nil }
            var images: [PageImage] = []
            for i in (j["images"] as? [[String: Any]]) ?? [] {
                guard let b = i["base64"] as? String, let d = Data(base64Encoded: b), !d.isEmpty else { continue }
                let urls = ((i["urls"] as? [String]) ?? []) + [(i["url"] as? String)].compactMap { $0 }
                images.append(PageImage(urls: urls, data: d))
            }
            let sub = PageSubmission(html: html, liveHTML: j["liveHtml"] as? String, url: (j["url"] as? String).flatMap(URL.init(string:)),
                                     doi: (j["doi"] as? String) ?? "", title: (j["title"] as? String) ?? "", images: images,
                                     imagesSkipped: (j["imagesSkipped"] as? Int) ?? 0)
            return (sub, (j["dryRun"] as? Bool) ?? false)
        }.value
        guard let (sub, dryInBody) = parsed else { return (400, ["error": "Expected JSON with the page's html."]) }
        let dry = dryInBody || r.query["dryRun"] == "1"
        let key = sub.url?.absoluteString ?? sub.doi
        guard pagesInProgress.insert(key).inserted else { return (409, ["error": "Lunta is already working on this page."]) }
        defer { pagesInProgress.remove(key) }
        do {
            let o = try await model.usePageFullText(sub, dryRun: dry)
            var j = status(of: o.paperID.flatMap { model.paper($0) })
            for (k, v) in o.json { j[k] = v }
            return (200, j)
        } catch {
            return (422, ["error": error.readable])
        }
    }

    private func status(of p: Paper?) -> [String: Any] {
        guard let p else { return ["inLibrary": false] }
        return ["inLibrary": true, "id": p.id, "title": p.meta.title, "hasPdf": p.hasPdf, "hasReadingView": p.hasEpub]
    }
}
