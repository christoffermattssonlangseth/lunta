import Foundation
import PDFKit

/// Entry point: resolve the input, build the book, write the EPUB.
public enum Paper2Epub {
    public typealias Log = (String) -> Void

    /// Converts a link / DOI / PMCID / PubMed ID.
    public static func convert(_ input: String, into dir: URL, log: @escaping Log = { _ in }) async throws -> ConversionResult {
        let cands = try Resolver.candidates(for: input, log: log)
        return try await run(cands, into: dir, log: log)
    }

    /// Converts a file (PDF or JATS XML) handed to the app.
    /// When true, converting a PDF never goes online (no XML lookup by DOI).
    @TaskLocal public static var offline = false
    /// The paper's DOI when it is known (a library paper's): converting its PDF looks for an XML
    /// version by this DOI, also when the PDF doesn't show it.
    @TaskLocal public static var knownDOI = ""
    /// The work type the library knows for the item ("book", "dissertation", "journal-article"…):
    /// one of the signals for converting a PDF as a book or as a paper.
    @TaskLocal public static var knownType = ""

    public static func convert(file: URL, into dir: URL, log: @escaping Log = { _ in }) async throws -> ConversionResult {
        let cands = try Resolver.candidates(forFile: file, log: log)
        return try await run(cands, into: dir, log: log)
    }

    /// Converts a JATS XML file the way a PDF with an XML version is converted: figures the XML has
    /// no images for are cut from the paper's PDF (used by the `p2e --pdf` flag for evaluation).
    public static func convert(jats file: URL, pdf: URL, into dir: URL, log: @escaping Log = { _ in }) async throws -> ConversionResult {
        let xml = try Data(contentsOf: file), pdfData = try Data(contentsOf: pdf)
        let book = try await build(.jats(xml, assets: .none, meta: PaperMeta(), label: "JATS \(file.lastPathComponent)"), pdf: pdfData, log: log)
        return try write(book, into: dir, log: log)
    }

    static func run(_ cands: [Candidate], into dir: URL, log: @escaping Log) async throws -> ConversionResult {
        var errors: [String] = []
        for c in cands {
            try Task.checkCancellation()
            let src: Source
            do { src = try await c.load() } catch {
                errors.append("\(c.label): \(error.localizedDescription)")
                log("  ✗ \(c.label): \(error.localizedDescription)")
                continue
            }
            let book = try await build(src, log: log)
            return try write(book, into: dir, log: log)
        }
        if errors.count == 1 { throw fail(errors[0].components(separatedBy: ": ").dropFirst().joined(separator: ": ")) }
        throw fail("No usable source found.\n" + errors.joined(separator: "\n"))
    }

