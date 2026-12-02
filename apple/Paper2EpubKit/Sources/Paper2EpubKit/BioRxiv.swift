import Foundation

/// bioRxiv / medRxiv preprints through their official API (mirrors core/src/convert/biorxiv.rs).
///
/// The servers' article pages and PDFs sit behind a bot check that only a browser passes (the
/// browser extension can read them; the app doesn't try). What apps may use: `api.biorxiv.org`
/// (`/details/{server}/{doi}`: one entry per version, with the licence and the address of the
/// version's JATS XML) and the XML itself, whose figures are served next to it
/// (`…/{doi suffix}/F1.large.jpg` for the figure with `hwp:id="F1"`, `T1.large.jpg` for a table,
/// `embed/graphic-2.gif` for an equation's graphic, `embed/inline-graphic-1.gif` inline).
///
/// The site may answer "too many requests" (HTTP 429; seen after about fifteen quick requests
/// from curl, not from the apps' clients, which keep their connection): images are fetched a few
/// at a time, figures and tables first, then display equations, then inline ones, and no more
/// once it answers 429. Then Europe PMC's copy is used if it is the same version (Europe PMC has
/// many of these preprints, with figures it serves without a limit); else an equation whose image
/// wasn't downloaded says so in the text ("[equation]"), and a figure keeps its caption.
enum BioRxiv {
    /// A GET returning the response whatever its status (tests pass recorded answers).
    typealias Fetch = @Sendable (URL) async throws -> Net.Response

