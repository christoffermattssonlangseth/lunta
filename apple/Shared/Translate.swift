import SwiftUI
import Translation
import WebKit

// Translate in the reader's text selection menu (the reading view on the Mac, iPhone and iPad, and
// the PDF on the Mac): the passage in Apple's translation popover (the Translation framework,
// macOS 14.4 / iOS 17.4, so on every system Lunta runs on). It translates on the device; a
// language it hasn't got yet is downloaded by the system when the reader asks for it, in its own
// prompt (Settings › General › Language & Region › Translation Languages lists them). Lunta sends
// nothing anywhere itself. Nothing is saved: the translation is only shown (Copy is in the popover).

/// A passage to translate, and where it is.
struct TranslationRequest: Equatable {
    enum Source { case page, pdf }
    var text: String
    var source: Source
    /// The passage's place in the view showing it (its top left 0, 0); nil: the view's bounds.
    var rect: CGRect?
    /// A new request every time, so the same passage asked twice shows again.
    let id = UUID()
}

extension TranslationRequest {
    /// Longer selections are cut at a sentence's or word's end near this many characters: the
    /// popover is for a passage, not a whole paper.
    static let maxLength = 4000

    static func trimmed(_ text: String) -> String? {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return nil }
        guard t.count > maxLength else { return t }
        let cut = t.prefix(maxLength)
        if let end = cut.lastIndex(where: { ".!?".contains($0) }), cut.distance(from: cut.startIndex, to: end) > maxLength / 2 {
            return String(cut[...end]) + " …"
        }
        if let space = cut.lastIndex(of: " ") { return String(cut[..<space]) + " …" }
        return String(cut) + " …"
    }
}

extension ReaderController {
    /// Translate in the reading view's selection menu: the selected text and where it is on screen.
    func translateSelection() {
        Task { @MainActor in
            let js = """
            (function(){ var s = window.getSelection(); if (!s || !s.rangeCount) return null;
              var r = s.getRangeAt(0).getBoundingClientRect();
              return JSON.stringify({t: String(s), x: r.left, y: r.top, w: r.width, h: r.height}); })()
            """
            struct Sel: Decodable { let t: String; let x, y, w, h: Double }
            let s = ((try? await webView?.evaluateJavaScript(js)) as? String)
                .flatMap { $0.data(using: .utf8) }.flatMap { try? JSONDecoder().decode(Sel.self, from: $0) }
            var text = s?.t ?? ""
            var rect: CGRect?
            if let s, let v = webView, s.w > 0 || s.h > 0 {
                #if os(macOS)
                let zoom = v.pageZoom
                #else
                let zoom = 1.0
                #endif
                let r = CGRect(x: s.x * zoom, y: s.y * zoom, width: max(1, s.w * zoom), height: max(1, s.h * zoom))
                let visible = r.intersection(v.bounds)
                rect = visible.isNull || visible.isEmpty ? nil : visible
            }
            // the selection gone by now (a tap on the menu can clear it): the one noted when the menu opened
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
               let m = menuSelection, Date().timeIntervalSince(m.at) < 120 {
                text = m.text
                rect = nil
            }
            guard let t = TranslationRequest.trimmed(text) else { return }
            translation = TranslationRequest(text: t, source: .page, rect: rect)
        }
    }
}

/// Shows the translation popover for a `TranslationRequest` of this source, anchored at the passage.
struct ReaderTranslation: ViewModifier {
    @ObservedObject var controller: ReaderController
    var source: TranslationRequest.Source = .page

    private var request: TranslationRequest? {
        controller.translation?.source == source ? controller.translation : nil
    }

    func body(content: Content) -> some View {
        let shown = Binding(get: { request != nil }, set: { if !$0, request != nil { controller.translation = nil } })
        content.translationPresentation(isPresented: shown, text: request?.text ?? "",
                                        attachmentAnchor: request?.rect.map { PopoverAttachmentAnchor.rect(.rect($0)) } ?? .rect(.bounds),
                                        arrowEdge: .top)
    }
}

extension View {
    /// Translate from the reader's selection menu (Translate.swift).
    func readerTranslation(_ controller: ReaderController, source: TranslationRequest.Source = .page) -> some View {
        modifier(ReaderTranslation(controller: controller, source: source))
    }
}

#if os(macOS)
/// Lunta's Translate item in a context menu (`removeSystemTranslate` keeps it).
let luntaTranslateItem = NSUserInterfaceItemIdentifier("app.lunta.translate")

/// The system's own Translate item in a context menu (WebKit and PDFKit may add one that hands the
/// text to the Translate service): left out where Lunta adds its own, so the menu has one Translate.
func removeSystemTranslate(from menu: NSMenu) {
    for item in menu.items.reversed() where !item.isSeparatorItem && item.identifier != luntaTranslateItem {
        let id = item.identifier?.rawValue.lowercased() ?? ""
        if id.contains("translate") || item.title.hasPrefix("Translate") { menu.removeItem(item) }
    }
}
#endif