    /// `pdf`: the paper's PDF, when converting from it: figures an XML version lacks are cut from it.
    static func build(_ src: Source, pdf: Data? = nil, log: @escaping Log) async throws -> Book {
        switch src {
        case .pdf(let data, let meta, _):
            // An open-access XML version beats any PDF analysis: check for one via the PDF's DOI first.
            let known = Paper2Epub.knownDOI.trimmingCharacters(in: .whitespaces)
            if !Paper2Epub.offline, let doi = known.isEmpty ? PDFDocument(data: data).flatMap(PDFAnalyzer.quickDOI) : known {
                log("PDF has DOI \(doi); checking for an XML version")
                for c in Resolver.doiCandidates(doi, log: log) {
                    guard let src = try? await c.load() else { continue }
                    switch src {
                    case .jats, .html, .book: return try await build(src, pdf: data, log: log)
                    case .pdf: continue      // the arXiv PDF candidate: we already have this PDF
                    }
                }
                log("No XML version; converting the PDF itself")
            }
            return try await PDFBook.build(data, meta: meta, log: log)
        case .book(let book):
            return book
        case .html(let root, let base, let meta, let label):
            log("Converting \(label)")
            let conv = ArxivConverter(root: root, base: base)
            var fetched: [(URL, BookImage)] = []
            let urls = conv.imageURLs()
            if !urls.isEmpty { log("Downloading \(urls.count) figure image(s)") }
            for (i, u) in urls.prefix(80).enumerated() {
                guard let r = try? await Net.fetch(u, timeout: 30), (200..<300).contains(r.status) else { continue }
                if u.pathExtension.lowercased() == "svg" || r.contentType.contains("svg") {
                    fetched.append((u, BookImage(fileName: "fig\(i + 1).svg", data: r.data, mediaType: "image/svg+xml")))
                } else if let n = Images.normalise(r.data) {
                    fetched.append((u, BookImage(fileName: "fig\(i + 1).\(n.ext)", data: n.data, mediaType: n.mediaType)))
                }
            }
            conv.setImages(fetched)
            let chapters = conv.chapters(meta: meta)
            guard chapters.contains(where: { $0.title != "Abstract" }) else { throw fail("The \(label) page has no full text.") }
            var notes: [String] = []
            if conv.missingFigures > 0 { notes.append("\(conv.missingFigures) figure image(s) could not be downloaded.") }
            let allHTML = chapters.map(\.html).joined()
            let imgs = fetched.map(\.1).filter { allHTML.contains("../images/\($0.fileName)\"") }
            var m = meta
            if m.keywords.isEmpty { m.keywords = conv.keywords }   // the paper's own, taken out of the text
            return Book(meta: m, chapters: chapters, images: imgs, sourceLabel: label, notes: notes)
        case .jats(let data, let assets, let extraMeta, let label):
            log("Converting \(label)")
            let root = try XML.parse(data)
            let hrefs = JATSConverter.graphicHrefs(root)
            let images = await AssetFetcher.fetch(hrefs: hrefs, from: assets, log: log)
            var conv = JATSConverter(root: root, images: images)
            var chapters = conv.chapters()
            if conv.missingFigures > 0, let pdf {
                // figure images not available (e.g. a PMC author manuscript): cut them from the PDF
                log("\(conv.missingFigures) figure image(s) missing; taking them from the PDF")
                let figs = await Task.detached(priority: .userInitiated) { PDFBook.figuresByLabel(pdf, log: { _ in }) }.value
                if !figs.isEmpty {
                    conv = JATSConverter(root: root, images: images, fromPDF: figs)
                    chapters = conv.chapters()
                }
            }
            var meta = conv.meta()
            meta.merge(extraMeta)
            let hasBody = chapters.contains { !$0.headings.contains { h in h.id.hasPrefix("abstract") } }
            if !hasBody {
                throw fail("The XML only contains the abstract, not the full text.")
            }
            if !chapters.contains(where: { $0.headings.first?.id.hasPrefix("abstract") == true }), !meta.abstract.isEmpty {
                chapters.insert(Chapter(title: "Abstract",
                                        html: "<section><h1 id=\"abstract\">Abstract</h1><p>\(esc(meta.abstract))</p></section>",
                                        headings: [Heading(level: 1, id: "abstract", title: "Abstract")]), at: 0)
            }
            var notes: [String] = []
            if !conv.usedFromPDF.isEmpty {
                notes.append("\(conv.usedFromPDF.count) figure image(s) taken from the PDF.")
            }
            if conv.missingFigures > 0 {
                notes.append("\(conv.missingFigures) figure image(s) could not be downloaded; captions are kept.")
            }
            if conv.texFormulas > 0 {
                notes.append("\(conv.texFormulas) formula(s) only exist as TeX and are shown as source code.")
            }
            // keep only images actually referenced
            let allHTML = chapters.map(\.html).joined()
            let imgs = (Array(images.values) + conv.usedFromPDF).filter { allHTML.contains("../images/\($0.fileName)\"") }
                .sorted { $0.fileName < $1.fileName }
            return Book(meta: meta, chapters: chapters, images: imgs, sourceLabel: label, notes: notes)
        }
    }

    static func write(_ book: Book, into dir: URL, log: @escaping Log) throws -> ConversionResult {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var name = slug(book.meta.title, max: 70)
        if name.isEmpty { name = slug(book.meta.doi) }
        if name.isEmpty { name = "paper" }
        let url = dir.appendingPathComponent("\(name).epub")
        log("Writing EPUB")
        try EPUBWriter.write(book, cover: Cover.make(book.meta), to: url)
        let words = book.chapters.reduce(0) { n, ch in
            n + ch.html.replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
                .split(whereSeparator: { $0.isWhitespace }).count
        }
        let text = book.chapters.map { ch in
            ch.html.replacingOccurrences(of: "</(p|h[1-6]|li|figcaption|div)>", with: "\n", options: .regularExpression)
                .replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
                .replacingOccurrences(of: "&lt;", with: "<").replacingOccurrences(of: "&gt;", with: ">")
                .replacingOccurrences(of: "&quot;", with: "\"").replacingOccurrences(of: "&amp;", with: "&")
                .replacingOccurrences(of: "[ \t]+", with: " ", options: .regularExpression)
        }.joined(separator: "\n")
        return ConversionResult(file: url, title: book.meta.title, source: book.sourceLabel, words: words,
                                images: book.images.count, notes: book.notes, meta: book.meta, fulltext: text,
                                readerText: ReaderText.combined(EPUBWriter.sections(book).map(\.html)),
                                kind: book.kind, kindReasons: book.kindReasons)
    }
}

extension Paper2Epub {
    /// The DOI printed in a PDF (first pages, last page, document info), if any.
    public static func doi(inPDF data: Data) -> String? {
        guard let doc = PDFDocument(data: data) else { return nil }
        return PDFAnalyzer.quickDOI(doc)
    }
}

extension Paper2Epub {
    /// Plain text of the first pages of a PDF (for matching a PDF to a known paper by its title).
    public static func firstPagesText(ofPDF data: Data, pages: Int = 2) -> String {
        guard let doc = PDFDocument(data: data) else { return "" }
        return (0..<min(pages, doc.pageCount)).compactMap { doc.page(at: $0)?.string }.joined(separator: " ")
    }
}
