import WebKit

/// What a paper in the reading view may do (ExternalLinks.swift uses it): where its links may go,
/// and which messages count as the reader's own. Kept apart (WebKit only) so
/// apple/reader-security-tests can check it with a real web view.
enum ReaderLinks {
    enum Decision: Equatable { case allow, cancel, openOutside, lunta }

    /// What to do with a navigation in the reading view: load it (the paper's own files, a frame's
    /// images), drop it, open it in the browser or mail, or hand a lunta:// link to the app.
    static func decision(url: URL?, linkActivated: Bool, fromMainFrame: Bool, intoMainFrame: Bool) -> Decision {
        guard let url, let scheme = url.scheme?.lowercased() else { return .cancel }
        switch scheme {
        case "file", "about":
            return .allow
        case "data", "blob":
            // an image or a frame's content, never a page that takes the paper's place
            return intoMainFrame ? .cancel : .allow
        default:
            break
        }
        // anything else: only ever by the reader's tap on a link in the page itself, and then
        // outside the app
        guard linkActivated, fromMainFrame else { return .cancel }
        if scheme == "http" || scheme == "https" || scheme == "mailto" { return .openOutside }
        // lunta://cite?doi=… from the citation card: the app adds or opens that paper
        if scheme == "lunta" || scheme == "margins" { return url.host?.lowercased() == "cite" ? .lunta : .cancel }
        return .cancel
    }
}

extension WKWebViewConfiguration {
    /// A reading view runs only Lunta's own scripts (its user scripts and evaluateJavaScript, which
    /// WebKit runs regardless): never scripts that came with the paper, such as an imported EPUB's
    /// or markup a converter let through. Lunta's scripts add no inline handlers or script elements.
    func onlyLuntasScripts() {
        defaultWebpagePreferences.allowsContentJavaScript = false
    }
}

extension WKScriptMessage {
    /// Sent from the reading view's page itself, where Lunta's scripts run (all of them are
    /// main-frame only), not from a frame inside the paper.
    var fromReaderPage: Bool { frameInfo.isMainFrame }
}
