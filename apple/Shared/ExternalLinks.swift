import WebKit
import LuntaCore
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// The reading view only ever shows the paper: a tapped web link (a DOI in the references, a data
/// repository) opens in the browser instead of replacing the paper inside the reader. Links within
/// the paper (figures, references, sections) and the paper's own files load as before.
final class ExternalLinks: NSObject, WKNavigationDelegate {
    static let shared = ExternalLinks()

    /// Handles lunta:// links from the page (the citation card's "Add to Lunta"); set by the app.
    /// Report back to the card with `webView.citationDone(label, for: url)`.
    @MainActor static var onLunta: ((URL, WKWebView) -> Void)?

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url, let scheme = url.scheme?.lowercased() else { decisionHandler(.allow); return }
        if scheme == "file" || scheme == "about" || scheme == "data" || scheme == "blob" {
            decisionHandler(.allow)
            return
        }
        // anything else (http, https, mailto, …): only ever by the user's tap, and then outside the app
        decisionHandler(.cancel)
        guard action.navigationType == .linkActivated else { return }
        // lunta://cite?doi=… from the citation card: the app adds or opens that paper
        if scheme == "lunta" || scheme == "margins" {
            MainActor.assumeIsolated { Self.onLunta?(url, webView) }
            return
        }
        #if os(iOS)
        UIApplication.shared.open(url)
        #else
        NSWorkspace.shared.open(url)
        #endif
    }
}

extension LibraryModel {
    /// The citation card's lunta://cite?doi=… (or ?arxiv=…, or ?ref=<the reference's text> when it
    /// has neither: its DOI is looked up by Crossref's bibliographic search): the paper's id if it
    /// is already in the library, else it is added (with its open-access full text when there is
    /// one; `startAdd`: in the library at once, its details, PDF and reading view in the
    /// background, several at once). Returns the id and what to show on the card's button. A job
    /// of the library's, not the card's or the reader's: it goes on when they close, and (iPhone,
    /// iPad) for a while after the app goes to the background.
    func paperForCitation(_ url: URL) async -> (id: String?, label: String) {
        let running = KeepsRunning("Adding a cited paper")
        defer { running.end() }
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        var doi = items.first { $0.name == "doi" }?.value ?? ""
        var arxiv = items.first { $0.name == "arxiv" }?.value ?? ""
        let ref = items.first { $0.name == "ref" }?.value ?? ""
        if doi.isEmpty, arxiv.isEmpty, !ref.isEmpty {
            guard let ids = await Self.lookUpReference(ref) else { return (nil, "Couldn’t find its DOI") }
            (doi, arxiv) = (ids.doi, ids.arxiv)
        }
        return await paperFor(doi: doi, arxiv: arxiv)
    }

    /// The paper with this DOI or arXiv number: found in the library, else added (at once: the
    /// rest of the add goes on in the background, `startAdd`).
    func paperFor(doi: String, arxiv: String) async -> (id: String?, label: String) {
        guard !doi.isEmpty || !arxiv.isEmpty else { return (nil, "Nothing to add") }
        if let id = paperInLibrary(doi: doi, arxiv: arxiv) { return (id, Self.inLibraryLabel) }
        guard let id = await startAdd(doi.isEmpty ? "arXiv:\(arxiv)" : doi) else { return (nil, "Couldn’t add it") }
        return (id, "Added to your library")
    }

    /// What the card's button says of a paper that was in the library already (the Mac opens it).
    static let inLibraryLabel = "In your library"

    /// The paper with this DOI or arXiv number, if it is in the library (no network).
    func paperInLibrary(doi: String, arxiv: String) -> String? {
        let key = doi.isEmpty ? "10.48550/arXiv.\(arxiv)" : doi
        if !key.isEmpty, let p = lib.findByDoi(doi: key) { return p.id }
        if !arxiv.isEmpty, let p = papers.first(where: { $0.meta.arxiv.hasPrefix(arxiv) }) { return p.id }
        return nil
    }

    /// A reference's DOI or arXiv number: printed in it, else Crossref's match (nil: not found).
    nonisolated static func lookUpReference(_ text: String) async -> ReferenceIds? {
        #if DEBUG
        // UI checks (-uiTestSlowAdd, offline): a reference's DOI after a second, one per reference
        if LibraryModel.addStub != nil {
            try? await Task.sleep(for: .seconds(1))
            let n = text.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) & 0xFFFFFF }
            return ReferenceIds(doi: "10.5555/ui-test.cited.\(n)", arxiv: "", title: "")
        }
        #endif
        return await Task.detached { (try? resolveReference(text: text)) ?? nil }.value
    }
}

extension WKWebView {
    /// Tells the citation card how "Add to Lunta" went, for the reference its link is for (the
    /// card open now may be another's, or none: it says so when that one opens again).
    func citationDone(_ label: String, for url: URL) {
        guard let data = try? JSONSerialization.data(withJSONObject: [label, url.absoluteString]),
              let args = String(data: data, encoding: .utf8) else { return }
        evaluateJavaScript("window.luntaCiteDone && luntaCiteDone.apply(null, \(args))")
    }
}

/// Time for work the user started to finish when the app goes to the background: on iPhone and
/// iPad about half a minute (`beginBackgroundTask`), on the Mac no App Nap meanwhile.
@MainActor
final class KeepsRunning {
    #if os(iOS)
    private var id: UIBackgroundTaskIdentifier = .invalid
    #else
    private var activity: NSObjectProtocol?
    #endif

    init(_ name: String) {
        #if os(iOS)
        id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in self?.end() }
        #else
        activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated], reason: name)
        #endif
    }

    func end() {
        #if os(iOS)
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
        #else
        if let a = activity { ProcessInfo.processInfo.endActivity(a); activity = nil }
        #endif
    }
}
