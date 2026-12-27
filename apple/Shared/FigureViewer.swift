import SwiftUI
import WebKit
import ImageIO
import Combine
import LuntaCore

// Figures in the reading view. Mentions of a figure in the text ("Figure 2", "Fig. 2B",
// "Figures 3A and 3C", "Extended Data Fig. 4", "Figure S1") and the papers' own links to
// figures are made tappable when the paper has that figure; tapping one (or a figure's image)
// opens the figure on its own: the image large and zoomable, its label and full caption below.
// Closing it leaves the reading view exactly where it was (nothing in the page moves).
//
// In the text, each figure is shown as a compact card (thumbnail, label, title) unless the reader
// setting asks for figures in full; the toolbar's Figures button shows them all as a grid.
//
// Done in the page as it is shown, so it works for every reading view already made.

/// A figure to show: its images (`start` the one tapped), label ("Figure 2"), title and caption.
struct ReaderFigure: Identifiable, Equatable {
    let id = UUID()
    var images: [URL]
    var start = 0
    var label = ""
    var title = ""
    var caption = ""
    /// The panel the text pointed to ("B" in "Fig. 2B"), if any.
    var panel = ""
    /// Highlights in the caption (where they are in `shown`, their id and colour).
    var marks: [FigureMark] = []
    /// Its place among the paper's figures (`set`), to go from one to the next in the viewer.
    var index = 0
    /// One of the page's figures (`index` is its number there): its caption can be highlighted.
    var inPage = false
    var set: [ReaderFigure] = []
    /// Where the figure is in the page's text (a highlight's offset): a region marked on it is listed there.
    var at = 0
    /// A region marked on it to show as it opens (FigureMarks.swift: from the Highlights & Notes list).
    var focus = ""

    /// One figure as the page describes it.
    init(_ d: [String: Any]) {
        let srcs = (d["srcs"] as? [String]) ?? [d["src"] as? String].compactMap { $0 }
        images = srcs.compactMap(URL.init(string:))
        func s(_ k: String) -> String { (d[k] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
        label = s("label"); title = s("title"); caption = s("caption"); panel = s("panel")
        start = min(max(0, d["start"] as? Int ?? 0), max(0, images.count - 1))
        index = d["index"] as? Int ?? 0
        inPage = d["index"] is Int
        marks = FigureMark.list(d["marks"])
        at = d["at"] as? Int ?? 0
    }

    /// The caption as the viewer shows it: the title, a space, the caption (as the page counts it, figureJS shownText).
    var shown: String { title.isEmpty ? caption : (caption.isEmpty ? title : title + " " + caption) }

    /// A message from the page: one figure, or figure `index` of `all` (then `set` holds them all).
    static func from(_ d: [String: Any]) -> ReaderFigure? {
        if let all = d["all"] as? [[String: Any]], let i = d["index"] as? Int, all.indices.contains(i) {
            let set = all.map(ReaderFigure.init)
            var f = set[i]
            f.set = set
            f.start = min(max(0, d["start"] as? Int ?? 0), max(0, f.images.count - 1))
            f.panel = (d["panel"] as? String ?? "").trimmingCharacters(in: .whitespaces)
            return f
        }
        let f = ReaderFigure(d)
        return f.images.isEmpty && f.caption.isEmpty && f.title.isEmpty ? nil : f
    }

    static func == (a: ReaderFigure, b: ReaderFigure) -> Bool { a.id == b.id }
}

/// A highlight in a figure's caption: the reading view's highlight `id`, drawn over `start..<end` of
/// the caption the viewer shows (UTF-16 offsets, as the page counts them).
struct FigureMark: Equatable {
    let text: String
    let color: String
    var start = 0
    var end = 0
    var id = ""
    var note = false

    static func list(_ any: Any?) -> [FigureMark] {
        (any as? [[String: Any]] ?? []).compactMap { m in
            guard let t = m["t"] as? String else { return nil }
            return FigureMark(text: t, color: m["c"] as? String ?? "yellow", start: m["s"] as? Int ?? 0, end: m["e"] as? Int ?? 0,
                              id: m["id"] as? String ?? "", note: m["n"] as? Bool ?? false)
        }
    }
}

/// Receives "fig" messages from the page: a tapped figure mention, card or image, or (as the page
/// loads) the list of its figures.
final class FigureMessageHandler: NSObject, WKScriptMessageHandler {
    weak var controller: ReaderController?
    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        guard m.fromReaderPage else { return }   // never a frame inside the paper
        guard let d = m.body as? [String: Any] else { return }
        if let list = d["list"] as? [[String: Any]] {
            let figs = list.map(ReaderFigure.init)
            Task { @MainActor in
                guard let c = self.controller else { return }
                c.figures = figs
                // a page (re)loaded while the figure panel is shown: it follows this page's text
                if c.figurePanelOn { c.followed = nil; c.setFigurePanel(true) }
            }
            return
        }
        if let f = d["follow"] as? [String: Any] {
            let followed = FollowedFigure(f)
            Task { @MainActor in if self.controller?.figurePanelOn == true { self.controller?.followed = followed } }
            return
        }
        guard let f = ReaderFigure.from(d) else { return }
        Task { @MainActor in self.controller?.onFigure?(f) }
    }
}

extension ReaderController {
    /// Figure `i` as the page shows it now (with the highlights in its caption), and all the others.
    func figure(at i: Int) async -> ReaderFigure? {
        guard let json = (try? await webView?.evaluateJavaScript("window.luntaFigures ? luntaFigures.data(\(i)) : ''")) as? String,
              let data = json.data(using: .utf8),
              let d = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return nil }
        return ReaderFigure.from(d)
    }

    /// The passage selected in figure `i`'s caption in the viewer (`range` in `ReaderFigure.shown`), as
    /// the reading view's selection of those words: a highlight made from it is the reading view's.
    func captionSelection(figure i: Int, range: NSRange) async -> PageSelection? {
        guard let json = (try? await webView?.evaluateJavaScript(
            "window.luntaFigures && luntaFigures.select ? luntaFigures.select(\(i), \(range.location), \(range.location + range.length)) : ''")) as? String,
              let data = json.data(using: .utf8) else { return nil }
        return try? JSONDecoder().decode(PageSelection.self, from: data)
    }

    /// The highlights in figure `i`'s caption as the page has them drawn now.
    func captionMarks(figure i: Int) async -> [FigureMark]? {
        guard let json = (try? await webView?.evaluateJavaScript("window.luntaFigures && luntaFigures.marks ? luntaFigures.marks(\(i)) : ''")) as? String,
              let data = json.data(using: .utf8), let list = try? JSONSerialization.jsonObject(with: data) else { return nil }
        return FigureMark.list(list)
    }

    func setFigureCards(_ on: Bool) {
        webView?.evaluateJavaScript("window.luntaFigureCards && luntaFigureCards(\(on))")
    }
}

/// Figures in the reading text: as cards (tap to open) or in full.
enum FigureSetting {
    static let key = "readerFigureCards"
    static var cards: Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? true }
}

extension ReaderAssets {
    /// The figure setting, for the page to start with.
    static var figureSettingJS: String { "window.__luntaFigureCards = \(FigureSetting.cards);" }

