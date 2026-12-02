import CoreGraphics
import ImageIO
import XCTest
@testable import Paper2EpubKit

/// bioRxiv / medRxiv offline: recorded answers of api.biorxiv.org and a recorded bioRxiv XML
/// (10.1101/657197, CC BY), shared with the core's tests (core/src/convert/testdata).
final class BioRxivTests: XCTestCase {
    static let testdata = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("core/src/convert/testdata")

    func fixture(_ name: String) throws -> Data { try Data(contentsOf: Self.testdata.appendingPathComponent(name)) }

    func json(_ name: String) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: fixture(name)) as? [String: Any])
    }

    static func response(_ data: Data, _ status: Int = 200, _ url: URL) -> Net.Response {
        Net.Response(data: data, status: status, url: url, contentType: "")
    }

    func testWhichDOIsAndVersions() throws {
        for d in ["10.1101/2025.06.26.661135", "10.1101/657197", "10.1101/2020.04.14.20062463", "10.64898/2026.03.10.710790"] {
            XCTAssertTrue(BioRxiv.isBioRxivDOI(d), d)
        }
        for d in ["10.1101/gr.275224.120", "10.1101/cshperspect.a000001", "10.1038/nature12373", "10.48550/arXiv.1706.03762"] {
            XCTAssertFalse(BioRxiv.isBioRxivDOI(d), d)
        }
        XCTAssertEqual(BioRxiv.version(in: "https://www.biorxiv.org/content/10.1101/2025.06.26.661135v1.full"), 1)
        XCTAssertEqual(BioRxiv.version(in: "https://www.medrxiv.org/content/10.1101/2020.04.14.20062463v2.full-text"), 2)
        XCTAssertEqual(BioRxiv.version(in: "10.1101/657197v3"), 3)
        XCTAssertNil(BioRxiv.version(in: "10.1101/2025.06.26.661135"))
        let c = try Resolver.candidates(for: "https://www.biorxiv.org/content/10.1101/2025.06.26.661135v1", log: { _ in })
        XCTAssertEqual(c.map(\.label), ["bioRxiv XML for 10.1101/2025.06.26.661135", "Europe PMC full text for 10.1101/2025.06.26.661135"])
        XCTAssertEqual(try Resolver.candidates(for: "10.1101/gr.275224.120", log: { _ in }).map(\.label), ["Europe PMC full text for 10.1101/gr.275224.120"])
        XCTAssertEqual(BioRxiv.servers("10.1101/2020.04.14.20062463"), ["medrxiv", "biorxiv"])
        XCTAssertEqual(BioRxiv.servers("10.1101/2025.06.26.661135"), ["biorxiv", "medrxiv"])
    }

    func testVersionsAndDetails() throws {
        let d = try json("biorxiv-661135-details.json")
        let latest = try XCTUnwrap(BioRxiv.pick(d, version: nil))
        XCTAssertEqual(latest["version"] as? String, "2")
        XCTAssertEqual(latest["jatsxml"] as? String, "https://www.biorxiv.org/content/early/2025/07/10/2025.06.26.661135.source.xml")
        XCTAssertEqual(BioRxiv.pick(d, version: 1)?["date"] as? String, "2025-06-27")
        XCTAssertEqual(BioRxiv.pick(d, version: 9)?["version"] as? String, "2")
        XCTAssertNil(BioRxiv.pick(["collection": [Any]()], version: nil))

        let m = BioRxiv.meta(latest)
        XCTAssertEqual(m.title, "Predicting cellular responses to perturbation across diverse contexts with STATE")
        XCTAssertEqual(m.authors.count, 27)
        XCTAssertEqual(m.authors.first, "A. K. Adduri")
        XCTAssertEqual(m.authors.last, "Y. H. Roohani")
        XCTAssertEqual(m.date, "2025-07-10")
        XCTAssertEqual(m.doi, "10.1101/2025.06.26.661135")
        XCTAssertEqual(m.journal, "bioRxiv")
        XCTAssertEqual(m.license, "http://creativecommons.org/licenses/by/4.0/")
        XCTAssertEqual(m.url, "https://www.biorxiv.org/content/10.1101/2025.06.26.661135v2")
        XCTAssertTrue(m.abstract.contains("we introduce STATE, a transformer"), m.abstract)
        XCTAssertFalse(m.abstract.contains("SCPLOW"))

        let med = BioRxiv.meta(try XCTUnwrap(BioRxiv.pick(try json("medrxiv-20062463-details.json"), version: nil)))
        XCTAssertEqual(med.journal, "medRxiv")
        XCTAssertEqual(med.license, "http://creativecommons.org/licenses/by-nc-nd/4.0/")
        XCTAssertEqual(med.url, "https://www.medrxiv.org/content/10.1101/2020.04.14.20062463v2")
        XCTAssertEqual(BioRxiv.licenseURL("cc0"), "http://creativecommons.org/publicdomain/zero/1.0/")
        XCTAssertEqual(BioRxiv.licenseURL("none"), "No reuse allowed without permission (all rights reserved)")

        let l = try XCTUnwrap(BioRxiv.locations("https://www.biorxiv.org/content/early/2025/07/10/2025.06.26.661135.source.xml"))
        XCTAssertEqual(l.xml, "https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135.source.xml")
        XCTAssertEqual(l.base, "https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135")
        XCTAssertEqual(BioRxiv.locations("https://www.medrxiv.org/content/early/2020/04/30/2020.04.14.20062463.source.xml")?.base,
                       "https://www.medrxiv.org/content/medrxiv/early/2020/04/30/2020.04.14.20062463")
    }

    /// An excerpt of 10.1101/2025.06.26.661135v2 (CC BY): a figure, a display equation, an inline one.
    static let equations = #"""
    <article xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:hwp="org.highwire.hpp"><front><article-meta><title-group><article-title>STATE</article-title></title-group></article-meta></front><body><sec id="s1" hwp:id="sec-1"><title>Results</title><p hwp:id="p-13">we approximate <italic toggle="yes">X</italic> as
    <disp-formula id="eqn1" hwp:id="disp-formula-1" hwp:rev-id="xref-disp-formula-1-1">
    <graphic xlink:href="661135v2_eqn1.gif" position="float" orientation="portrait" hwp:id="graphic-2"/>
    </disp-formula>
    where</p><p hwp:id="p-15"><inline-formula hwp:id="inline-formula-1"><inline-graphic xlink:href="661135v2_inline1.gif" hwp:id="inline-graphic-1"/></inline-formula>: True effect caused by perturbation.</p>
    <fig id="fig1" position="float" fig-type="figure" orientation="portrait" hwp:id="F1"><label>Figure 1:</label><caption hwp:id="caption-1"><title hwp:id="title-5">The model.</title></caption><graphic xlink:href="661135v2_fig1" position="float" orientation="portrait" hwp:id="graphic-1"/><graphic xlink:href="661135v2_fig1a" position="float" orientation="portrait" hwp:id="graphic-9"/></fig>
    </sec></body></article>
    """#

    func testImageAddresses() throws {
        let base = "https://www.biorxiv.org/content/biorxiv/early/2025/07/10/2025.06.26.661135"
        XCTAssertEqual(BioRxiv.graphics(Self.equations, base: base), [
            .init(href: "661135v2_fig1", kind: .figure, url: "\(base)/F1.large.jpg"),
            .init(href: "661135v2_eqn1.gif", kind: .equation, url: "\(base)/embed/graphic-2.gif"),
            .init(href: "661135v2_inline1.gif", kind: .inline, url: "\(base)/embed/inline-graphic-1.gif"),
        ])
        let xml = String(decoding: try fixture("biorxiv-657197v1.source.xml"), as: UTF8.self)
        let b = "https://www.biorxiv.org/content/biorxiv/early/2019/06/03/657197"
        let g = BioRxiv.graphics(xml, base: b)
        XCTAssertEqual(g.count, 9)
        XCTAssertTrue(g.allSatisfy { $0.kind == .figure })
        XCTAssertEqual(g[0], .init(href: "657197v1_tbl1", kind: .figure, url: "\(b)/T1.large.jpg"))
        XCTAssertEqual(g[2], .init(href: "657197v1_fig1", kind: .figure, url: "\(b)/F1.large.jpg"))
        XCTAssertEqual(g[8].url, "\(b)/T4.large.jpg")

        let marked = BioRxiv.markMissing(Self.equations, BioRxiv.graphics(Self.equations, base: base), [:])
        XCTAssertTrue(marked.contains("<italic>[Equation image not available]</italic>"), marked)
        XCTAssertTrue(marked.contains("<inline-formula hwp:id=\"inline-formula-1\"><italic>[equation]</italic></inline-formula>"))
        XCTAssertTrue(marked.contains("xlink:href=\"661135v2_fig1\""))
    }

    /// The whole source: details, XML, images one at a time until the site answers 429; then the book.
    func testSourceFromRecordedAnswers() async throws {
        let details = try fixture("biorxiv-657197-details.json"), xml = try fixture("biorxiv-657197v1.source.xml")
        let jpeg = Self.jpegData()
        let asked = Asked()
        let fetch: BioRxiv.Fetch = { u in
            let s = u.absoluteString
            _ = await asked.add(s)
            // the first five images (two tables, a figure, a table, a figure), then "too many requests"
            let allowed = ["/T1.large.jpg", "/T2.large.jpg", "/F1.large.jpg", "/T3.large.jpg", "/F2.large.jpg"]
            switch s {
            case "https://api.biorxiv.org/details/biorxiv/10.1101/657197": return Self.response(details, 200, u)
            case "https://www.biorxiv.org/content/biorxiv/early/2019/06/03/657197.source.xml": return Self.response(xml, 200, u)
            case _ where allowed.contains(where: { s.hasSuffix($0) }): return Self.response(jpeg, 200, u)
            case _ where s.hasSuffix(".large.jpg"): return Self.response(Data("Too Many Requests".utf8), 429, u)
            default: return Self.response(Data(), 404, u)
            }
        }
        let src = try await BioRxiv.source("10.1101/657197", version: nil, fetch: fetch,
                                           epmc: { throw fail("Europe PMC does not know it") }, log: { _ in })
        guard case .jats(_, _, let m, let label) = src else { return XCTFail("not JATS") }
        XCTAssertEqual(label, "bioRxiv XML (version 1)")
        XCTAssertEqual(m.url, "https://www.biorxiv.org/content/10.1101/657197v1")
        // one XML request (no redirect), images four at a time: the second four were refused (one
        // taken), nothing more is asked
        let a = await asked.list
        XCTAssertEqual(a.count, 1 + 1 + 8, "\(a)")
        XCTAssertFalse(a.contains { $0.hasSuffix("/T4.large.jpg") }, "\(a)")

        let book = try await Paper2Epub.build(src, log: { _ in })
        XCTAssertEqual(book.meta.title, "Comparative metagenome-assembled genome analysis of Lachnovaginosum genomospecies, formerly known as BVAB1")
        XCTAssertEqual(book.meta.doi, "10.1101/657197")
        XCTAssertEqual(book.meta.journal, "bioRxiv")
        XCTAssertEqual(book.meta.license, "http://creativecommons.org/licenses/by/4.0/")
        XCTAssertEqual(book.meta.url, "https://www.biorxiv.org/content/10.1101/657197v1")
        XCTAssertFalse(book.meta.authors.isEmpty)
        XCTAssertEqual(book.images.count, 5)
        let html = book.chapters.map(\.html).joined()
        XCTAssertEqual(html.components(separatedBy: "<figure").count - 1, 5, "five figures")
        XCTAssertEqual(html.components(separatedBy: "class=\"table-wrap\"").count - 1, 4, "four tables (images)")
        XCTAssertEqual(html.components(separatedBy: "<img ").count - 1, 5, "three tables' and two figures' images, before the limit")
        XCTAssertEqual(html.components(separatedBy: "Figure image not available").count - 1, 3)
        XCTAssertTrue(book.notes.contains { $0.contains("could not be downloaded; captions are kept") }, "\(book.notes)")
        let refs = html.components(separatedBy: "<ol class=\"refs\">").dropFirst().first ?? ""
        XCTAssertEqual(refs.components(separatedBy: "<li").count - 1, 49)
    }

    /// When the site refuses images, Europe PMC's copy is used if it is the same version (its
    /// figures have no limit); it isn't asked otherwise.
    func testEuropePMCCopyWhenImagesAreRefused() async throws {
        let details = try fixture("medrxiv-20062463-details.json"), xml = try fixture("biorxiv-657197v1.source.xml")
        let jpeg = Self.jpegData()
        let refuse = Flag()
        let fetch: BioRxiv.Fetch = { u in
            switch u.absoluteString {
            case "https://api.biorxiv.org/details/medrxiv/10.1101/2020.04.14.20062463": return Self.response(details, 200, u)
            // (another paper's XML will do: what matters is where it comes from)
            case "https://www.medrxiv.org/content/medrxiv/early/2020/04/30/2020.04.14.20062463.source.xml",
                 "https://www.medrxiv.org/content/medrxiv/early/2020/04/17/2020.04.14.20062463.source.xml": return Self.response(xml, 200, u)
            case let s where s.hasSuffix(".large.jpg"):
                return await refuse.on ? Self.response(Data("Too Many Requests".utf8), 429, u) : Self.response(jpeg, 200, u)
            default: return Self.response(Data(), 404, u)
            }
        }
        func epmcXML(_ v: String) -> Data {
            Data(#"<article><front><article-meta><article-version-alternatives><article-version article-version-type="status">preprint</article-version><article-version article-version-type="number">\#(v)</article-version></article-version-alternatives></article-meta></front></article>"#.utf8)
        }
        let askedEPMC = Asked()
        func epmc(_ v: String) -> () async throws -> Source {
            { _ = await askedEPMC.add("epmc"); var m = PaperMeta(); m.title = "From Europe PMC"; return .jats(epmcXML(v), assets: .none, meta: m, label: "Europe PMC preprint XML") }
        }
        func label(_ s: Source) -> String { if case .jats(_, _, _, let l) = s { return l }; return "" }
        let doi = "10.1101/2020.04.14.20062463"

        // every image came: medRxiv's XML, Europe PMC not asked
        var src = try await BioRxiv.source(doi, version: nil, fetch: fetch, epmc: epmc("2"), log: { _ in })
        XCTAssertEqual(label(src), "medRxiv XML (version 2)")
        let n = await askedEPMC.list.count
        XCTAssertEqual(n, 0)

        // refused: Europe PMC's version 2, with medRxiv's details where it has none
        await refuse.set(true)
        src = try await BioRxiv.source(doi, version: nil, fetch: fetch, epmc: epmc("2"), log: { _ in })
        guard case .jats(_, _, let m, let l) = src else { return XCTFail() }
        XCTAssertEqual(l, "Europe PMC preprint XML")
        XCTAssertEqual(m.title, "COVID-19 Antibody Seroprevalence in Santa Clara County, California")
        XCTAssertEqual(m.url, "https://www.medrxiv.org/content/10.1101/2020.04.14.20062463v2")
        XCTAssertEqual(m.license, "http://creativecommons.org/licenses/by-nc-nd/4.0/")

        // Europe PMC has version 1, the latest is 2: medRxiv's XML with the images it got (none)
        src = try await BioRxiv.source(doi, version: nil, fetch: fetch, epmc: epmc("1"), log: { _ in })
        guard case .jats(_, let assets, _, let l2) = src, case .fetched(let got) = assets else { return XCTFail() }
        XCTAssertEqual(l2, "medRxiv XML (version 2)")
        XCTAssertTrue(got.isEmpty)
        // ...unless version 1 is the one asked for
        src = try await BioRxiv.source(doi, version: 1, fetch: fetch, epmc: epmc("1"), log: { _ in })
        XCTAssertEqual(label(src), "Europe PMC preprint XML")
        XCTAssertEqual(BioRxiv.xmlVersion(epmcXML("12")), "12")
    }

    func testUnknownDOI() async throws {
        let asked = Asked()
        let fetch: BioRxiv.Fetch = { u in
            _ = await asked.add(u.absoluteString)
            return Self.response(Data(#"{"messages":[{"status":"no posts found"}], "collection":[]}"#.utf8), 200, u)
        }
        do {
            _ = try await BioRxiv.source("10.1101/2099.01.01.000001", version: nil, fetch: fetch,
                                         epmc: { throw fail("no") }, log: { _ in })
            XCTFail()
        } catch {
            XCTAssertEqual(error.localizedDescription, "bioRxiv and medRxiv don't know 10.1101/2099.01.01.000001")
        }
        let n = await asked.list.count
        XCTAssertEqual(n, 2)
    }

    /// A small JPEG.
    static func jpegData() -> Data {
        let ctx = CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0,
                            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        ctx.setFillColor(red: 0.8, green: 0.1, blue: 0.1, alpha: 1)
        ctx.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        let out = NSMutableData()
        let dest = CGImageDestinationCreateWithData(out, "public.jpeg" as CFString, 1, nil)!
        CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
        CGImageDestinationFinalize(dest)
        return out as Data
    }
}

/// The addresses asked for, in order (fetches may run on any thread).
actor Asked {
    var list: [String] = []
    /// Adds `u`; the number of images asked for so far.
    func add(_ u: String) -> Int {
        list.append(u)
        return list.filter { $0.hasSuffix(".jpg") }.count
    }
    func clear() { list = [] }
}

actor Flag {
    var on = false
    func set(_ v: Bool) { on = v }
}