    /// A bioRxiv / medRxiv DOI: 10.1101/ with a date-numbered ("2025.06.26.661135") or, before
    /// December 2019, six-digit ("657197") suffix, or 10.64898/ (bioRxiv's since 2025). Not Cold
    /// Spring Harbor's journals ("10.1101/gr.275224.120").
    static func isBioRxivDOI(_ doi: String) -> Bool {
        doi.trimmingCharacters(in: .whitespaces)
            .range(of: #"(?i)^10\.(?:1101/(?:\d{6}|\d{4}\.\d{2}\.\d{2}\.\d{6,8})|64898/\S+)$"#, options: .regularExpression) != nil
    }

    /// The version a bioRxiv / medRxiv link or DOI names ("…/2025.06.26.661135v1.full" → 1).
    static func version(in s: String) -> Int? {
        Resolver.firstMatch(#"10\.(?:1101|64898)/[\d.]+v(\d+)"#, in: s, options: [.caseInsensitive]).flatMap { Int($0) }
    }

    /// The servers to ask, likelier first (a medRxiv DOI's last part has eight digits).
    static func servers(_ doi: String) -> [String] {
        let last = doi.split(whereSeparator: { $0 == "." || $0 == "/" }).last.map(String.init) ?? ""
        let medrxiv = doi.hasPrefix("10.1101/") && last.count == 8 && last.allSatisfy(\.isASCII) && last.allSatisfy(\.isNumber)
        return medrxiv ? ["medrxiv", "biorxiv"] : ["biorxiv", "medrxiv"]
    }

    private static func versionNumber(_ e: [String: Any]) -> Int {
        if let s = e["version"] as? String { return Int(s) ?? 0 }
        return (e["version"] as? Int) ?? 0
    }

    /// The entry for `version` (else the latest) of a `/details` answer.
    static func pick(_ details: [String: Any], version: Int?) -> [String: Any]? {
        guard let entries = details["collection"] as? [[String: Any]] else { return nil }
        if let want = version, let e = entries.first(where: { versionNumber($0) == want }) { return e }
        return entries.max { versionNumber($0) < versionNumber($1) }
    }

    private static func str(_ e: [String: Any], _ k: String) -> String {
        ((e[k] as? String) ?? (e[k].map { "\($0)" } ?? "")).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// A licence code of the API as Lunta records licences (a Creative Commons licence's address).
    static func licenseURL(_ code: String) -> String {
        let c = code.trimmingCharacters(in: .whitespaces).lowercased().replacingOccurrences(of: "-", with: "_")
        func cc(_ k: String) -> String { "http://creativecommons.org/licenses/\(k)/4.0/" }
        switch c {
        case "cc_by": return cc("by")
        case "cc_by_nc": return cc("by-nc")
        case "cc_by_nd": return cc("by-nd")
        case "cc_by_nc_nd": return cc("by-nc-nd")
        case "cc_by_sa": return cc("by-sa")
        case "cc_by_nc_sa": return cc("by-nc-sa")
        case "cc0", "cc0_ng": return "http://creativecommons.org/publicdomain/zero/1.0/"
        case "": return ""
        default: return "No reuse allowed without permission (all rights reserved)"
        }
    }

    /// The paper's details from an API entry: title, authors ("Adduri, A. K." → "A. K. Adduri"),
    /// the version's date, DOI, server, licence, abstract, the version's page.
    static func meta(_ e: [String: Any]) -> PaperMeta {
        var m = PaperMeta()
        let server = str(e, "server").isEmpty ? "bioRxiv" : str(e, "server")
        m.title = clean(str(e, "title"))
        m.authors = str(e, "authors").components(separatedBy: ";")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
            .map { a in
                guard let r = a.range(of: ", ") else { return a }
                return "\(a[r.upperBound...].trimmingCharacters(in: .whitespaces)) \(a[..<r.lowerBound].trimmingCharacters(in: .whitespaces))"
            }
        m.date = str(e, "date")
        m.doi = str(e, "doi")
        m.journal = server
        m.abstract = clean(str(e, "abstract"))
        m.license = licenseURL(str(e, "license"))
        let host = server.lowercased() == "medrxiv" ? "www.medrxiv.org" : "www.biorxiv.org"
        let v = str(e, "version")
        if !m.doi.isEmpty, !v.isEmpty { m.url = "https://\(host)/content/\(m.doi)v\(v)" }
        return m
    }

    /// The API's text without its markers for small capitals and the like ("SO_SCPLOWTATEC_SCPLOW"
    /// → "STATE").
    static func clean(_ t: String) -> String {
        t.replacingOccurrences(of: #"[OC]_(?:SCPLOW|FIGEXPANSION|FIG|LINKOUT|TBLEXPANSION|TBL|LIST|LI)"#, with: "", options: .regularExpression)
            .split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
    }

    /// Where the version's XML is served without a redirect, and the folder of its figures.
    static func locations(_ jatsxml: String) -> (xml: String, base: String)? {
        let pattern = #"^https?://(www\.(biorxiv|medrxiv)\.org)/content/(?:(?:biorxiv|medrxiv)/)?(early/.+)\.source\.xml$"#
        guard let re = try? NSRegularExpression(pattern: pattern) else { return nil }
        let s = jatsxml.trimmingCharacters(in: .whitespaces), ns = s as NSString
        guard let m = re.firstMatch(in: s, range: NSRange(location: 0, length: ns.length)) else { return nil }
        let base = "https://\(ns.substring(with: m.range(at: 1)))/content/\(ns.substring(with: m.range(at: 2)))/\(ns.substring(with: m.range(at: 3)))"
        return (base + ".source.xml", base)
    }

    /// What a graphic of the XML shows, in the order its images are fetched.
    enum Kind: Int, Comparable {
        case figure, equation, inline
        static func < (a: Kind, b: Kind) -> Bool { a.rawValue < b.rawValue }
    }

    struct Graphic: Equatable {
        var href: String
        var kind: Kind
        var url: String
    }

    /// Every graphic of the XML with the address of its image, figures and tables first, each
    /// kind in the order of the text. A figure's second graphic has no address the site serves
    /// and is left out.
    static func graphics(_ xml: String, base: String) -> [Graphic] {
        guard let tag = try? NSRegularExpression(pattern: #"<(/?)(fig|table-wrap|disp-formula|inline-formula|graphic|inline-graphic)\b([^>]*)>"#),
              let hwpID = try? NSRegularExpression(pattern: #"(?:^|\s)hwp:id\s*=\s*"([^"]*)""#),
              let hrefRE = try? NSRegularExpression(pattern: #"(?:^|\s)xlink:href\s*=\s*"([^"]*)""#) else { return [] }
        func attr(_ a: String, _ re: NSRegularExpression) -> String? {
            let ns = a as NSString
            guard let m = re.firstMatch(in: a, range: NSRange(location: 0, length: ns.length)) else { return nil }
            return ns.substring(with: m.range(at: 1))
        }
        // open containers: (name, hwp:id, a graphic of it taken)
        var stack: [(name: String, id: String, taken: Bool)] = []
        var out: [Graphic] = []
        var seen = Set<String>()
        let ns = xml as NSString
        for m in tag.matches(in: xml, range: NSRange(location: 0, length: ns.length)) {
            let close = ns.substring(with: m.range(at: 1)) == "/"
            let name = ns.substring(with: m.range(at: 2)), attrs = ns.substring(with: m.range(at: 3))
            if name != "graphic" && name != "inline-graphic" {
                if close {
                    if let i = stack.lastIndex(where: { $0.name == name }) { stack.removeSubrange(i...) }
                } else if !attrs.trimmingCharacters(in: .whitespaces).hasSuffix("/") {
                    stack.append((name, attr(attrs, hwpID) ?? "", false))
                }
                continue
            }
            if close { continue }
            guard let href = attr(attrs, hrefRE), !href.isEmpty, seen.insert(href).inserted else { continue }
            let own = attr(attrs, hwpID) ?? ""
            let formula = stack.last(where: { $0.name == "disp-formula" || $0.name == "inline-formula" })?.name
            if formula == nil, let i = stack.lastIndex(where: { $0.name == "fig" || $0.name == "table-wrap" }) {
                if !stack[i].taken && !stack[i].id.isEmpty {
                    stack[i].taken = true
                    out.append(Graphic(href: href, kind: .figure, url: "\(base)/\(stack[i].id).large.jpg"))
                }
                continue
            }
            if own.isEmpty { continue }
            let kind: Kind = name == "inline-graphic" || formula == "inline-formula" ? .inline : .equation
            out.append(Graphic(href: href, kind: kind, url: "\(base)/embed/\(own).gif"))
        }
        // stable: each kind in the order of the text
        return out.enumerated().sorted { ($0.element.kind, $0.offset) < ($1.element.kind, $1.offset) }.map(\.element)
    }

    /// Images downloaded at a time.
    static let atATime = 4

    /// Downloads the images in order, `atATime` at a time, until the site says "too many
    /// requests": href → image data, and whether the site said so.
    static func download(_ list: [Graphic], fetch: @escaping Fetch, log: (String) -> Void) async -> (got: [String: Data], refused: Bool) {
        var got: [String: Data] = [:]
        if !list.isEmpty { log("Downloading \(list.count) image(s) from the preprint server") }
        for start in stride(from: 0, to: list.count, by: atATime) {
            let chunk = Array(list[start..<min(start + atATime, list.count)])
            let answers = await withTaskGroup(of: (String, Net.Response?).self) { group in
                for g in chunk {
                    group.addTask {
                        guard let u = URL(string: g.url) else { return (g.href, nil) }
                        return (g.href, try? await fetch(u))
                    }
                }
                var out: [(String, Net.Response?)] = []
                for await a in group { out.append(a) }
                return out
            }
            var refused = false
            for (href, r) in answers {
                guard let r else { continue }
                if r.status == 429 { refused = true } else if (200..<300).contains(r.status), Images.isImage(r.data) { got[href] = r.data }
            }
            if refused {
                log("The preprint server allows no more downloads for now; the rest of the images are left out")
                return (got, true)
            }
        }
        return (got, false)
    }

    /// The XML with each equation graphic that has no image replaced by a word saying so (else
    /// the formula would simply be missing from the text).
    static func markMissing(_ xml: String, _ list: [Graphic], _ got: [String: Data]) -> String {
        var missing: [String: Kind] = [:]
        for g in list where g.kind != .figure && got[g.href] == nil { missing[g.href] = g.kind }
        if missing.isEmpty { return xml }
        guard let re = try? NSRegularExpression(pattern: #"<(?:inline-)?graphic\b[^>]*\bxlink:href="([^"]*)"[^>]*/>"#) else { return xml }
        let ns = xml as NSString
        var out = "", last = 0
        for m in re.matches(in: xml, range: NSRange(location: 0, length: ns.length)) {
            guard let kind = missing[ns.substring(with: m.range(at: 1))] else { continue }
            out += ns.substring(with: NSRange(location: last, length: m.range.location - last))
            out += kind == .inline ? "<italic>[equation]</italic>" : "<italic>[Equation image not available]</italic>"
            last = m.range.location + m.range.length
        }
        return out + ns.substring(from: last)
    }

    /// The version number Europe PMC's XML gives (`<article-version article-version-type="number">`).
    static func xmlVersion(_ xml: Data) -> String? {
        let head = String(decoding: xml.prefix(20_000), as: UTF8.self)
        return Resolver.firstMatch(#"<article-version\b[^>]*article-version-type="number"[^>]*>\s*(\d+)\s*<"#, in: head)
    }

    /// The reading view's source for a bioRxiv / medRxiv DOI (`version`, else the latest): the
    /// version's JATS XML with its images; when the site stops answering for images, Europe PMC's
    /// copy of that version if it has one (its figures come without a limit), else the XML with
    /// the images it got.
    static func source(_ doi: String, version: Int?, log: @escaping (String) -> Void) async throws -> Source {
        try await source(doi, version: version, fetch: { try await Net.fetch($0, timeout: 60) },
                         epmc: { try await Resolver.europePMCByQuery("DOI:\"\(doi)\"", what: doi, allowPreprint: true, log: log) },
                         log: log)
    }

    /// `epmc`: Europe PMC's full text for the DOI.
    static func source(_ doi: String, version: Int?, fetch: @escaping Fetch, epmc: () async throws -> Source,
                       log: @escaping (String) -> Void) async throws -> Source {
        log("Looking up \(doi) at bioRxiv")
        var entry: [String: Any]?
        var versions = 0
        var last: Error = fail("bioRxiv and medRxiv don't know \(doi)")
        for server in servers(doi) {
            guard let u = URL(string: "https://api.biorxiv.org/details/\(server)/\(doi)") else { continue }
            do {
                let r = try await fetch(u)
                guard (200..<300).contains(r.status) else { last = fail("api.biorxiv.org answered HTTP \(r.status)"); continue }
                guard let j = try JSONSerialization.jsonObject(with: r.data) as? [String: Any] else { continue }
                if let e = pick(j, version: version) {
                    versions = (j["collection"] as? [Any])?.count ?? 0
                    entry = e
                    break
                }
            } catch { last = error }
        }
        guard let e = entry else { throw last }
        var m = meta(e)
        let v = str(e, "version")
        let server = m.journal

        let jatsxml = str(e, "jatsxml")
        if jatsxml.isEmpty { throw fail("\(server) has no XML version of \(doi)") }
        let (direct, base) = locations(jatsxml) ?? (jatsxml, jatsxml.replacingOccurrences(of: ".source.xml", with: ""))
        log("Downloading the XML of \(doi) v\(v) from \(server)")
        var xml: Data?
        for s in direct == jatsxml ? [direct] : [direct, jatsxml] {
            guard let u = URL(string: s), let r = try? await fetch(u) else { continue }
            if (200..<300).contains(r.status), Sniff.kind(r.data) == "jats" { xml = r.data; break }
            if r.status == 429 { throw fail("\(server) allows no more downloads for now; try again in a few minutes.") }
        }
        guard let xml else { throw fail("\(server) returned no XML for \(doi)") }
        let text = String(decoding: xml, as: UTF8.self)
        if !text.contains("<body") { throw fail("\(server)'s XML of \(doi) has only the abstract") }
        let list = graphics(text, base: base)
        let (got, refused) = await download(list, fetch: fetch, log: log)
        if refused, let src = try? await epmc(), case .jats(let data, let assets, let their, let label) = src {
            // Europe PMC's copy of the same version: all its figures, no limit
            let same = xmlVersion(data).map { $0 == v } ?? (versions == 1)
            if same {
                log("Europe PMC has version \(v) of \(doi)")
                var mm = m
                mm.merge(their)
                return .jats(data, assets: assets, meta: mm, label: label)
            }
            log("Europe PMC's copy of \(doi) isn't version \(v)")
        }
        let marked = markMissing(text, list, got)
        if m.url.isEmpty { m.url = "https://doi.org/\(doi)" }
        return .jats(Data(marked.utf8), assets: .fetched(got), meta: m, label: "\(server) XML (version \(v))")
    }
}