    /// Links figure mentions to their figures and sends taps on them (and on images) to the app.
    /// Part of `styleScript`, so its click handler runs before the highlight and page-turn ones.
    static let figureJS = #"""
    (function(){
      if (!document.body || window.luntaFigures) return;
      var st = document.createElement('style');
      st.textContent = '.m-figref { color: #2a6478; cursor: pointer; text-decoration: underline; text-decoration-color: rgba(42,100,120,.35);' +
        ' text-decoration-thickness: 1px; text-underline-offset: 2px; -webkit-tap-highlight-color: rgba(42,100,120,.18); border-radius: 2px; }' +
        '@media (prefers-color-scheme: dark) { .m-figref { color: #9ec9d8; text-decoration-color: rgba(158,201,216,.35); -webkit-tap-highlight-color: rgba(158,201,216,.2); } }';
      // figures as cards: one row (thumbnail, label, title) instead of the image and the caption. The
      // figure's own content stays in the page, only collapsed (the caption's text at size 0), so the
      // page text, the character offsets of highlights and reading places, is unchanged. The card's
      // words are drawn from attributes (CSS content), so they add no text to the page.
      st.textContent +=
        'html.m-cards figure.m-carded { margin: 1em 0 !important; padding: 0 !important; border: 0 !important; background: none !important; text-align: left !important; break-inside: avoid; }' +
        'html.m-cards figure.m-carded > :not(.m-figcard) { height: 0 !important; min-height: 0 !important; max-height: 0 !important; overflow: hidden !important;' +
        ' margin: 0 !important; padding: 0 !important; border: 0 !important; font-size: 0 !important; line-height: 0 !important; }' +
        'html.m-cards figure.m-carded > :not(.m-figcard) * { font-size: 0 !important; line-height: 0 !important; }' +
        'html.m-cards figure.m-carded img, html.m-cards figure.m-carded svg { display: none !important; }' +
        'html:not(.m-cards) .m-figcard { display: none !important; }' +
        '.m-figcard { display: flex; align-items: center; gap: 12px; padding: 8px 10px 8px 8px; border: 1px solid rgba(127,127,127,.28); border-radius: 10px;' +
        ' background: rgba(127,127,127,.06); cursor: pointer; -webkit-user-select: none; user-select: none; break-inside: avoid; -webkit-touch-callout: none;' +
        ' font-family: -apple-system, "Helvetica Neue", sans-serif; -webkit-tap-highlight-color: rgba(42,100,120,.15); }' +
        '.m-fc-thumb { flex: 0 0 60px; width: 60px; height: 60px; border-radius: 6px; background: #fff center / contain no-repeat; border: 1px solid rgba(127,127,127,.18); box-sizing: border-box; }' +
        '.m-fc-none { background: rgba(127,127,127,.12); }' +
        '.m-fc-text { flex: 1 1 auto; min-width: 0; }' +
        '.m-fc-label { font-size: .8rem; font-weight: 600; line-height: 1.3; color: #2a6478; }' +
        '.m-fc-title { margin-top: 2px; font-size: .8rem; line-height: 1.35; color: rgba(29,29,31,.72); display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }' +
        '.m-fc-label::before, .m-fc-title::before { content: attr(data-t); }' +
        '.m-figcard::after { content: "›"; flex: 0 0 auto; font-size: 1.4rem; line-height: 1; color: rgba(127,127,127,.6); padding-left: 2px; }' +
        // regions marked on the figure (FigureMarks.swift): a small badge, its words from an attribute
        '.m-fc-marks { display: none; margin-top: 4px; }' +
        '.m-fc-marks[data-t] { display: inline-flex; align-items: center; gap: 4px; font-size: .7rem; font-weight: 600; line-height: 1;' +
        ' padding: 3px 7px 3px 5px; border-radius: 999px; color: #6b5310; background: rgba(250,212,77,.3); }' +
        '.m-fc-marks[data-t]::before { content: ""; width: 9px; height: 7px; border: 1.5px solid currentColor; border-radius: 2px; }' +
        '.m-fc-marks[data-t]::after { content: attr(data-t); }' +
        '.m-fc-marks.m-green { color: #2f6b23; background: rgba(140,209,122,.3); } .m-fc-marks.m-blue { color: #1d5b94; background: rgba(122,184,242,.3); }' +
        '.m-fc-marks.m-pink { color: #8f2a50; background: rgba(245,143,179,.3); }' +
        '@media (prefers-color-scheme: dark) { .m-figcard { background: #0f0f0f; border-color: #2b2b2b; } .m-fc-label { color: #9ec9d8; }' +
        ' .m-fc-title { color: rgba(216,213,206,.68); } .m-fc-thumb { opacity: .9; border-color: #333; }' +
        ' .m-fc-marks[data-t] { color: #f2d77a; } .m-fc-marks.m-green { color: #a6dc95; } .m-fc-marks.m-blue { color: #9ccaf5; } .m-fc-marks.m-pink { color: #f5a6c3; } }';
      document.documentElement.appendChild(st);

      var PRE = '(Extended\\s+Data\\s+|Supplementa(?:ry|l)\\s+|Suppl?\\.\\s*)?';
      // a figure's number: "2", "S1", a book's chapter-numbered "1.2", "10.14", "S1.2", "3-4" and an appendix's
      // "A.1" (a dot only when a digit follows it: "Figure 1. Overview" is figure 1)
      var NUM = '(?:S?\\d+(?:[.\\-–]\\d+)*|[A-Z](?:[.\\-–]\\d+)+)(?![.\\-–]\\d)';
      // in the text a dash between numbers is a range ("Figs. 3–6") unless the book has a figure of that
      // number ("Figure 3-4", see joined()): mentions read dotted numbers only
      var REF = '(?:S?\\d+(?:\\.\\d+)*|[A-Z](?:[.\\-–]\\d+)+)(?!\\.\\d)';
      var LABEL = new RegExp('^\\s*' + PRE + '(?:Figure|Fig)s?\\.?\\s*(' + NUM + ')', 'i');
      var ANY_LABEL = new RegExp('^\\s*' + PRE + '(?:Figure|Fig|Table)s?\\.?\\s*' + NUM + '[A-Za-z]?(?![A-Za-z0-9])', 'i');
      var MENTION = new RegExp('(?<![A-Za-z])' + PRE + '(Figures|Figs\\.?|Figure|Fig\\.?)\\s*(' + REF + ')(?:([A-Za-z])(?![A-Za-z]))?(?![0-9])', 'gi');
      var MORE = new RegExp('^(\\s*(?:,|;|and|&|or|to|–|—|-)\\s*)(' + REF + ')(?:([A-Za-z])(?![A-Za-z]))?(?![0-9])', 'i');
      var HYPH = /^[-–](\d+)/;
      var CUT = /^[\s|.:—–-]+/;
      function norm(s){ return (s || '').replace(/\s+/g, ' ').trim(); }
      // "Extended Data Fig. 4" -> E4, "Figure S1" and "Supplementary Figure 1" -> S1, "Fig. 2" -> 2,
      // "Figure 1.2" and "Figure 1-2" -> 1.2
      function key(pre, num){
        num = num.toUpperCase().replace(/[-–]/g, '.'); pre = (pre || '').toLowerCase();
        if (pre.indexOf('ext') === 0) return 'E' + num;
        if (pre && num.charAt(0) !== 'S') return 'S' + num;
        return num;
      }
      // the outermost figure holding an element (sub-figures belong to their figure)
      function outer(el){
        var f = el && el.closest ? el.closest('figure, .fig') : null;
        while (f && f.parentNode && f.parentNode.closest && f.parentNode.closest('figure, .fig')) f = f.parentNode.closest('figure, .fig');
        return f;
      }
      function captionOf(box){
        for (var c = box.firstElementChild; c; c = c.nextElementSibling) if (/^figcaption$/i.test(c.nodeName) || c.classList.contains('caption')) return c;
        var inner = box.querySelector('figcaption, .caption');
        if (inner) return inner;
        // a legend written just after its figure (an older PDF conversion: "<figure>…</figure><p
        // class="caption">Fig. 2 | …</p>") is that figure's
        var next = box.nextElementSibling;
        return next && next.classList.contains('caption') && /^\s*(Supplementa(ry|l)\s+|Extended\s+Data\s+)?Fig/i.test(next.textContent || '') ? next : null;
      }

      // tables stay in the text as they are (LaTeXML puts them in <figure class="ltx_table">)
      function isTable(f){
        if (f.classList.contains('ltx_table')) return true;
        if (f.querySelector('table') && !f.querySelector('img')) return true;
        var cap = captionOf(f);
        return !!cap && /^\s*(Supplementa(ry|l)\s+)?Table\s/i.test(cap.textContent || '');
      }

      // every figure in the book, and the label each is known by
      var figs = [], byKey = {};
      document.querySelectorAll('figure, .fig').forEach(function(f){
        if (outer(f) !== f || isTable(f)) return;
        var i = figs.length; figs.push(f); f.setAttribute('data-m-fig', i);
        var cap = captionOf(f), img = f.querySelector('img');
        var m = LABEL.exec(norm(cap ? cap.textContent : '')) || (img ? LABEL.exec(norm(img.getAttribute('alt'))) : null);
        if (m) { var k = key(m[1], m[2]); if (!(k in byKey)) byKey[k] = i; }
      });

      // A caption's text as the viewer shows it, character by character with the text node (and the
      // offset in it) each one comes from: its text nodes in order, reference numbers left out (a linked
      // "variability<sup>14</sup>" would run into the words), whitespace runs as one space, trimmed.
      // A passage selected in the viewer is so a passage of the page's own text: the highlight is the one
      // the reading view makes when that caption text is selected there (same quote, context and offset).
      function capText(cap){
        var out = '', nodes = [], offs = [];
        var w = document.createTreeWalker(cap, NodeFilter.SHOW_TEXT, null), n;
        function dropped(p){
          var sup = p.closest ? p.closest('sup') : null;
          if (sup && cap.contains(sup) && (sup.querySelector('a') || (sup.closest('a') && cap.contains(sup.closest('a'))))) return true;
          var a = p.closest ? p.closest('a[href^="#"]') : null;
          return !!(a && cap.contains(a) && a.closest('sup'));
        }
        while ((n = w.nextNode())) {
          var p = n.parentNode; if (!p || /^(script|style)$/i.test(p.nodeName) || dropped(p)) continue;
          var v = n.nodeValue;
          for (var i = 0; i < v.length; i++) {
            var c = v[i];
            if (/\s/.test(c)) { if (!out.length || out[out.length - 1] === ' ') continue; c = ' '; }
            out += c; nodes.push(n); offs.push(i);
          }
        }
        if (out[out.length - 1] === ' ') { out = out.slice(0, -1); nodes.pop(); offs.pop(); }
        return { text: out, nodes: nodes, offs: offs };
      }
      // label, title and caption text of a figure (or table); `shown` (title, a space, caption: the text
      // the viewer shows) with each character's place in the caption's text (`ct`, -1 for the space)
      function parts(box){
        var cap = captionOf(box), img = box.querySelector('img');
        if (!cap) return { label: fallback(box, ''), title: '', caption: img ? norm(img.getAttribute('alt')) : '', marks: [], ct: null, at: [] };
        var ct = capText(cap), clone = cap.cloneNode(true);
        clone.querySelectorAll('sup').forEach(function(x){ if (x.querySelector('a') || x.closest('a')) x.remove(); });
        clone.querySelectorAll('a[href^="#"]').forEach(function(x){ if (x.closest('sup')) x.remove(); });
        var strongs = [];
        for (var n = clone.firstChild; n && strongs.length < 2; n = n.nextSibling) {
          if (n.nodeType === 3 && !n.nodeValue.trim()) continue;
          if (n.nodeType === 1 && (/^(strong|b)$/i.test(n.nodeName) || n.classList.contains('ltx_tag'))) { strongs.push(norm(n.textContent)); continue; }
          break;
        }
        var full = ct.text, m = ANY_LABEL.exec(full);
        var restAt = m ? m[0].length : 0, cut = CUT.exec(full.slice(restAt));
        if (cut) restAt += cut[0].length;
        var rest = full.slice(restAt), capAt = restAt;
        var title = '';
        if (strongs.length) {
          var s0 = strongs[0];
          if (m && s0.indexOf(m[0].trim()) === 0) s0 = s0.slice(m[0].trim().length).replace(CUT, '');
          else if (m) s0 = '';
          title = s0 || (strongs.length > 1 ? strongs[1] : '');
          if (title.length < 4 || rest.indexOf(title) !== 0) title = '';
          if (title) {
            var after = rest.slice(title.length);
            capAt = restAt + title.length + (after.length - after.replace(/^\s+/, '').length);
            rest = after.trim();
          }
        }
        var label = m ? m[0].trim() : '';
        if (!label && img) { var a = ANY_LABEL.exec(norm(img.getAttribute('alt'))); if (a) label = a[0].trim(); }
        var at = [], k;
        for (k = 0; k < title.length; k++) at.push(restAt + k);
        if (title && rest) at.push(-1);
        for (k = 0; k < rest.length; k++) at.push(capAt + k);
        var p = { label: label.replace(/[\s|.:—–-]+$/, '') || fallback(box, full), title: title, caption: rest, ct: ct, at: at };
        p.marks = capMarks(p);
        return p;
      }
      // the reader's highlights in a caption, as runs of the shown text: {s, e, id, c, n (it has a note), t}
      function capMarks(p){
        var out = [], cur = null, shown = shownText(p);
        for (var i = 0; i < p.at.length; i++) {
          var j = p.at[i], mk = null;
          if (j >= 0) { var el = p.ct.nodes[j].parentNode; mk = el && el.closest ? el.closest('mark.m-hl') : null; }
          var id = mk ? mk.getAttribute('data-ann') : null;
          if (j < 0 && cur) continue;   // the space between title and caption: in a run only if it goes on after it
          if (id && id !== '__pending' && cur && cur.id === id && cur.e >= i - 1) { cur.e = i + 1; continue; }
          cur = null;
          if (!id || id === '__pending') continue;
          var c = /m-(yellow|green|blue|pink)/.exec(mk.className);
          cur = { s: i, e: i + 1, id: id, c: c ? c[1] : 'yellow', n: /\bm-note\b/.test(mk.className) };
          out.push(cur);
        }
        out.forEach(function(r){ r.t = shown.slice(r.s, r.e); });
        return out;
      }
      function shownText(p){ return p.title ? (p.caption ? p.title + ' ' + p.caption : p.title) : p.caption; }
      // a passage of the shown caption (from, to: its characters, as the viewer counts them) as a passage
      // of the page's text, as luntaSelection gives it for that selection in the reading view
      function capSelection(i, from, to){
        var f = figs[i]; if (!f || !window.luntaPassage) return '';
        var p = parts(f); if (!p.ct) return '';
        from = Math.max(0, from); to = Math.min(p.at.length, to);
        while (from < to && p.at[from] < 0) from++;
        while (to > from && p.at[to - 1] < 0) to--;
        if (to <= from) return '';
        var a = p.at[from], b = p.at[to - 1];
        var na = p.ct.nodes[a], nb = p.ct.nodes[b], s = -1, e = -1, pos = 0;
        var w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: function(n){
          var q = n.parentNode && n.parentNode.nodeName.toLowerCase();
          return (q === 'script' || q === 'style') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT; } }), n;
        while ((n = w.nextNode())) {
          if (n === na) s = pos + p.ct.offs[a];
          if (n === nb) { e = pos + p.ct.offs[b] + 1; break; }
          pos += n.nodeValue.length;
        }
        return s < 0 || e <= s ? '' : window.luntaPassage(s, e);
      }
      // a figure without a label: a graphical abstract, or just "Figure"
      function fallback(box, text){
        var h = box.previousElementSibling, near = (h && /^h[1-6]$/i.test(h.nodeName) ? h.textContent : '') + ' ' + text + ' ' + (box.id || '');
        var img = box.querySelector('img'); if (img) near += ' ' + (img.getAttribute('alt') || '') + ' ' + (img.getAttribute('src') || '');
        return /graphical[\s_-]*abstract|\bga\d*\b/i.test(near) ? 'Graphical abstract' : 'Figure';
      }

      // a book's hyphenated number ("Figure 3-4"), when the book has that figure; otherwise the dash is a
      // range ("Figs. 3–6") and the number ends before it
      function joined(pre, s, r){
        var h;
        while (!r.panel && (h = HYPH.exec(s.slice(r.end))) && (key(pre, r.num + '.' + h[1]) in byKey)) { r.num += '.' + h[1]; r.end += h[0].length; }
        return r;
      }

