import Foundation
import WebKit
import LuntaCore

/// Lets SwiftUI views run scripts in the reading view's WKWebView (narration, highlighting).
@MainActor
final class ReaderController: ObservableObject {
    weak var webView: WKWebView?
    /// Called when the user taps a figure.
    var onFigure: ((ReaderFigure) -> Void)?
    /// The paper's figures (label, title, thumbnail), sent by the page when it loads.
    @Published var figures: [ReaderFigure] = []
    /// The figure panel beside the text (FigurePanel.swift): the figure the text on screen is about,
    /// or the one pinned; nil while the panel is off.
    @Published var followed: FollowedFigure?
    /// The figure panel is shown: the page sends the figure to show as the reader scrolls.
    var figurePanelOn = false
    /// Highlights the reading view couldn't find in its text (e.g. after it was rebuilt from
    /// another source): shown as such in the highlights list instead of silently disappearing.
    @Published var missingAnnotations: Set<String> = []
    /// Called when the user taps a paragraph while listening.
    var onTapParagraph: ((String) -> Void)?
    /// Called when the user taps a highlight (its annotation id).
    var onAnnotation: ((String) -> Void)?
    /// The highlight under the last right-click in the page (nil: none), sent by the page just
    /// before the menu opens (Mac: Change Color).
    var contextAnnotation: String?
    /// Right-click ▸ Change Color: highlight id, its new colour.
    var onRecolor: ((String, HighlightColor) -> Void)?
    /// Called when the page has loaded (to draw highlights).
    var onPageReady: (() -> Void)?
    /// The Summary card's menu: "regenerate" or "hide" (Summary.swift).
    var onSummary: ((String) -> Void)?
    /// Highlight mode: the user finished a selection.
    var onSelectionDone: ((PageSelection?) -> Void)?
    /// Extend… / Highlight to… : the passage up to the word that was tapped (`startExtend`).
    var onExtendDone: ((PageSelection) -> Void)?
    /// The page started a Highlight to… itself (a selection dragged over the page's edge, in pages).
    var onExtendBegan: ((HighlightColor) -> Void)?
    /// "Highlight to…" in the text selection menu (iPhone, iPad).
    var onHighlightTo: (() -> Void)?
    /// Times the page's highlights were drawn (`showAnnotations`): the figure viewer's caption shows them again after each.
    @Published var annotationsShown = 0
    /// The reader's paper, library and undo, for highlights made and edited in the figure viewer's caption
    /// (FigureViewer.swift): they are the reading view's, saved and drawn as the reader saves and draws its own.
    weak var model: LibraryModel?
    var paperID = ""
    weak var undo: UndoManager?
    /// Called from the text selection menu.
    var onMenu: ((ReaderMenuAction) -> Void)?
    /// A highlight or a note made with the Apple Pencil (PencilReader.swift), with the passage the
    /// stroke or the press resolved to as the stroke began: saved as the menu's are, but from that
    /// passage, not from whatever the page's selection is by then. A note made so opens for handwriting.
    var onPencil: ((ReaderMenuAction, PageSelection) -> Void)?
    /// An explanation being written, or one just added (ExplainingBanner).
    @Published var explainStatus: ExplainStatus?
    /// A passage to translate, from Translate in the selection menu (Translate.swift).
    @Published var translation: TranslationRequest?
    /// The explanation shown in its sheet (an explained passage tapped, or Show).
    @Published var shownExplanation: Annotation?
    /// A summary of the whole paper being written, or one just added (PaperSummary.swift).
    @Published var summaryStatus: SummaryStatus?
    /// Asking for a summary: the sheet where the reader says what they want it for.
    @Published var askingSummary = false
    /// The summary shown in its sheet (Show, or one opened from Highlights & Notes).
    @Published var shownSummary: Annotation?
    /// An author's name tapped on the title page (AuthorSheet.swift).
    @Published var shownAuthor: AuthorQuery?
    /// Explain asks whether this paper's text may go to Claude or ChatGPT (ExplainingBanner's alert).
    @Published var consentAsk: ExplainProvider?
    var consentReply: ((Bool?) -> Void)?
    /// The selection as it was when the text selection menu opened (Explain uses it if the page's
    /// selection is gone or can't be placed by the time the menu's action runs).
    var menuSelection: (sel: PageSelection?, text: String, at: Date)?
    /// A book read chapter by chapter (ChapterReader.swift): the part shown, and the way to the others.
    weak var chapters: ChapterReader?
    /// The page's web process ended twice in a short time (a page too big for the device's memory):
    /// the reader says so instead of showing an empty page (ReaderNavigation).
    @Published var pageGone = false
    /// The part shown of a book read chapter by chapter (the readers load its page when it changes).
    @Published var part = 0
    /// Pages of a book read chapter by chapter loaded so far (the Mac's References list is read again for each).
    @Published var partLoads = 0