      // mentions in the text, in the paper's own and in anything added to the page later (the
      // summary card: PaperSummary.swift calls luntaFigures.link for it)
      var SKIP = 'a, script, style, .m-figref, .references, ol.refs, .refs, nav, math, h1, h2, h3, h4, title, button';
      function linkMentions(root){
        var w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, null), t, list = [];
        while ((t = w.nextNode())) if (/fig/i.test(t.nodeValue)) list.push(t);
        list.forEach(function(n){
          var p = n.parentNode; if (!p || !p.closest || p.closest(SKIP)) return;
          var own = outer(p);
          if (!own) {   // a legend just after its figure (captionOf) is the figure's own text too
            var lc = p.closest('.caption'), prev = lc && lc.previousElementSibling;
            if (prev && prev.hasAttribute && prev.hasAttribute('data-m-fig') && captionOf(prev) === lc) own = prev;
          }
          var ownIdx = own ? own.getAttribute('data-m-fig') : null;
          var s = n.nodeValue, out = [], m;
          MENTION.lastIndex = 0;
          while ((m = MENTION.exec(s))) {
            var refs = [joined(m[1], s, { at: m.index, end: m.index + m[0].length, num: m[3], panel: m[4] })];
            MENTION.lastIndex = refs[0].end;
            if (/^fig(ure)?s/i.test(m[2])) {
              var pos = refs[0].end, mm;
              while ((mm = MORE.exec(s.slice(pos)))) {
                var rr = joined(m[1], s, { at: pos + mm[1].length, end: pos + mm[0].length, num: mm[2], panel: mm[3] });
                refs.push(rr); pos = rr.end;
              }
              MENTION.lastIndex = pos;
            }
            for (var r = 0; r < refs.length; r++) {
              var i = byKey[key(m[1], refs[r].num)];
              if (i == null || String(i) === ownIdx) continue;
              out.push({ at: refs[r].at, end: refs[r].end, fig: i, panel: refs[r].panel || '' });
            }
          }
          if (!out.length) return;
          var frag = document.createDocumentFragment(), cur = 0;
          out.forEach(function(o){
            if (o.at > cur) frag.appendChild(document.createTextNode(s.slice(cur, o.at)));
            var sp = document.createElement('span');
            sp.className = 'm-figref'; sp.setAttribute('data-fig-ref', o.fig); if (o.panel) sp.setAttribute('data-panel', o.panel);
            sp.textContent = s.slice(o.at, o.end);
            frag.appendChild(sp); cur = o.end;
          });
          if (cur < s.length) frag.appendChild(document.createTextNode(s.slice(cur)));
          p.replaceChild(frag, n);
        });
      }
      if (figs.length) {
        linkMentions(document.body);
        // the paper's own links to figures (JATS cross-references, arXiv): open the figure instead of jumping to it
        document.querySelectorAll('a[href^="#"]').forEach(function(a){
          var id = a.getAttribute('href').slice(1); try { id = decodeURIComponent(id); } catch (x) {}
          var f = outer(id ? document.getElementById(id) : null);
          if (!f || !f.hasAttribute('data-m-fig') || outer(a) === f) return;
          a.classList.add('m-figref'); a.setAttribute('data-fig-ref', f.getAttribute('data-m-fig'));
          var pm = /\d\s*([A-Za-z]{1,2})\s*$/.exec(a.textContent) || /^\s*([A-Za-z])\s*$/.exec(a.textContent);
          if (pm) a.setAttribute('data-panel', pm[1]);
        });
      }

      // where each figure is in the page's text (as a highlight's offset: in a book read chapter by chapter
      // in the whole book's text), its first character or the text after it: a region marked on the figure
      // is listed there among the highlights. Figures add no text, so it stays put once known.
      var figAt = null;
      function starts(){
        if (figAt) return figAt;
        var mb = document.querySelector('meta[name="lunta-text-base"]'), base = mb ? (parseInt(mb.getAttribute('content'), 10) || 0) : 0;
        var w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: function(n){
          var q = n.parentNode && n.parentNode.nodeName.toLowerCase();
          return (q === 'script' || q === 'style') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT; } }), n, pos = 0, k = 0;
        figAt = [];
        while ((n = w.nextNode())) {
          while (k < figs.length && (figs[k].contains(n) || (figs[k].compareDocumentPosition(n) & 4))) figAt[k++] = pos + base;
          pos += n.nodeValue.length;
        }
        while (k < figs.length) figAt[k++] = pos + base;
        return figAt;
      }
      // what the app needs to show figure i (its images, label, title, caption, highlights in the caption,
      // where it is in the text)
      function data(i){
        var f = figs[i], p = parts(f);
        var srcs = Array.prototype.slice.call(f.querySelectorAll('img')).map(function(x){ return x.src; });
        return { index: i, srcs: srcs, label: p.label, title: p.title, caption: p.caption, marks: p.marks, at: starts()[i] || 0 };
      }
      function all(){ return figs.map(function(_, i){ return data(i); }); }
      function send(m){ try { window.webkit.messageHandlers.fig.postMessage(m); return true; } catch (x) { return false; } }
      // figure i, with all the others (to go from one to the next in the viewer)
      function openFig(i, panel, img){
        var start = img ? Math.max(0, Array.prototype.slice.call(figs[i].querySelectorAll('img')).indexOf(img)) : 0;
        return send({ all: all(), index: i, start: start, panel: (panel || '').toUpperCase() });
      }
      window.luntaFigures = {
        count: figs.length,
        // text added to the page later (the summary card): its mentions of a figure become links too
        link: function(root){ if (root && figs.length) linkMentions(root); },
        open: function(i, panel){ return figs[i] ? openFig(i, panel, null) : false; },
        data: function(i){ return JSON.stringify({ all: all(), index: i }); },
        // the viewer's caption: a selection in it as the page's passage, and the highlights in it now
        select: function(i, from, to){ return capSelection(i, from, to); },
        marks: function(i){ return figs[i] ? JSON.stringify(parts(figs[i]).marks) : '[]'; },
        // the regions marked on each figure (FigureMarks.swift): {figure index: [colour, …]}, as a badge on its card
        setRegions: function(json){
          var by = {}; try { by = JSON.parse(json) || {}; } catch (x) {}
          document.querySelectorAll('.m-fc-marks').forEach(function(b){
            var c = by[b.getAttribute('data-fig-marks')] || [];
            b.className = 'm-fc-marks' + (c.length ? ' m-' + (/^(yellow|green|blue|pink)$/.test(c[0]) ? c[0] : 'yellow') : '');
            if (c.length) b.setAttribute('data-t', c.length === 1 ? '1 mark' : c.length + ' marks'); else b.removeAttribute('data-t');
            var card = b.closest ? b.closest('.m-figcard') : null;
            if (card) cardName(card);
          });
        }
      };

      // The figure panel beside the text (FigurePanel.swift: iPad and wide Mac windows) shows the figure
      // the text on screen is about. Each paragraph on screen that mentions a figure counts for it, more
      // the nearer the middle of the screen it is (1 there, 0.25 at the top and bottom); a figure placed
      // in the text on screen counts too, less. The figure counting most is shown, the one shown stays
      // while it counts nearly as much (so the panel doesn't flicker between two), and the panel the text
      // names ("Fig. 2B") comes with it. Sent once scrolling pauses (and now and then during a long
      // scroll), only when it changed. While following, a tap on a mention pins its figure instead of
      // opening it; a tap on the same mention again (or unpin) follows the text again.
      var follow = { on: false, cur: -1, panel: '', pin: -1, pinPanel: '', sent: '', timer: null, last: 0 };
      var BLOCK = 'p, li, dd, dt, td, th, blockquote, figcaption, .caption';
      function seen(r, w, h){ return !!r && r.width > 0 && r.height > 0 && r.right > 0 && r.bottom > 0 && r.left < w && r.top < h; }
      function nearMiddle(r, h){
        var c = (Math.max(0, r.top) + Math.min(h, r.bottom)) / 2;
        return 1 - 0.75 * Math.min(1, Math.abs(c - h / 2) / (h / 2));
      }
      // what is on screen: {fig, panel, w (how much it counts), placed (the figure itself), again (its
      // paragraph's second mention of the figure: counted once)}. Scrolling, a
      // mention counts by its paragraph; in pages by itself (a paragraph may run on over the next page)
      function onScreen(){
        var w = window.innerWidth || 0, h = window.innerHeight || 0, out = [];
        if (!w || !h) return out;
        var paged = !!(window.luntaPaged && window.luntaPaged()), blocks = [], counted = {};
        document.querySelectorAll('.m-figref').forEach(function(el){
          var i = +el.getAttribute('data-fig-ref'); if (!figs[i]) return;
          var block = el.closest(BLOCK) || el, r = (paged ? el : block).getBoundingClientRect();
          if (!seen(r, w, h)) return;
          // a paragraph counts once for each figure it mentions (its other mentions may name a panel)
          var b = blocks.indexOf(block); if (b < 0) { b = blocks.length; blocks.push(block); }
          var it = { fig: i, panel: (el.getAttribute('data-panel') || '').toUpperCase(), w: nearMiddle(r, h) };
          if (counted[b + '|' + i]) it.again = true; else counted[b + '|' + i] = true;
          out.push(it);
        });
        figs.forEach(function(f, i){
          var r = f.getBoundingClientRect();
          if (seen(r, w, h)) out.push({ fig: i, panel: '', w: 0.6 * nearMiddle(r, h), placed: true });
        });
        return out;
      }
      // the figure to show for what is on screen (`cur`: the one shown now), and the panel named
      function pick(items, cur){
        var score = {}, best = -1, k;
        items.forEach(function(it){ if (!it.again) score[it.fig] = (score[it.fig] || 0) + it.w; });
        for (k in score) if (best < 0 || score[k] > score[best]) best = +k;
        if (best < 0) return null;
        if (cur >= 0 && cur !== best && score[cur] >= 0.8 * score[best]) best = cur;
        var top = 0, panel = '', pw = 0;
        items.forEach(function(it){ if (it.fig === best && !it.placed) top = Math.max(top, it.w); });
        items.forEach(function(it){ if (it.fig === best && it.panel && it.w >= 0.6 * top && it.w > pw) { panel = it.panel; pw = it.w; } });
        return { fig: best, panel: panel };
      }
      // the letters a legend's panel marker names: "B", "B, C", "B and C", "A–C"
      function letters(s){
        var out = [];
        s.split(/\s*(?:,|and|&)\s*/).forEach(function(x){
          var r = /^([A-Za-z])\s*[–—-]\s*([A-Za-z])$/.exec(x.trim());
          if (r) { for (var c = r[1].toUpperCase().charCodeAt(0), e = r[2].toUpperCase().charCodeAt(0); c <= e && out.length < 26; c++) out.push(String.fromCharCode(c)); }
          else if (/^[A-Za-z]$/.test(x.trim())) out.push(x.trim().toUpperCase());
        });
        return out;
      }
      // where panel `letter` is described in a legend: from each marker naming it ("(B)", "(b, c)", "(A–C)",
      // and "B," "B:" "b)" at a sentence's start) to the next marker, as [start, end] in `text`
      function legendParts(text, letter){
        letter = (letter || '').toUpperCase();
        if (!letter || !text) return [];
        var marks = [], m, out = [];
        var PAREN = /\(\s*([A-Za-z](?:\s*(?:[,–—-]|and|&)\s*[A-Za-z])*)\s*\)/g;
        var BARE = /(^|[.;]\s+)([A-Za-z])(?:[,:)]|\.(?=\s))\s/g;
        while ((m = PAREN.exec(text))) marks.push({ at: m.index, l: letters(m[1]) });
        while ((m = BARE.exec(text))) marks.push({ at: m.index + m[1].length, l: [m[2].toUpperCase()] });
        marks.sort(function(a, b){ return a.at - b.at; });
        marks.forEach(function(k, i){
          if (k.l.indexOf(letter) < 0) return;
          var j = i + 1; while (j < marks.length && marks[j].at === k.at) j++;
          var end = j < marks.length ? marks[j].at : text.length;
          while (end > k.at && /\s/.test(text.charAt(end - 1))) end--;
          var prev = out[out.length - 1];
          if (prev && prev[1] >= k.at - 1) prev[1] = Math.max(prev[1], end); else if (end > k.at) out.push([k.at, end]);
        });
        return out;
      }
      // the figure the panel shows now, sent when it changed (returned, for tests)
      function followNow(){
        if (!follow.on || !figs.length) return null;
        var fig = follow.pin, panel = follow.pinPanel;
        if (fig < 0) {
          var r = pick(onScreen(), follow.cur);
          if (r) { follow.cur = r.fig; follow.panel = r.panel; }
          fig = follow.cur < 0 ? 0 : follow.cur; panel = follow.cur < 0 ? '' : follow.panel;
        }
        var key = fig + '|' + panel + '|' + (follow.pin >= 0);
        if (key !== follow.sent) {
          follow.sent = key;
          var d = data(fig), shown = d.title ? (d.caption ? d.title + ' ' + d.caption : d.title) : d.caption;
          d.panel = panel; d.pinned = follow.pin >= 0; d.count = figs.length; d.ranges = legendParts(shown, panel);
          send({ follow: d });
        }
        return { fig: fig, panel: panel, pinned: follow.pin >= 0 };
      }
      function pinFig(i, panel){
        panel = (panel || '').toUpperCase();
        if (follow.pin === i && follow.pinPanel === panel) { follow.pin = -1; follow.pinPanel = ''; }
        else { follow.pin = i; follow.pinPanel = panel; }
        return followNow();
      }
      function scrolled(){
        if (!follow.on) return;
        clearTimeout(follow.timer);
        var now = Date.now();
        if (now - follow.last > 900) { follow.last = now; followNow(); }
        follow.timer = setTimeout(function(){ follow.last = Date.now(); followNow(); }, 250);
      }
      if (window.addEventListener) { window.addEventListener('scroll', scrolled, { passive: true }); window.addEventListener('resize', scrolled); }
      window.luntaFigures.follow = function(on){
        follow.on = !!on; follow.sent = ''; clearTimeout(follow.timer);
        if (!on) { follow.pin = -1; follow.pinPanel = ''; return null; }
        return followNow();
      };
      window.luntaFigures.followNow = followNow;
      window.luntaFigures.pin = function(i, panel){ return figs[i] ? pinFig(i, panel) : null; };
      window.luntaFigures.unpin = function(){ follow.pin = -1; follow.pinPanel = ''; return followNow(); };
      window.luntaFigures.pick = pick;
      window.luntaFigures.legendParts = legendParts;

      // a card's spoken name: the figure's label and title, and the regions marked on it
      function cardName(card){
        var mk = card.querySelector('.m-fc-marks'), n = mk && mk.getAttribute('data-t');
        var name = card.getAttribute('data-fc-name') || '';
        card.setAttribute('aria-label', n ? name + ', ' + n : name);
      }
      // cards shown: the collapsed figure (its image and caption, at no size) is left out for a
      // screen reader, which would otherwise read the whole caption after the card; figures in full:
      // the cards (not shown) are left out instead
      function ariaCards(on){
        figs.forEach(function(f){
          Array.prototype.forEach.call(f.children, function(c){
            var card = c.classList.contains('m-figcard');
            if (card ? !on : on) c.setAttribute('aria-hidden', 'true'); else c.removeAttribute('aria-hidden');
          });
        });
      }

      // the cards
      document.documentElement.classList.toggle('m-cards', window.__luntaFigureCards !== false);
      // (each figure's data once: the cards and the list sent below are made from the same, as a paper
      // with 25 long legends took a tenth of a second for each pass on a Mac while its page stayed black)
      var initial = [];
      figs.forEach(function(f, i){
        var d = initial[i] = data(i), card = document.createElement('div');
        card.className = 'm-figcard'; card.setAttribute('data-fig-card', i);
        var th = document.createElement('div');
        th.className = 'm-fc-thumb' + (d.srcs.length ? '' : ' m-fc-none');
        if (d.srcs.length) th.style.backgroundImage = 'url(' + JSON.stringify(d.srcs[0]) + ')';
        var tx = document.createElement('div'); tx.className = 'm-fc-text';
        var lb = document.createElement('div'); lb.className = 'm-fc-label'; lb.setAttribute('data-t', d.label);
        tx.appendChild(lb);
        var title = d.title || d.caption.split(/(?<=[a-z0-9)\]][.;:])\s/)[0];
        if (title.length > 220) title = title.slice(0, 220) + '…';
        if (title) { var tt = document.createElement('div'); tt.className = 'm-fc-title'; tt.setAttribute('data-t', title); tx.appendChild(tt); }
        var mk = document.createElement('div'); mk.className = 'm-fc-marks'; mk.setAttribute('data-fig-marks', i); tx.appendChild(mk);
        card.appendChild(th); card.appendChild(tx);
        // VoiceOver and the keyboard: a button named by the figure's label and title (its words are
        // drawn from attributes, which a screen reader doesn't read), reached with Tab, opened with
        // Return or the space bar
        card.setAttribute('role', 'button'); card.setAttribute('tabindex', '0');
        card.setAttribute('data-fc-name', title ? d.label + ': ' + title : d.label);
        cardName(card);
        f.insertBefore(card, f.firstChild);
        f.classList.add('m-carded');
      });
      ariaCards(document.documentElement.classList.contains('m-cards'));
      // the app's setting: cards or figures in full, keeping the place being read
      window.luntaFigureCards = function(on){
        var root = document.documentElement; on = !!on;
        window.__luntaFigureCards = on;
        if (root.classList.contains('m-cards') === on) return;
        var paged = window.luntaPaged && window.luntaPaged();
        var off = !paged && window.luntaReadingOffset ? window.luntaReadingOffset() : null;
        var at = paged && window.luntaPlace ? window.luntaPlace() : null;
        root.classList.toggle('m-cards', on);
        ariaCards(on);
        if (window.luntaFixOverflow) window.luntaFixOverflow();
        if (paged) {   // to the page holding the place, and keep that place (not the page's first word)
          if (window.luntaTargetPage) window.luntaTargetPage();
          if (at != null && window.luntaKeepPlace) window.luntaKeepPlace(at);
        }
        else if (off != null && off > 0 && window.luntaScrollToOffset) window.luntaScrollToOffset(off);
      };
      // anything in a collapsed figure (a highlight or the narration in its caption) is shown by its card
      // (after the other scripts, so page turning's own version is the one wrapped)
      setTimeout(function(){
        var prev = Element.prototype.scrollIntoView;
        Element.prototype.scrollIntoView = function(o){
          var f = document.documentElement.classList.contains('m-cards') && this.closest ? this.closest('figure.m-carded') : null;
          var card = f ? f.querySelector('.m-figcard') : null;
          return prev.call(card && card !== this ? card : this, o);
        };
      }, 0);
      if (figs.length) send({ list: initial });   // (as all() gives it: the cards add no text or images)

      // a card focused with the keyboard (Tab, or VoiceOver's focus): Return or the space bar opens it
      document.addEventListener('keydown', function(e){
        var t = e.target, card = t && t.classList && t.classList.contains('m-figcard') ? t : null;
        if (!card || (e.key !== 'Enter' && e.key !== ' ')) return;
        if (!openFig(+card.getAttribute('data-fig-card'), '', null)) return;
        e.preventDefault(); e.stopImmediatePropagation();
      }, true);

      // taps on a mention, a card or an image open the figure (not a page turn, highlight or link)
      document.addEventListener('click', function(e){
        var t = e.target; if (!t || !t.closest) return;
        var ref = t.closest('.m-figref'), card = ref ? null : t.closest('.m-figcard'), img = ref || card ? null : t.closest('img');
        if (!ref && !card && !img) return;
        var sel = window.getSelection();
        if (ref) {
          if (sel && !sel.isCollapsed) return;
          var i = +ref.getAttribute('data-fig-ref'); if (!figs[i]) return;
          if (follow.on) pinFig(i, ref.getAttribute('data-panel'));   // the figure panel: pinned there (again: unpinned)
          else if (!openFig(i, ref.getAttribute('data-panel'), null)) return;
        } else if (card) {
          if (!openFig(+card.getAttribute('data-fig-card'), '', null)) return;
        } else {
          var f = outer(img), k = f ? figs.indexOf(f) : -1;
          if (k >= 0) { if (!openFig(k, '', img)) return; }
          else {
            var box = img.closest('.table-wrap'), p = box ? parts(box) : null;
            if (!send({ srcs: [img.src], label: p ? p.label : '', title: p ? p.title : '', caption: p ? p.caption : norm(img.getAttribute('alt')) })) return;
          }
        }
        e.preventDefault(); e.stopImmediatePropagation();
      }, true);
    })();
    """#
}

/// A figure on its own: the image large (pinch, scroll or double-tap to zoom), its label and full
/// caption below; swipe (iPhone) or use the arrow keys (Mac) for the paper's other figures.
/// Black in dark mode.
struct FigureViewer: View {
    let figure: ReaderFigure
    /// The reader whose page the figure is in: its caption can then be highlighted like the text.
    var controller: ReaderController? = nil
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var current: Int
    @State private var showCaption = true
    /// The Mark tool: dragging on the image marks a region (FigureMarks.swift).
    @State private var marking = false
    /// Shown as a card over the text (`figureOverlay`): closing goes through this instead of dismiss.
    var onClose: (() -> Void)? = nil

    init(figure: ReaderFigure, controller: ReaderController? = nil, onClose: (() -> Void)? = nil) {
        self.figure = figure
        self.controller = controller
        self.onClose = onClose
        _current = State(initialValue: figure.set.isEmpty ? 0 : figure.index)
    }

    private func close() { if let onClose { onClose() } else { dismiss() } }

    private var figures: [ReaderFigure] { figure.set.isEmpty ? [figure] : figure.set }

    /// The Previous and Next buttons are in the bar (not on the iPhone).
    private var showsArrows: Bool {
        #if os(iOS)
        UIDevice.current.userInterfaceIdiom == .pad
        #else
        true
        #endif
    }

    /// The next (1) or previous (-1) figure. On the iPhone and iPad the pages slide there, as a
    /// swipe does (at once with Reduce Motion); the Mac shows it at once.
    private func step(_ by: Int) {
        let to = max(0, min(figures.count - 1, current + by))
        guard to != current else { return }
        #if os(iOS)
        withMotion(.easeInOut(duration: 0.25)) { current = to }
        #else
        current = to
        #endif
    }

    private var shown: ReaderFigure { figures[min(current, figures.count - 1)] }
    private var background: Color { scheme == .dark ? .black : Color(red: 1, green: 0.992, blue: 0.973) }   // the reader's paper

    var body: some View {
        VStack(spacing: 0) {
            header
            pages
        }
        .background(background.ignoresSafeArea())
        #if DEBUG
        .task {   // simulator test: -figNext goes to the next figure, -figClose closes the viewer
            let args = ProcessInfo.processInfo.arguments
            if args.contains("-figNext") { try? await Task.sleep(for: .seconds(3)); withAnimation { current = min(figures.count - 1, current + 1) } }
            guard args.contains("-figClose") else { return }
            try? await Task.sleep(for: .seconds(4)); close()
        }
        #endif
        #if os(macOS)
        .frame(minWidth: onClose == nil ? 760 : nil, idealWidth: onClose == nil ? 1100 : nil,
               minHeight: onClose == nil ? 600 : nil, idealHeight: onClose == nil ? 860 : nil)
        #endif
    }

    @ViewBuilder private var pages: some View {
        #if os(iOS)
        TabView(selection: $current) {
            ForEach(figures.indices, id: \.self) { i in
                FigurePage(figure: figures[i], start: figures[i].id == figure.id ? figure.start : (figures[i].focus.isEmpty ? 0 : figures[i].start),
                           showCaption: showCaption, dark: scheme == .dark, controller: controller, all: figures, marking: marking)
                    .tag(i)
            }
        }
        .tabViewStyle(.page(indexDisplayMode: .never))
        #else
        FigurePage(figure: shown, start: shown.id == figure.id ? figure.start : (shown.focus.isEmpty ? 0 : shown.start),
                   showCaption: showCaption, dark: scheme == .dark, controller: controller, all: figures, marking: marking)
            .id(current)
        #endif
    }

    private var header: some View {
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 1) {
                Text(shown.label.isEmpty ? "Figure" : shown.label).font(.headline).lineLimit(1)
                let panel = shown.id == figure.id ? figure.panel : ""
                if !panel.isEmpty || figures.count > 1 {
                    Text([panel.isEmpty ? nil : "Panel \(panel)", figures.count > 1 ? "\(current + 1) of \(figures.count)" : nil]
                        .compactMap { $0 }.joined(separator: " · "))
                        .font(.caption).monospacedDigit().foregroundStyle(.secondary)
                }
            }
            // VoiceOver: the figure's name and place, and swipe up or down for the next or previous
            // figure (a swipe across the image, as on the iPhone, isn't one VoiceOver passes on)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .modifier(FigureStepAction(enabled: figures.count > 1, step: step))
            Spacer()
            // the paper's other figures: the arrows on the Mac and the iPad (and ← → on a keyboard);
            // the iPhone swipes (its bar has no room for them)
            if figures.count > 1, showsArrows {
                Button { step(-1) } label: { Image(systemName: "chevron.left") }
                    .disabled(current == 0).keyboardShortcut(.leftArrow, modifiers: []).help("Previous figure (←)")
                    .accessibilityLabel("Previous Figure")
                    .accessibilityIdentifier("figure.previous")
                Button { step(1) } label: { Image(systemName: "chevron.right") }
                    .disabled(current == figures.count - 1).keyboardShortcut(.rightArrow, modifiers: []).help("Next figure (→)")
                    .accessibilityLabel("Next Figure")
                    .accessibilityIdentifier("figure.next")
            }
            if controller?.model != nil, shown.inPage, !shown.images.isEmpty {
                Button { marking.toggle() } label: {
                    Image(systemName: marking ? "rectangle.dashed.badge.record" : "rectangle.dashed")
                        .foregroundStyle(marking ? Color.accentColor : Color.primary.opacity(0.85))
                }
                #if os(iOS)
                .help(marking ? "Done marking" : "Mark a region: drag on the image (or long-press and drag)")
                #else
                .help(marking ? "Done marking" : "Mark a region: drag on the image (or ⌥-drag)")
                #endif
                .accessibilityLabel(marking ? "Done Marking" : "Mark a Region")
            }
            if figures.contains(where: { !$0.caption.isEmpty || !$0.title.isEmpty }) {
                Button { withAnimation(.easeInOut(duration: 0.2)) { showCaption.toggle() } } label: {
                    Image(systemName: showCaption ? "text.below.photo.fill" : "text.below.photo")
                }
                .help(showCaption ? "Hide the caption" : "Show the caption")
                .accessibilityLabel(showCaption ? "Hide Caption" : "Show Caption")
            }
            Button { close() } label: { Image(systemName: "xmark.circle.fill").symbolRenderingMode(.hierarchical) }
                .keyboardShortcut(.cancelAction)
                .help("Back to the text")
                .accessibilityLabel("Close")
        }
        .font(.title2)
        .buttonStyle(.plain).pointerCue()
        .foregroundStyle(Color.primary.opacity(0.85))
        .padding(.horizontal, 16).padding(.vertical, 10)
    }
}

/// VoiceOver's swipe up / down on the figure viewer's title: the next or previous figure.
private struct FigureStepAction: ViewModifier {
    let enabled: Bool
    let step: (Int) -> Void
    func body(content: Content) -> some View {
        if enabled {
            content.accessibilityAdjustableAction { d in
                switch d {
                case .increment: step(1)
                case .decrement: step(-1)
                @unknown default: break
                }
            }
        } else { content }
    }
}

/// One figure in the viewer: its image(s) and caption.
///
/// The caption's highlights are the reading view's: a passage selected here is turned into the page's
/// passage of those words (`captionSelection`, figureJS's luntaFigures.select) and saved as the reader
/// saves a selection (Highlight, Add Note, Color in the selection menu; at once in highlight mode),
/// so it shows in the text, the Highlights & Notes list, outlines and summaries, and syncs. The marks
/// drawn here are those the page has in the caption (`captionMarks`), again after each redraw; tapping
/// one opens its editor.
private struct FigurePage: View {
    let figure: ReaderFigure
    let showCaption: Bool
    let dark: Bool
    let controller: ReaderController?
    /// All the page's figures (in its order): where marks are placed.
    var all: [ReaderFigure] = []
    /// The Mark tool is on.
    var marking = false
    @State private var image: Int
    /// Regions marked on this figure.
    @State private var regions: [RegionMark] = []
    /// A mark to show (zoomed to, flashed) once.
    @State private var focus = ""
    @State private var captionHeight: CGFloat = 0
    @State private var marks: [FigureMark]
    @State private var editing: Annotation?
    /// A new note on the caption being written: saved only by the editor's Save (HighlightDraft).
    @State private var noteDraft: HighlightDraft?
    /// Bumped to take the selection out of the caption (once its passage is highlighted).
    @State private var deselect = 0
    @AppStorage("highlightMode") private var highlightMode = false
    @AppStorage("highlightModeColor") private var highlightModeColor = HighlightColor.yellow.rawValue

    init(figure: ReaderFigure, start: Int, showCaption: Bool, dark: Bool, controller: ReaderController? = nil,
         all: [ReaderFigure] = [], marking: Bool = false) {
        self.figure = figure; self.showCaption = showCaption; self.dark = dark; self.controller = controller
        self.all = all; self.marking = marking
        _image = State(initialValue: start)
        _marks = State(initialValue: figure.marks)
    }

    /// A figure of the reader's page (not a table's image alone), with the library at hand.
    private var canHighlight: Bool { figure.inPage && controller?.model != nil }

    private var hasCaption: Bool { !figure.caption.isEmpty || !figure.title.isEmpty }

    var body: some View {
        GeometryReader { geo in
            VStack(spacing: 0) {
                if figure.images.indices.contains(image) {
                    ZoomableImage(url: figure.images[image], dark: dark, tool: markTool)
                        .id(figure.images[image])
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .overlay(alignment: .bottom) {
                            if figure.images.count > 1 {   // a figure in several images
                                HStack(spacing: 14) {
                                    Button { image = max(0, image - 1) } label: { Image(systemName: "chevron.left") }.disabled(image == 0)
                                    Text("Image \(image + 1) of \(figure.images.count)").font(.caption).monospacedDigit()
                                    Button { image = min(figure.images.count - 1, image + 1) } label: { Image(systemName: "chevron.right") }
                                        .disabled(image == figure.images.count - 1)
                                }
                                .buttonStyle(.plain).pointerCue()
                                .padding(.horizontal, 12).padding(.vertical, 6)
                                .background(.regularMaterial, in: Capsule())
                                .padding(8)
                            }
                        }
                } else if figure.images.isEmpty && !hasCaption {
                    Spacer()
                }
                if showCaption, hasCaption {
                    Divider()
                    ScrollView {
                        caption
                            .frame(maxWidth: 760, alignment: .leading)
                            .frame(maxWidth: .infinity, alignment: .center)
                            .padding(.horizontal, 18).padding(.vertical, 14)
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { captionHeight = $0 }
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    // as tall as the caption, up to 40% of the screen (all of it when there's no image)
                    .frame(height: figure.images.isEmpty ? nil : min(max(captionHeight, 60), geo.size.height * 0.4))
                    .frame(maxHeight: figure.images.isEmpty ? .infinity : nil, alignment: .top)
                }
            }
        }
        .onReceive(controller?.$annotationsShown.eraseToAnyPublisher() ?? Empty().eraseToAnyPublisher()) { _ in reloadMarks(); reloadRegions() }
        .task {
            reloadRegions()
            // opened at a mark: zoomed to it and flashed, once
            if !figure.focus.isEmpty, regions.contains(where: { $0.id == figure.focus }) {
                try? await Task.sleep(for: .milliseconds(450))
                focus = figure.focus
                try? await Task.sleep(for: .seconds(2))
                focus = ""
            }
        }
        .sheet(item: $editing) { a in
            if let model = controller?.model {
                AnnotationEditor(annotation: a) { [weak controller] in controller?.showAnnotations(model.annotations(a.paperId)) }
                    .environmentObject(model)
                    .environment(\.highlightUndo, controller?.undo)
            }
        }
        .sheet(item: $noteDraft) { d in
            if let model = controller?.model {
                AnnotationEditor(annotation: d.annotation, draft: d) { [weak controller] in controller?.showAnnotations(model.annotations(d.annotation.paperId)) }
                    .environmentObject(model)
                    .environment(\.highlightUndo, controller?.undo)
            }
        }
    }

    private var caption: some View {
        CaptionText(text: figure.shown, titleLength: figure.title.utf16.count, marks: marks, dark: dark,
                    actions: canHighlight ? CaptionActions(menu: highlight, mark: edit, selected: { highlight(.highlight(modeColor), $0) }) : nil,
                    modeColor: canHighlight && highlightMode ? modeColor : nil, deselect: deselect)
    }

    private var modeColor: HighlightColor { HighlightColor(rawValue: highlightModeColor) ?? .yellow }

    /// Marks on the image shown: drawn over it, and drawn anew with the Mark tool, in highlight mode
    /// (at once, in its colour), with a long press (⌥ on the Mac) or the Apple Pencil.
    private var markTool: MarkTool {
        MarkTool(regions: regions.filter { $0.image == image }, enabled: canHighlight, direct: canHighlight && (marking || highlightMode),
                 color: highlightMode ? modeColor : FigureMarkColor.current, focus: focus,
                 onDraw: { addRegion($0) }, onTap: { edit($0) })
    }

    /// The regions marked on this figure, as the library has them now.
    private func reloadRegions() {
        guard let controller, figure.inPage else { return }
        regions = controller.regionMarks(figure: figure.index, figs: all.isEmpty ? controller.figures : all)
    }

    /// A region drawn on the image: saved as a mark (undo takes it away); its editor opens for a
    /// colour and a note, except in highlight mode (marked in its colour, nothing more to do).
    private func addRegion(_ r: CGRect) {
        guard let controller, let model = controller.model, figure.images.indices.contains(image) else { return }
        let url = figure.images[image]
        let region = FigureRegion(figure: figure.label, index: UInt32(max(0, figure.index)), image: url.lastPathComponent,
                                  hash: imageHash(path: url.isFileURL ? url.path : url.absoluteString), imageIndex: UInt32(image),
                                  x: Double(r.minX), y: Double(r.minY), w: Double(r.width), h: Double(r.height), shape: "rect",
                                  start: UInt64(max(0, figure.at)))
        let paper = controller.paperID
        let saved = model.addFigureMark(paper, region: region, color: highlightMode ? modeColor : FigureMarkColor.current,
                                        caption: figure.shown, undo: controller.undo)
        controller.showAnnotations(model.annotations(paper))
        reloadRegions()
        if !highlightMode, let saved { editing = saved }
    }

    /// The highlights the page has in this caption now.
    private func reloadMarks() {
        guard let controller, figure.inPage else { return }
        Task { if let m = await controller.captionMarks(figure: figure.index) { marks = m } }
    }

    /// Highlight (or Add Note on) the passage `range` of the caption, as the reader does for a selection in the text.
    private func highlight(_ action: ReaderMenuAction, _ range: NSRange) {
        guard let controller, let model = controller.model, range.length > 0 else { return }
        var color = HighlightColor.yellow
        if case .highlight(let c) = action {
            color = c
            // coloured at once; the page's redraw replaces it with the highlight itself
            marks.append(FigureMark(text: "", color: c.rawValue, start: range.location, end: NSMaxRange(range), id: "__pending"))
        }
        let paper = controller.paperID
        Task {
            guard let sel = await controller.captionSelection(figure: figure.index, range: range) else { reloadMarks(); return }
            if case .note = action {
                noteDraft = await model.draftHighlightMerging(paper, sel, color: color, controller: controller)
                deselect += 1
                return
            }
            _ = await model.addHighlightMerging(paper, sel, color: color, controller: controller, undo: controller.undo)
            deselect += 1
            controller.showAnnotations(model.annotations(paper))
        }
    }

    /// A highlight in the caption tapped: its editor (colour, note, Copy Quote, Delete).
    private func edit(_ id: String) {
        guard let controller, let model = controller.model else { return }
        editing = model.annotations(controller.paperID).first { $0.id == id }
    }
}

/// What a selection or a tap in the caption does (nil: the caption is only read and copied).
struct CaptionActions {
    /// Highlight, Highlight in a colour or Add Note, from the selection menu.
    var menu: (ReaderMenuAction, NSRange) -> Void
    /// A highlight tapped (its id).
    var mark: (String) -> Void
    /// Highlight mode: a selection finished.
    var selected: (NSRange) -> Void
}

/// The caption's text: the title in bold, then the caption, with the reader's highlights coloured
/// (a note's dotted underline as in the text), in the reader's colours.
private func captionAttributed(_ text: String, titleLength: Int, marks: [FigureMark], dark: Bool) -> NSAttributedString {
    #if os(iOS)
    let base = UIFont.preferredFont(forTextStyle: .callout)
    let bold = UIFont.systemFont(ofSize: base.pointSize, weight: .semibold)
    let ink = dark ? UIColor(red: 0.847, green: 0.835, blue: 0.808, alpha: 1) : UIColor.label   // the reader's text
    func platform(_ c: Color) -> UIColor { UIColor(c) }
    #else
    let base = NSFont.preferredFont(forTextStyle: .callout)
    let bold = NSFont.systemFont(ofSize: base.pointSize, weight: .semibold)
    let ink = dark ? NSColor(red: 0.847, green: 0.835, blue: 0.808, alpha: 1) : NSColor.labelColor
    func platform(_ c: Color) -> NSColor { NSColor(c) }
    #endif
    let para = NSMutableParagraphStyle()
    para.lineSpacing = 3
    let s = NSMutableAttributedString(string: text, attributes: [.font: base, .foregroundColor: ink, .paragraphStyle: para])
    let n = (text as NSString).length
    if titleLength > 0 { s.addAttribute(.font, value: bold, range: NSRange(location: 0, length: min(titleLength, n))) }
    for m in marks {
        let a = max(0, min(m.start, n)), b = max(a, min(m.end, n))
        guard b > a else { continue }
        let r = NSRange(location: a, length: b - a)
        let color = (HighlightColor(rawValue: m.color) ?? .yellow).color.opacity(dark ? 0.35 : 0.45)
        s.addAttribute(.backgroundColor, value: platform(color), range: r)
        if m.note {
            s.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue | NSUnderlineStyle.patternDot.rawValue, range: r)
            s.addAttribute(.underlineColor, value: platform(Color(red: 0.78, green: 0.47, blue: 0.16)), range: r)
        }
    }
    return s
}

/// The id of the highlight drawn at `point` (in the text container's coordinates), if any.
private func markID(at point: CGPoint, layout lm: NSLayoutManager, container tc: NSTextContainer, marks: [FigureMark]) -> String? {
    guard lm.numberOfGlyphs > 0 else { return nil }
    let g = lm.glyphIndex(for: point, in: tc)
    guard lm.boundingRect(forGlyphRange: NSRange(location: g, length: 1), in: tc).contains(point) else { return nil }
    let i = lm.characterIndexForGlyph(at: g)
    return marks.first { !$0.id.isEmpty && $0.id != "__pending" && i >= $0.start && i < $0.end }?.id
}

private func longEnough(_ text: String, _ r: NSRange) -> Bool {
    guard r.length > 0, NSMaxRange(r) <= (text as NSString).length else { return false }
    return (text as NSString).substring(with: r).trimmingCharacters(in: .whitespacesAndNewlines).count >= 2
}

#if os(iOS)
/// The caption as selectable text with the reader's selection menu (Highlight, Add Note, Color).
private struct CaptionText: UIViewRepresentable {
    let text: String
    let titleLength: Int
    let marks: [FigureMark]
    let dark: Bool
    var actions: CaptionActions?
    /// Highlight mode's colour (nil: off): a selection is highlighted when it stops changing.
    var modeColor: HighlightColor?
    var deselect = 0

    func makeUIView(context: Context) -> UITextView {
        let v = UITextView(usingTextLayoutManager: false)
        v.isEditable = false
        v.isSelectable = true
        v.isScrollEnabled = false
        v.backgroundColor = .clear
        v.textContainerInset = .zero
        v.textContainer.lineFragmentPadding = 0
        v.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        v.delegate = context.coordinator
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.tapped(_:)))
        tap.delegate = context.coordinator
        v.addGestureRecognizer(tap)
        context.coordinator.view = v
        return v
    }

    func updateUIView(_ v: UITextView, context: Context) {
        let c = context.coordinator
        c.parent = self
        let s = captionAttributed(text, titleLength: titleLength, marks: marks, dark: dark)
        if v.attributedText != s {
            let keep = v.selectedRange
            v.attributedText = s
            if NSMaxRange(keep) <= (text as NSString).length { v.selectedRange = keep }
        }
        v.tintColor = modeColor.map { UIColor($0.color) }
        if c.deselected != deselect { c.deselected = deselect; v.selectedRange = NSRange(location: 0, length: 0) }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView v: UITextView, context: Context) -> CGSize? {
        let w = proposal.width.flatMap { $0.isFinite && $0 > 0 ? $0 : nil } ?? 320
        return CGSize(width: w, height: ceil(v.sizeThatFits(CGSize(width: w, height: .greatestFiniteMagnitude)).height))
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    @MainActor final class Coordinator: NSObject, UITextViewDelegate, UIGestureRecognizerDelegate {
        var parent: CaptionText
        weak var view: UITextView?
        var deselected = 0
        private var waiting: Task<Void, Never>?
        init(_ p: CaptionText) { parent = p; deselected = p.deselect }

        func textView(_ tv: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
            guard let a = parent.actions, range.length > 0 else { return nil }
            let hl = UIAction(title: "Highlight", image: UIImage(systemName: "highlighter")) { _ in a.menu(.highlight(.yellow), range) }
            let note = UIAction(title: "Add Note", image: UIImage(systemName: "note.text.badge.plus")) { _ in a.menu(.note, range) }
            let colors = UIMenu(title: "Color", image: UIImage(systemName: "paintpalette"), children: HighlightColor.allCases.map { c in
                UIAction(title: c.name) { _ in a.menu(.highlight(c), range) }
            })
            return UIMenu(children: [UIMenu(title: "", options: .displayInline, children: [hl, note, colors])] + suggestedActions)
        }

        /// Highlight mode: when the selection has stopped changing for a moment (its handles can be
        /// dragged, so there is no "done"), as in the text.
        func textViewDidChangeSelection(_ tv: UITextView) {
            waiting?.cancel()
            guard parent.modeColor != nil, parent.actions != nil, longEnough(parent.text, tv.selectedRange) else { return }
            let r = tv.selectedRange
            waiting = Task { [weak self, weak tv] in
                try? await Task.sleep(for: .milliseconds(500))
                guard !Task.isCancelled, let self, let tv, tv.selectedRange == r, self.parent.modeColor != nil else { return }
                self.parent.actions?.selected(r)
            }
        }

        @objc func tapped(_ g: UITapGestureRecognizer) {
            guard let tv = view, let a = parent.actions, tv.selectedRange.length == 0 else { return }
            let p = g.location(in: tv)
            let at = CGPoint(x: p.x - tv.textContainerInset.left, y: p.y - tv.textContainerInset.top)
            if let id = markID(at: at, layout: tv.layoutManager, container: tv.textContainer, marks: parent.marks) { a.mark(id) }
        }

        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
    }
}
#else
/// The caption as selectable text with the reader's menu (Highlight, Highlight in Color, Add Note…).
private struct CaptionText: NSViewRepresentable {
    let text: String
    let titleLength: Int
    let marks: [FigureMark]
    let dark: Bool
    var actions: CaptionActions?
    /// Highlight mode's colour (nil: off): a selection is highlighted when the mouse is released.
    var modeColor: HighlightColor?
    var deselect = 0

    final class TextView: NSTextView {
        var marks: [FigureMark] = []
        var actions: CaptionActions?
        var modeOn = false
        var deselected = 0
        private var finishedAt: TimeInterval = -1

        override func menu(for event: NSEvent) -> NSMenu? {
            let menu = super.menu(for: event) ?? NSMenu()
            guard actions != nil, selectedRange().length > 0 else { return menu }
            let hl = NSMenuItem(title: "Highlight", action: #selector(highlightYellow), keyEquivalent: "")
            hl.target = self
            let sub = NSMenu()
            for c in HighlightColor.allCases {
                let i = NSMenuItem(title: c.name, action: #selector(highlightColor(_:)), keyEquivalent: "")
                i.target = self; i.representedObject = c.rawValue
                sub.addItem(i)
            }
            let colors = NSMenuItem(title: "Highlight in Color", action: nil, keyEquivalent: "")
            colors.submenu = sub
            let note = NSMenuItem(title: "Add Note…", action: #selector(addNote), keyEquivalent: "")
            note.target = self
            menu.insertItem(.separator(), at: 0)
            menu.insertItem(note, at: 0)
            menu.insertItem(colors, at: 0)
            menu.insertItem(hl, at: 0)
            return menu
        }
        @objc private func highlightYellow() { actions?.menu(.highlight(.yellow), selectedRange()) }
        @objc private func highlightColor(_ sender: NSMenuItem) {
            actions?.menu(.highlight(HighlightColor(rawValue: sender.representedObject as? String ?? "") ?? .yellow), selectedRange())
        }
        @objc private func addNote() { actions?.menu(.note, selectedRange()) }

        // NSTextView follows the drag itself until the button is released: then the click or the
        // selection is done (mouseUp as well, in case it doesn't)
        override func mouseDown(with e: NSEvent) {
            super.mouseDown(with: e)
            if NSEvent.pressedMouseButtons & 1 == 0 { finished(e) }
        }
        override func mouseUp(with e: NSEvent) {
            super.mouseUp(with: e)
            finished(e)
        }
        private func finished(_ e: NSEvent) {
            guard let actions, e.timestamp != finishedAt else { return }
            finishedAt = e.timestamp
            let r = selectedRange()
            if r.length == 0 {
                guard e.clickCount == 1, let lm = layoutManager, let tc = textContainer else { return }
                let p = convert(e.locationInWindow, from: nil)
                let at = CGPoint(x: p.x - textContainerOrigin.x, y: p.y - textContainerOrigin.y)
                if let id = markID(at: at, layout: lm, container: tc, marks: marks) { actions.mark(id) }
            } else if modeOn, longEnough(string, r) {
                actions.selected(r)
            }
        }
    }

    func makeNSView(context: Context) -> TextView {
        let v = TextView(usingTextLayoutManager: false)
        v.isEditable = false
        v.isSelectable = true
        v.isRichText = true
        v.drawsBackground = false
        v.textContainerInset = .zero
        v.textContainer?.lineFragmentPadding = 0
        v.textContainer?.widthTracksTextView = true
        v.isVerticallyResizable = false
        v.isHorizontallyResizable = false
        v.deselected = deselect
        v.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return v
    }

    func updateNSView(_ v: TextView, context: Context) {
        v.marks = marks
        v.actions = actions
        v.modeOn = modeColor != nil
        let s = captionAttributed(text, titleLength: titleLength, marks: marks, dark: dark)
        if v.textStorage.map({ !$0.isEqual(to: s) }) ?? true {
            let keep = v.selectedRange()
            v.textStorage?.setAttributedString(s)
            if NSMaxRange(keep) <= (text as NSString).length { v.setSelectedRange(keep) }
        }
        v.selectedTextAttributes = [.backgroundColor: modeColor.map { NSColor($0.color).withAlphaComponent(0.55) } ?? NSColor.selectedTextBackgroundColor]
        if v.deselected != deselect { v.deselected = deselect; v.setSelectedRange(NSRange(location: 0, length: 0)) }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView v: TextView, context: Context) -> CGSize? {
        let w = proposal.width.flatMap { $0.isFinite && $0 > 0 ? $0 : nil } ?? 320
        guard let lm = v.layoutManager, let tc = v.textContainer else { return nil }
        tc.containerSize = NSSize(width: w, height: .greatestFiniteMagnitude)
        lm.ensureLayout(for: tc)
        return CGSize(width: w, height: ceil(lm.usedRect(for: tc).height))
    }
}
#endif

/// All the paper's figures, as a grid of thumbnails; tap one to open it.
struct FigureGrid: View {
    @ObservedObject var controller: ReaderController
    @Environment(\.dismiss) private var dismiss
    @State private var viewing: ReaderFigure?

    var body: some View {
        NavigationStack {
            ScrollView {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 14)], spacing: 18) {
                    ForEach(Array(controller.figures.enumerated()), id: \.offset) { i, f in
                        Button { open(i) } label: { cell(f) }
                            .buttonStyle(.plain).pointerCue()
                    }
                }
                .padding()
            }
            .navigationTitle("Figures")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                #if os(macOS)
                ToolbarItem(placement: .automatic) { FigureSettingPicker() }   // (on the iPhone it's in the reader's menu)
                #endif
            }
        }
        #if os(iOS)
        .fullScreenCover(item: $viewing) { FigureViewer(figure: $0, controller: controller) }
        #else
        .sheet(item: $viewing) { FigureViewer(figure: $0, controller: controller) }
        .frame(minWidth: 620, idealWidth: 760, minHeight: 480, idealHeight: 640)
        #endif
        #if DEBUG
        .task {   // simulator test: -figGridOpen <n> opens figure n from the grid
            let args = ProcessInfo.processInfo.arguments
            guard let k = args.firstIndex(of: "-figGridOpen"), args.indices.contains(k + 1), let n = Int(args[k + 1]) else { return }
            try? await Task.sleep(for: .seconds(3)); open(n)
        }
        #endif
    }

    private func cell(_ f: ReaderFigure) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            FigureThumbnail(url: f.images.first)
                .frame(height: 130).frame(maxWidth: .infinity)
                .background(Color.white)
                .clipShape(RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Color.secondary.opacity(0.25)))
            Text(f.label.isEmpty ? "Figure" : f.label).font(.subheadline.weight(.semibold)).lineLimit(1)
            if !f.title.isEmpty || !f.caption.isEmpty {
                Text(f.title.isEmpty ? f.caption : f.title).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
        }
        .contentShape(Rectangle())
    }

    private func open(_ i: Int) {
        Task {
            if let f = await controller.figure(at: i) { viewing = f; return }
            guard controller.figures.indices.contains(i) else { return }
            var f = controller.figures[i]
            f.set = controller.figures
            viewing = f
        }
    }
}

/// A small copy of a figure image, made off the main thread.
private struct FigureThumbnail: View {
    let url: URL?
    @State private var image: CGImage?

    var body: some View {
        ZStack {
            if let image { Image(decorative: image, scale: 1).resizable().scaledToFit().padding(4) }
            else if url == nil { Image(systemName: "photo").font(.title).foregroundStyle(.gray) }
        }
        .task(id: url) {
            guard let url else { return }
            image = await Task.detached(priority: .userInitiated) { () -> CGImage? in
                guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
                let opts: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                             kCGImageSourceThumbnailMaxPixelSize: 480,
                                             kCGImageSourceCreateThumbnailWithTransform: true]
                return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
            }.value
        }
    }
}

/// The reader setting: figures in the text as cards (default) or in full.
struct FigureSettingPicker: View {
    @AppStorage(FigureSetting.key) private var cards = true

    var body: some View {
        Picker(selection: $cards) {
            Label("As Cards", systemImage: "rectangle.grid.1x2").tag(true)
            Label("In Full", systemImage: "photo").tag(false)
        } label: {
            Label("Figures in the Text", systemImage: "photo.on.rectangle")
        }
        .pickerStyle(.menu)
        .help("Show figures in the text as cards or in full")
    }
}

/// The reader's figure support: the grid of figures, and the page following the figure setting.
private struct ReaderFigures: ViewModifier {
    let controller: ReaderController
    @Binding var browsing: Bool
    @AppStorage(FigureSetting.key) private var cards = true

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: $browsing) { FigureGrid(controller: controller) }
            .onChange(of: cards) { _, on in controller.setFigureCards(on) }
            #if DEBUG
            .task {   // simulator test: -figGrid opens the grid of figures
                guard ProcessInfo.processInfo.arguments.contains("-figGrid") else { return }
                try? await Task.sleep(for: .seconds(9)); browsing = true
            }
            #endif
    }
}

extension View {
    /// Adds the figure grid (shown while `browsing`) and applies the figure setting to the page.
    func readerFigures(_ controller: ReaderController, browsing: Binding<Bool>) -> some View {
        modifier(ReaderFigures(controller: controller, browsing: browsing))
    }
}

/// The toolbar button for the figure grid (only when the paper has figures).
struct FiguresButton: View {
    @ObservedObject var controller: ReaderController
    let action: () -> Void
    var body: some View {
        if !controller.figures.isEmpty {
            Button(action: action) { Image(systemName: "photo.on.rectangle.angled") }
                .help("Figures (\(controller.figures.count))")
                .accessibilityLabel("Figures")
        }
    }
}

#if DEBUG
extension ReaderController {
    /// Simulator test (-figTest): logs how many figures and mentions the page linked, scrolls to
    /// the first mention and, with -figOpen, opens it as a tap would.
    func figureTest() async {
        let args = ProcessInfo.processInfo.arguments
        guard args.contains("-figTest") else { return }
        for _ in 0..<40 {
            try? await Task.sleep(for: .milliseconds(500))
            if (try? await webView?.evaluateJavaScript("!!window.luntaFigures && !!window.luntaFixOverflow")) as? Bool == true { break }
        }
        print("FIG overflowJS:", (try? await webView?.evaluateJavaScript("typeof window.luntaFixOverflow")) as? String ?? "-")
        let js = """
        (function(){ var r = document.querySelectorAll('.m-figref'), a = []; for (var i = 0; i < r.length && i < 40; i++) a.push(r[i].textContent + '→' + r[i].getAttribute('data-fig-ref') + (r[i].getAttribute('data-panel') || ''));
          return JSON.stringify({ figures: window.luntaFigures ? window.luntaFigures.count : -1, cards: document.querySelectorAll('.m-figcard').length, cardsOn: document.documentElement.classList.contains('m-cards'), labels: Array.prototype.map.call(document.querySelectorAll('.m-fc-label'), function(x){ return x.getAttribute('data-t'); }), mentions: r.length, sample: a.slice(0, 8) }); })()
        """
        print("FIG", (try? await webView?.evaluateJavaScript(js)) as? String ?? "-"); fflush(stdout)
        if let i = args.firstIndex(of: "-figScroll"), args.indices.contains(i + 1), let n = Int(args[i + 1]) {
            let sel = args.contains("-figCard") ? ".m-figcard" : ".m-figref"   // -figCard: the n-th card instead of mention
            try? await Task.sleep(for: .seconds(6))   // past the restored place's hold
            _ = try? await webView?.evaluateJavaScript("window.luntaHold && luntaHold(); var r = document.querySelectorAll('\(sel)')[\(n)]; if (r) r.scrollIntoView({block: 'center'});")
            try? await Task.sleep(for: .seconds(2))
            print("FIG scrolled"); fflush(stdout)
            try? await Task.sleep(for: .seconds(2))
            if args.contains("-figToggle") {   // the setting changed while reading: the place stays
                for on in [true, false, true] {
                    let before = (try? await webView?.evaluateJavaScript("luntaPlace()")) as? Int ?? -1
                    setFigureCards(on)
                    try? await Task.sleep(for: .seconds(2))
                    let after = (try? await webView?.evaluateJavaScript("luntaPlace()")) as? Int ?? -1
                    print("FIG toggle cards=\(on): place \(before) -> \(after)"); fflush(stdout)
                }
            }
            if args.contains("-figOpen") {
                func place() async -> String {
                    let o = (try? await webView?.evaluateJavaScript("luntaPlace()")) as? Int ?? -1
                    #if os(iOS)
                    let p = webView?.scrollView.contentOffset ?? .zero
                    return "place=\(o) x=\(Int(p.x)) y=\(Int(p.y))"
                    #else
                    return "place=\(o)"
                    #endif
                }
                print("FIG before open:", await place()); fflush(stdout)
                _ = try? await webView?.evaluateJavaScript("document.querySelectorAll('\(sel)')[\(n)].click()")
                for i in 1...12 { try? await Task.sleep(for: .seconds(1)); print("FIG t\(i):", await place()); fflush(stdout) }
            }
        }
    }
}
#endif

#if os(iOS)
import UIKit

struct ZoomableImage: UIViewRepresentable {
    let url: URL
    var dark = false
    /// Regions marked on the image (FigureMarks.swift): drawn over it, zooming with it; new ones drawn
    /// with a long press and a drag, at once with the Mark tool or in highlight mode, and with the Pencil.
    var tool = MarkTool()

    final class ZoomScrollView: UIScrollView {
        var onLayout: (() -> Void)?
        override func layoutSubviews() { super.layoutSubviews(); onLayout?() }
    }

    func makeUIView(context: Context) -> UIScrollView {
        let sv = ZoomScrollView()
        sv.delegate = context.coordinator
        sv.maximumZoomScale = 8
        sv.minimumZoomScale = 1
        sv.showsVerticalScrollIndicator = false
        sv.showsHorizontalScrollIndicator = false
        sv.backgroundColor = .clear
        sv.contentInsetAdjustmentBehavior = .never
        let iv = UIImageView()
        iv.contentMode = .scaleAspectFit
        iv.backgroundColor = .white          // figures with a transparent background
        iv.alpha = dark ? 0.92 : 1
        sv.addSubview(iv)
        context.coordinator.imageView = iv
        sv.onLayout = { [weak sv, weak coordinator = context.coordinator] in if let sv { coordinator?.layout(sv) } }
        let tap = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.doubleTap(_:)))
        tap.numberOfTapsRequired = 2
        sv.addGestureRecognizer(tap)
        context.coordinator.addMarking(sv, iv, doubleTap: tap)
        context.coordinator.load(url, into: iv, sv)
        return sv
    }

    /// The most pixels a figure is decoded at along its longer side: about twice the longest
    /// screen side (2,752 pixels on a 13-inch iPad Pro), still sharp zoomed in a good way. A figure
    /// from a paper can be many thousand pixels each way, and decoding all of it on the main
    /// thread held up the reader as the figure opened.
    static let maxPixels: CGFloat = 5600

    /// The figure's image made smaller, if it is larger than `maxPixels`, off the main thread.
    nonisolated static func decode(_ url: URL, maxPixels: CGFloat) -> UIImage? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let opts: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                     kCGImageSourceThumbnailMaxPixelSize: maxPixels,
                                     kCGImageSourceCreateThumbnailWithTransform: true,
                                     kCGImageSourceShouldCacheImmediately: true]
        // (a thumbnail is never larger than the image: a small one keeps its size)
        guard let cg = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else {
            return UIImage(contentsOfFile: url.path)   // a format Image I/O can't make smaller
        }
        return UIImage(cgImage: cg)
    }

    func updateUIView(_ sv: UIScrollView, context: Context) {
        context.coordinator.imageView?.alpha = dark ? 0.92 : 1
        context.coordinator.update(tool, sv)
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    final class Coordinator: NSObject, UIScrollViewDelegate, UIGestureRecognizerDelegate {
        var imageView: UIImageView?
        private var laidOutFor: CGSize = .zero
        private var tool = MarkTool()
        private var overlay: MarkOverlayView?
        private var press: UILongPressGestureRecognizer?
        private var pencil: UILongPressGestureRecognizer?
        private var tapMark: UITapGestureRecognizer?
        private var drawFrom: CGPoint?
        private var focused = ""
        private weak var scroll: UIScrollView?

        /// The marks' layer over the image, and the gestures that draw and open them.
        func addMarking(_ sv: UIScrollView, _ iv: UIImageView, doubleTap: UITapGestureRecognizer) {
            scroll = sv
            iv.isUserInteractionEnabled = true
            let ov = MarkOverlayView(frame: iv.bounds)
            ov.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            iv.addSubview(ov)
            overlay = ov
            // a finger: a long press, then drag (at once with the Mark tool or in highlight mode)
            let lp = UILongPressGestureRecognizer(target: self, action: #selector(drawing(_:)))
            lp.allowableMovement = .greatestFiniteMagnitude
            lp.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.direct.rawValue)]
            lp.delegate = self
            iv.addGestureRecognizer(lp)
            press = lp
            // the Apple Pencil draws marks as it touches the image
            let pen = UILongPressGestureRecognizer(target: self, action: #selector(drawing(_:)))
            pen.minimumPressDuration = 0
            pen.allowableMovement = .greatestFiniteMagnitude
            pen.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.pencil.rawValue)]
            iv.addGestureRecognizer(pen)
            pencil = pen
            // a tap on a mark: its editor
            let t = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
            t.require(toFail: doubleTap)
            iv.addGestureRecognizer(t)
            tapMark = t
        }

        func update(_ t: MarkTool, _ sv: UIScrollView) {
            tool = t
            press?.isEnabled = t.enabled
            pencil?.isEnabled = t.enabled
            tapMark?.isEnabled = t.enabled && !t.regions.isEmpty
            press?.minimumPressDuration = t.direct ? 0 : 0.35
            // (a long press: the finger held still first, else it moves the image or turns to the next figure)
            press?.allowableMovement = t.direct ? .greatestFiniteMagnitude : 10
            // marking: two fingers move the zoomed image, one draws
            sv.panGestureRecognizer.minimumNumberOfTouches = t.enabled && t.direct ? 2 : 1
            guard let ov = overlay else { return }
            if ov.painter.marks != t.regions || ov.painter.flash != t.focus {
                ov.painter.marks = t.regions
                ov.painter.flash = t.focus
                ov.setNeedsDisplay()
            }
            if !t.focus.isEmpty, t.focus != focused, let m = t.regions.first(where: { $0.id == t.focus }) {
                focused = t.focus
                zoom(to: m, sv)
            }
        }

        /// Zoomed in on a small mark (a large one is shown as it is).
        private func zoom(to m: RegionMark, _ sv: UIScrollView) {
            guard let iv = imageView, m.rect.width < 0.6 || m.rect.height < 0.6 else { return }
            let b = iv.bounds.size
            let r = CGRect(x: m.rect.minX * b.width, y: m.rect.minY * b.height, width: m.rect.width * b.width, height: m.rect.height * b.height)
            sv.zoom(to: r.insetBy(dx: -max(24, r.width * 0.35), dy: -max(24, r.height * 0.35)), animated: true)
        }

        @objc func drawing(_ g: UILongPressGestureRecognizer) {
            guard let ov = overlay else { return }
            let p = g.location(in: ov)
            let zoom = scroll?.zoomScale ?? 1
            switch g.state {
            case .began:
                drawFrom = p
                ov.painter.liveColor = tool.color
                ov.painter.scale = zoom
                if g !== pencil { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
            case .changed:
                guard let s = drawFrom else { return }
                if g.numberOfTouches > 1 { cancel(g); return }   // a pinch: zooming, not marking
                ov.painter.live = CGRect(x: min(s.x, p.x), y: min(s.y, p.y), width: abs(p.x - s.x), height: abs(p.y - s.y)).intersection(ov.bounds)
                ov.setNeedsDisplay()
            case .ended:
                defer { drawFrom = nil; ov.painter.live = nil; ov.setNeedsDisplay() }
                guard let s = drawFrom else { return }
                if abs(p.x - s.x) * zoom >= 10, abs(p.y - s.y) * zoom >= 10 {
                    tool.onDraw(normalizedRegion(s, p, in: ov.bounds.size))
                } else if let id = markAt(p, in: ov.bounds.size, tool.regions, slack: 8 / zoom) {
                    tool.onTap(id)
                }
            default:
                drawFrom = nil; ov.painter.live = nil; ov.setNeedsDisplay()
            }
        }

        private func cancel(_ g: UIGestureRecognizer) {
            drawFrom = nil; overlay?.painter.live = nil; overlay?.setNeedsDisplay()
            g.isEnabled = false; g.isEnabled = tool.enabled
        }

        @objc func tapped(_ g: UITapGestureRecognizer) {
            guard let ov = overlay else { return }
            let zoom = scroll?.zoomScale ?? 1
            if let id = markAt(g.location(in: ov), in: ov.bounds.size, tool.regions, slack: 8 / zoom) { tool.onTap(id) }
        }

        // the long press and the pinch together (a second finger cancels the drawing)
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            other is UIPinchGestureRecognizer
        }

        func scrollViewDidEndZooming(_ sv: UIScrollView, with view: UIView?, atScale scale: CGFloat) {
            // the marks' lines as thick as before, drawn sharp at this zoom
            guard let ov = overlay else { return }
            ov.painter.scale = scale
            ov.contentScaleFactor = (sv.window?.screen.scale ?? 2) * min(scale, 4)
            ov.setNeedsDisplay()
        }

        /// Fits the image to the view (again whenever the view's size changes, e.g. the caption hides).
        /// Decodes the figure off the main thread and lays it out once it is there.
        func load(_ url: URL, into iv: UIImageView, _ sv: UIScrollView) {
            let max = ZoomableImage.maxPixels
            Task { @MainActor [weak self, weak iv, weak sv] in
                let img = await Task.detached(priority: .userInitiated) { ZoomableImage.decode(url, maxPixels: max) }.value
                guard let self, let iv, let sv, iv === self.imageView else { return }
                iv.image = img
                self.laidOutFor = .zero
                self.layout(sv)
                // a mark to show (opened from the list of highlights): zoomed to now that the image has its size
                if !self.focused.isEmpty, let m = self.tool.regions.first(where: { $0.id == self.focused }) { self.zoom(to: m, sv) }
            }
        }

        func layout(_ sv: UIScrollView) {
            guard let iv = imageView, let img = iv.image, sv.bounds.size != laidOutFor, sv.bounds.width > 0, sv.bounds.height > 0 else { return }
            laidOutFor = sv.bounds.size
            sv.zoomScale = 1
            let s = min(sv.bounds.width / img.size.width, sv.bounds.height / img.size.height)
            iv.frame = CGRect(x: 0, y: 0, width: img.size.width * s, height: img.size.height * s)
            sv.contentSize = iv.frame.size
            center(sv)
        }

        func viewForZooming(in sv: UIScrollView) -> UIView? { imageView }
        func scrollViewDidZoom(_ sv: UIScrollView) { center(sv) }

        private func center(_ sv: UIScrollView) {
            guard let iv = imageView else { return }
            let dx = max(0, (sv.bounds.width - iv.frame.width) / 2)
            let dy = max(0, (sv.bounds.height - iv.frame.height) / 2)
            sv.contentInset = UIEdgeInsets(top: dy, left: dx, bottom: dy, right: dx)
        }

        @objc func doubleTap(_ g: UITapGestureRecognizer) {
            guard let sv = g.view as? UIScrollView, let iv = imageView else { return }
            if sv.zoomScale > 1.01 {
                sv.setZoomScale(1, animated: true)
            } else {
                let p = g.location(in: iv)
                let size = CGSize(width: sv.bounds.width / 3, height: sv.bounds.height / 3)
                sv.zoom(to: CGRect(x: p.x - size.width / 2, y: p.y - size.height / 2, width: size.width, height: size.height), animated: true)
            }
        }
    }
}
#else
import AppKit

struct ZoomableImage: NSViewRepresentable {
    let url: URL
    var dark = false
    /// Regions marked on the image (FigureMarks.swift): drawn over it, zooming with it; new ones drawn
    /// with a drag with the Mark tool or in highlight mode, else ⌥-drag; a click on one opens it.
    var tool = MarkTool()

    /// Keeps the image in the middle while it's smaller than the view.
    final class CenteringClipView: NSClipView {
        override func constrainBoundsRect(_ proposed: NSRect) -> NSRect {
            var r = super.constrainBoundsRect(proposed)
            guard let doc = documentView else { return r }
            if doc.frame.width < r.width { r.origin.x = (doc.frame.width - r.width) / 2 }
            if doc.frame.height < r.height { r.origin.y = (doc.frame.height - r.height) / 2 }
            return r
        }
    }

    final class FitScrollView: NSScrollView {
        var onTile: (() -> Void)?
        override func tile() { super.tile(); onTile?() }
    }

    func makeNSView(context: Context) -> NSScrollView {
        let sv = FitScrollView()
        sv.contentView = CenteringClipView()
        sv.allowsMagnification = true
        sv.maxMagnification = 8
        sv.minMagnification = 0.5
        sv.hasVerticalScroller = true
        sv.hasHorizontalScroller = true
        sv.autohidesScrollers = true
        sv.drawsBackground = false
        let iv = NSImageView()
        iv.image = NSImage(contentsOf: url)
        iv.imageScaling = .scaleProportionallyUpOrDown
        iv.wantsLayer = true
        iv.layer?.backgroundColor = NSColor.white.cgColor
        iv.alphaValue = dark ? 0.92 : 1
        sv.documentView = iv
        let click = NSClickGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.doubleClick(_:)))
        click.numberOfClicksRequired = 2
        click.delaysPrimaryMouseButtonEvents = false   // a drag that marks a region starts at once
        sv.addGestureRecognizer(click)
        context.coordinator.scrollView = sv
        sv.onTile = { [weak coordinator = context.coordinator] in coordinator?.fit() }
        let ov = MarkOverlayView(frame: iv.bounds)
        ov.autoresizingMask = [.width, .height]
        iv.addSubview(ov)
        context.coordinator.overlay = ov
        return sv
    }

    func updateNSView(_ sv: NSScrollView, context: Context) {
        sv.documentView?.alphaValue = dark ? 0.92 : 1
        DispatchQueue.main.async { context.coordinator.fit() }
        context.coordinator.update(tool)
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    final class Coordinator: NSObject {
        weak var scrollView: NSScrollView?
        weak var overlay: MarkOverlayView?
        private var fittedFor: CGSize = .zero
        private var focused = ""

        func update(_ t: MarkTool) {
            guard let ov = overlay else { return }
            let redraw = ov.painter.marks != t.regions || ov.painter.flash != t.focus || ov.tool.direct != t.direct
            ov.tool = t
            ov.painter.marks = t.regions
            ov.painter.flash = t.focus
            if redraw { ov.needsDisplay = true; ov.window?.invalidateCursorRects(for: ov) }
            if !t.focus.isEmpty, t.focus != focused, let m = t.regions.first(where: { $0.id == t.focus }), m.rect.width < 0.6 || m.rect.height < 0.6 {
                focused = t.focus
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in
                    guard let sv = self?.scrollView, let ov = self?.overlay, let doc = sv.documentView else { return }
                    let b = ov.bounds.size
                    let r = CGRect(x: m.rect.minX * b.width, y: m.rect.minY * b.height, width: m.rect.width * b.width, height: m.rect.height * b.height)
                    let pad = r.insetBy(dx: -max(24, r.width * 0.35), dy: -max(24, r.height * 0.35))
                    sv.magnify(toFit: ov.convert(pad, to: doc))
                    ov.needsDisplay = true
                }
            }
        }

        /// Fits the image to the view (again whenever the window is resized), unless zoomed in.
        func fit() {
            guard let sv = scrollView, let iv = sv.documentView as? NSImageView, let img = iv.image else { return }
            let box = sv.frame.size
            guard box.width > 0, box.height > 0, box != fittedFor, sv.magnification <= 1.01 else { return }
            fittedFor = box
            let s = min(box.width / img.size.width, box.height / img.size.height)
            iv.frame = CGRect(x: 0, y: 0, width: img.size.width * s, height: img.size.height * s)
            sv.magnification = 1
        }

        @objc func doubleClick(_ g: NSClickGestureRecognizer) {
            guard let sv = scrollView else { return }
            let p = g.location(in: sv.documentView)
            sv.setMagnification(sv.magnification > 1.01 ? 1 : 3, centeredAt: p)
            if sv.magnification <= 1.01 { fittedFor = .zero; fit() }
        }
    }
}
#endif

/// The figure viewer as a card over the reading text: the text stays visible (dimmed) around it,
/// and tapping or clicking it closes the figure, as does the close button or Esc.
private struct FigureOverlay: ViewModifier {
    @Binding var figure: ReaderFigure?
    let controller: ReaderController?

    func body(content: Content) -> some View {
        content
            .overlay {
                if let f = figure {
                    ZStack {
                        Color.black.opacity(0.42)
                            .ignoresSafeArea()
                            .contentShape(Rectangle())
                            .onTapGesture { figure = nil }
                            .accessibilityLabel("Back to the text")
                            .accessibilityAddTraits(.isButton)
                        FigureViewer(figure: f, controller: controller, onClose: { figure = nil })
                            .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                            .shadow(color: .black.opacity(0.35), radius: 24, y: 8)
                            #if os(iOS)
                            .padding(.horizontal, 8)
                            .padding(.top, 44)       // a strip of text stays visible above …
                            .padding(.bottom, 56)    // … and below: tap it to go back
                            #else
                            .padding(36)
                            #endif
                    }
                    .motionTransition(.opacity.combined(with: .scale(scale: 0.97)))
                }
            }
            .animation(.easeOut(duration: 0.18), value: figure?.id)
    }
}

extension View {
    /// Shows `figure` as a card over this view (see `FigureOverlay`); with the reader's `controller`
    /// its caption can be highlighted.
    func figureOverlay(_ figure: Binding<ReaderFigure?>, controller: ReaderController? = nil) -> some View {
        modifier(FigureOverlay(figure: figure, controller: controller))
    }
}