    /// The page has drawn itself since it was last (re)loaded. Until then the readers show "Opening…"
    /// over it (PageOpeningView), never an empty, black page: a web view shows nothing until its
    /// first frame, which a big page (or its web process starting) can keep waiting for seconds.
    @Published private(set) var pageDrawn = false
    /// The page hasn't drawn itself in `drawnTimeout`: the readers say so, with the PDF and Try Again
    /// (still replaced by the page if it draws after all).
    @Published private(set) var pageStuck = false
    static let drawnTimeout: Duration = .seconds(20)
    private var drawnWatch: Task<Void, Never>?

    /// Loads a page into the reading view (a paper, or a part of a book): "Opening…" until it has drawn.
    /// (Called while SwiftUI updates the view: the state changes just after.)
    func load(_ url: URL, into v: WKWebView, readAccess: URL) {
        DispatchQueue.main.async { self.pageLoading() }
        v.loadFileURL(url, allowingReadAccessTo: readAccess)
    }

    /// A page is loading (or loading again): not drawn yet.
    func pageLoading() {
        if pageDrawn { pageDrawn = false }
        if pageStuck { pageStuck = false }
        drawnWatch?.cancel()
        drawnWatch = Task { [weak self] in
            try? await Task.sleep(for: Self.drawnTimeout)
            guard !Task.isCancelled, let self, !self.pageDrawn else { return }
            self.pageStuck = true
        }
    }

    /// The page drew its first frame (`DrawnMessageHandler`).
    func pageWasDrawn() {
        drawnWatch?.cancel()
        if pageStuck { pageStuck = false }
        if !pageDrawn { pageDrawn = true }
    }

    /// Try Again after `pageGone` or `pageStuck`: the page loads again.
    func retryPage() {
        pageGone = false
        pageLoading()
        webView?.reload()
    }

    func narrationItems(includeCaptions: Bool = false) async -> [NarrationItem] {
        guard let v = webView,
              let json = try? await v.evaluateJavaScript("luntaNarration(\(includeCaptions))") as? String,
              let data = json.data(using: .utf8) else { return [] }
        return (try? JSONDecoder().decode([NarrationItem].self, from: data)) ?? []
    }

    /// The reading view's language, as its `<html lang>` says ("sv"; reading views made before
    /// 1.4.3 say "en" or nothing).
    func pageLanguage() async -> String? {
        (try? await webView?.evaluateJavaScript("document.documentElement.lang || ''")) as? String
    }

    func firstVisibleID() async -> String? {
        (try? await webView?.evaluateJavaScript("luntaFirstVisible()")) as? String
    }

    func highlight(_ id: String) {
        let safe = id.replacingOccurrences(of: "'", with: "")
        webView?.evaluateJavaScript("luntaHighlight('\(safe)')")
    }

    func selectedText() async -> String? {
        (try? await webView?.evaluateJavaScript("window.getSelection().toString()")) as? String
    }

    /// Scrolls to a cited passage and flashes it.
    func flash(_ id: String) {
        highlight(id)
        let safe = id.replacingOccurrences(of: "'", with: "")
        webView?.evaluateJavaScript("setTimeout(function(){ var e=document.getElementById('\(safe)'); if(e && !document.body.classList.contains('listening')) e.classList.remove('narr-current'); }, 2600)")
    }

    func setListening(_ on: Bool) {
        webView?.evaluateJavaScript("luntaListening(\(on))")
    }
}

/// Receives "narr" messages (tapped paragraph ids) from the page.
final class NarrationMessageHandler: NSObject, WKScriptMessageHandler {
    weak var controller: ReaderController?
    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        guard m.fromReaderPage else { return }   // never a frame inside the paper
        guard let id = m.body as? String else { return }
        Task { @MainActor in self.controller?.onTapParagraph?(id) }
    }
}

/// The page's first frame after it loads: the last script of the reading view, so it runs after the
/// others have laid the page out (figures, overflow, pages), then waits for two frames (the first is
/// drawn by then). A timer stands in where frames don't come (a window that isn't on screen).
final class DrawnMessageHandler: NSObject, WKScriptMessageHandler {
    weak var controller: ReaderController?
    static let script = """
    (function(){
      var sent = false;
      function drawn(){ if (sent) return; sent = true; try { window.webkit.messageHandlers.drawn.postMessage(1); } catch (x) {} }
      requestAnimationFrame(function(){ requestAnimationFrame(drawn); });
      setTimeout(drawn, 3000);
    })();
    """
    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        guard m.fromReaderPage else { return }   // never a frame inside the paper
        Task { @MainActor in self.controller?.pageWasDrawn() }
    }
}

extension WKWebViewConfiguration {
    /// Tells `controller` when the page has drawn itself (add it after the reading view's other scripts).
    func addDrawnSignal(_ controller: ReaderController) {
        let h = DrawnMessageHandler()
        h.controller = controller
        userContentController.add(h, name: "drawn")
        userContentController.addUserScript(WKUserScript(source: DrawnMessageHandler.script, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
    }
}
