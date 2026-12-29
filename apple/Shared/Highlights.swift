import SwiftUI
import WebKit
import LuntaCore

// Highlights and notes in the reading view. Each one is anchored by its quote plus a little
// text before and after (and its character offset as a tie-breaker), so it finds its place
// again on any device even if the page's element ids differ. Stored in the core's op log, so
// they sync through iCloud and agents (MCP) can read them.

enum HighlightColor: String, CaseIterable, Identifiable {
    case yellow, green, blue, pink
    var id: String { rawValue }
    var color: Color {
        switch self {
        case .yellow: return Color(red: 0.98, green: 0.83, blue: 0.30)
        case .green: return Color(red: 0.55, green: 0.82, blue: 0.48)
        case .blue: return Color(red: 0.48, green: 0.72, blue: 0.95)
        case .pink: return Color(red: 0.96, green: 0.56, blue: 0.70)
        }
    }
    var name: String { rawValue.capitalized }
}

/// What the user selected in the page.
struct PageSelection: Codable {
    let quote: String
    let prefix: String
    let suffix: String
    let start: Int
    /// "summary" when the passage is in the paper's summary card (PaperSummary.swift), which has a
    /// text of its own; "" (left out) for the paper's own text.
    var space: String?
    /// A passage selected in the PDF: where it is on each of its pages (Annotation.spans), so the
    /// PDF draws it there. Nil (left out) in the reading view.
    var spans: String?

    /// Where a highlight of this passage belongs: the summary's text, or the reading view's.
    var location: String { space == Annotation.summaryLocation ? Annotation.summaryLocation : "epub" }
}

extension ReaderAssets {
    static let annotationCSS = """
    mark.m-hl { color: inherit; border-radius: 2px; padding: 0; cursor: pointer; }   /* no padding: a highlight must never move the text (marks are split per text node, so padding added up and re-wrapped lines) */
    mark.m-yellow { background: rgba(250,212,77,.45); }
    mark.m-green { background: rgba(140,209,122,.45); }
    mark.m-blue { background: rgba(122,184,242,.42); }
    mark.m-pink { background: rgba(245,143,179,.42); }
    mark.m-note { border-bottom: 2px dotted rgba(200,120,40,.9); }
    mark.m-ex { background: rgba(130,110,230,.07); border-bottom: 1.5px dotted rgba(120,100,220,.6); cursor: pointer; }
    mark.m-ex-end::after { content: "✦"; margin-left: .15em; padding: 0 .1em; color: rgba(115,95,215,.85);
      font: .7em -apple-system, system-ui, sans-serif; vertical-align: .35em; line-height: 1; text-indent: 0; }
    mark.m-ex-pending::after { content: "✦…"; opacity: .6; }
    /* the paper's summary (PaperSummary.swift): real text in the page, so it can be highlighted */
    #lunta-summary { display: block; margin: 1.6em 0 2em; }
    #lunta-summary details { border: 1px solid rgba(127,127,127,.3); border-radius: 12px; padding: .2em .95em; background: rgba(127,127,127,.05); }
    #lunta-summary summary.m-sum-head { cursor: pointer; padding: .55em 0; font: 600 .85rem -apple-system, "Helvetica Neue", sans-serif; color: rgba(115,95,215,.95); }
    #lunta-summary .m-sum-sub { display: block; margin-top: .25em; font-weight: 400; opacity: .7; color: inherit; }
    #lunta-summary .m-sum-h { font: 600 .95rem -apple-system, "Helvetica Neue", sans-serif; margin: 1.1em 0 .3em; }
    #lunta-summary .m-sum-p { margin: .55em 0; line-height: 1.5; font-size: .95rem; overflow-wrap: anywhere; }
    #lunta-summary .m-sum-by { margin: 1em 0 .6em; font-size: .78rem; opacity: .6; }
    @media (prefers-color-scheme: dark) { #lunta-summary summary.m-sum-head { color: rgba(175,155,255,.95); } }
    .lunta-author { cursor: pointer; border-radius: 3px; }
    .lunta-author:hover { text-decoration: underline dotted; text-underline-offset: 3px; }
    @media (prefers-color-scheme: dark) { mark.m-ex { background: rgba(160,140,255,.08); } mark.m-ex-end::after { color: rgba(175,155,255,.9); } }
    html.m-hlmode[data-hlcolor="yellow"] ::selection { background: rgba(250,212,77,.55); }
    html.m-hlmode[data-hlcolor="green"] ::selection { background: rgba(140,209,122,.55); }
    html.m-hlmode[data-hlcolor="blue"] ::selection { background: rgba(122,184,242,.5); }
    html.m-hlmode[data-hlcolor="pink"] ::selection { background: rgba(245,143,179,.5); }
    mark.m-hl.m-flash { box-shadow: 0 0 0 4px rgba(242,180,90,.55); }
    @media (prefers-color-scheme: dark) {
      mark.m-yellow { background: rgba(250,212,77,.30); } mark.m-green { background: rgba(140,209,122,.30); }
      mark.m-blue { background: rgba(122,184,242,.30); } mark.m-pink { background: rgba(245,143,179,.30); }
    }
    """

    static let annotationJS = #"""
    (function(){
      var st = document.createElement('style'); st.textContent = `CSS`; document.documentElement.appendChild(st);
      // A book read chapter by chapter (ChapterReader.swift) shows one part of its reading view per
      // page; the part says where its text starts in the whole view's text. Offsets the app gets
      // and gives (a highlight's start) are in the whole view's text, so they are the same in the
      // whole book on the Mac and in one chapter on the iPhone. 0 for a paper.
      function base(){
        var m = document.querySelector('meta[name="lunta-text-base"]');
        return m ? (parseInt(m.getAttribute('content'), 10) || 0) : 0;
      }
      // The paper's text. The summary card (luntaShowSummary) is real text in the page, so it can
      // be selected, highlighted and read aloud, but it is not the paper's: it is left out here, so
      // every highlight, reading place and offset in the paper is exactly where it was before a
      // summary was written. The card's own text is its own space (sumNodes).
      function textNodes(){
        var out = [], w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, { acceptNode: function(n){
          var p = n.parentNode, nm = p && p.nodeName.toLowerCase();
          if (nm === 'script' || nm === 'style') return NodeFilter.FILTER_REJECT;
          if (p && p.closest && p.closest('#lunta-summary')) return NodeFilter.FILTER_REJECT;
          return NodeFilter.FILTER_ACCEPT; } });
        var n; while ((n = w.nextNode())) out.push(n);
        return out;
      }
      // The summary's own text: its prose only, not the card's heading or the line saying who wrote
      // it. A highlight made here is stored against the summary, not the paper.
      function sumNodes(){
        var body = document.querySelector('.m-sum-body');
        if (!body) return [];
        var out = [], w = document.createTreeWalker(body, NodeFilter.SHOW_TEXT, null), n;
        while ((n = w.nextNode())) out.push(n);
        return out;
      }
      // Which text a node is in: the summary's or the paper's.
      function inSummary(node){
        var el = node && (node.nodeType === 1 ? node : node.parentNode);
        return !!(el && el.closest && el.closest('.m-sum-body'));
      }
      function nodesFor(space){ return space === 'summary' ? sumNodes() : textNodes(); }
      function fullText(nodes){ var s = ''; for (var i = 0; i < nodes.length; i++) s += nodes[i].nodeValue; return s; }
      // The offsets in the page text where a new block (paragraph, heading, list item, cell, …)
      // starts. The text nodes are joined with nothing between them, so a heading's last word and the
      // next paragraph's first ("Abstract" + "Cells") read as one word: widening a passage to whole
      // words must stop at these, or a Pencil stroke from a paragraph's first word took in the
      // heading above (a user's report of strokes highlighting the wrong lines).
      var blockSel = 'p, li, dt, dd, td, th, caption, figcaption, blockquote, pre, h1, h2, h3, h4, h5, h6, div, section, article, aside, header, footer, nav, figure, table, tr, ul, ol, dl';
      function blockStarts(nodes){
        var starts = {}, pos = 0, prev = null;
        for (var i = 0; i < nodes.length; i++) {
          var el = nodes[i].parentNode, b = el && el.closest ? el.closest(blockSel) : null;
          if (i > 0 && b !== prev) starts[pos] = true;
          prev = b; pos += nodes[i].nodeValue.length;
        }
        return starts;
      }
      // [s, e) widened to whole words, within the blocks s and e are in
      function wholeWords(text, starts, s, e){
        if (s < text.length && wordChar.test(text[s])) { while (s > 0 && !starts[s] && wordChar.test(text[s - 1])) s--; }
        if (e > 0 && wordChar.test(text[e - 1])) { while (e < text.length && !starts[e] && wordChar.test(text[e])) e++; }
        return [s, e];
      }
      function offsetOf(nodes, node, off){
        var pos = 0;
        for (var i = 0; i < nodes.length; i++) { if (nodes[i] === node) return pos + off; pos += nodes[i].nodeValue.length; }
        return -1;
      }
      // a point in the page (a range's start or end) as an offset in the page text: in a text node,
      // or between elements (a selection that ends at a paragraph's or a figure's edge): the first
      // text after that point
      function pointOffset(nodes, node, off){
        if (node.nodeType === 3) return offsetOf(nodes, node, off);
        var ref = node.childNodes[off], pos = 0;
        for (var i = 0; i < nodes.length; i++) {
          var n = nodes[i];
          if (ref ? (n === ref || (ref.compareDocumentPosition(n) & 4))
                  : ((node.compareDocumentPosition(n) & 20) === 4)) return pos;   // after the node, not in it
          pos += n.nodeValue.length;
        }
        return pos;
      }
      window.luntaSelection = function(){
        var sel = window.getSelection(); if (!sel || sel.rangeCount === 0 || sel.isCollapsed) return '';
        var r = sel.getRangeAt(0);
        // a passage of the summary is measured in the summary's text, a passage of the paper in the paper's
        var space = inSummary(r.startContainer) ? 'summary' : '';
        var nodes = nodesFor(space);
        var s = pointOffset(nodes, r.startContainer, r.startOffset);
        var e = pointOffset(nodes, r.endContainer, r.endOffset);
        var text = fullText(nodes);
        if (s < 0 || e < 0) { var q0 = sel.toString(); s = text.indexOf(q0); e = s + q0.length; if (s < 0) return ''; }
        var quote = text.slice(s, e);
        if (!quote.trim()) return '';
        var out = { quote: quote, prefix: text.slice(Math.max(0, s - 40), s), suffix: text.slice(e, e + 40),
                    start: s + (space ? 0 : base()) };
        if (space) out.space = space;   // a passage of the paper looks exactly as it did before
        return JSON.stringify(out);
      };
      function unwrapAll(){
        document.querySelectorAll('mark.m-hl').forEach(function(m){
          var p = m.parentNode; while (m.firstChild) p.insertBefore(m.firstChild, m); p.removeChild(m); p.normalize();
        });
      }
      var lcache = { text: null };
      function locate(text, a){
        if (!a.quote || !a.quote.trim()) return null;   // a note without a passage: nothing to mark (and indexOf('') never ends)
        var best = -1, bestScore = -1, i = text.indexOf(a.quote), hint = (a.start || 0) - base();
        while (i >= 0) {
          var score = 0;
          if (a.prefix && text.slice(Math.max(0, i - a.prefix.length), i) === a.prefix) score += 2;
          if (a.suffix && text.slice(i + a.quote.length, i + a.quote.length + a.suffix.length) === a.suffix) score += 2;
          score -= Math.min(1, Math.abs(i - hint) / 100000);
          if (score > bestScore) { bestScore = score; best = i; }
          i = text.indexOf(a.quote, i + 1);
        }
        if (best < 0) {
          // whitespace may differ between devices: match ignoring it
          var squash = function(s){ return s.replace(/\s+/g, ' '); };
          var q = squash(a.quote).trim(); if (q.length < 4) return null;
          // the page text's squashed and dense forms are built once per text (all highlights share them)
          if (lcache.text !== text) lcache = { text: text };
          if (!lcache.flat) {
            var map = [], flat = '';
            for (var k = 0; k < text.length; k++) {
              var c = text[k];
              if (/\s/.test(c)) { if (flat.length && flat[flat.length - 1] === ' ') continue; c = ' '; }
              map.push(k); flat += c;
            }
            lcache.flat = flat; lcache.map = map;
          }
          var map = lcache.map, flat = lcache.flat;
          var j = flat.indexOf(q);
          if (j >= 0) return [map[j], map[j + q.length - 1] + 1];
          // made in the PDF view: spacing ("(Fig. 2)" vs "( Fig. 2 )"), dashes, quotes and µ differ;
          // match with all of that left out
          var foldc = function(c){
            if (c === '\u00B5') return '\u03BC';
            if (/[\u2018\u2019]/.test(c)) return "'";
            if (/[\u201C\u201D]/.test(c)) return '"';
            if (/[\u2010-\u2014\u2212]/.test(c)) return '-';
            return c.toLowerCase();
          };
          // quote marks are left out too: a PDF's ‘‘x’’ is the web's “x”
          var skip = /[\s'"\u2018\u2019\u201A\u201B\u201C\u201D\u201E\u201F\u00B4\u0060\u00AB\u00BB]/;
          var dq = ''; for (var u = 0; u < a.quote.length; u++) { if (!skip.test(a.quote[u])) dq += foldc(a.quote[u]); }
          if (dq.length < 4) return null;
          if (!lcache.dense) {
            var dm = [], dn = [];
            for (var k2 = 0; k2 < text.length; k2++) { if (!skip.test(text[k2])) { dm.push(k2); dn.push(foldc(text[k2])); } }
            lcache.dense = dn.join(''); lcache.dmap = dm;
          }
          var dmap = lcache.dmap, dense = lcache.dense;
          var d = dense.indexOf(dq);
          var whole = dq;
          if (d < 0 && dq.length > 140) { dq = dq.slice(0, 100); d = dense.indexOf(dq); }
          if (d < 0) {
            dq = whole;
            // the text changed inside the passage (e.g. a PDF that ran two columns together, now
            // rebuilt from a better source): its longest surviving start and end, close together
            var pre = -1, preLen = 0, suf = -1, sufLen = 0;
            for (var L = Math.min(dq.length - 1, 120); L >= 30; L -= 5) { var x = dense.indexOf(dq.slice(0, L)); if (x >= 0) { pre = x; preLen = L; break; } }
            if (pre < 0) return null;
            for (var L2 = Math.min(dq.length - 1, 120); L2 >= 30; L2 -= 5) { var y = dense.indexOf(dq.slice(dq.length - L2), pre + preLen); if (y >= 0) { suf = y; sufLen = L2; break; } }
            if (suf < 0 || suf + sufLen - pre > dq.length * 2) return null;
            return [dmap[pre], dmap[suf + sufLen - 1] + 1];
          }
          return [dmap[d], dmap[d + dq.length - 1] + 1];
        }
        return [best, best + a.quote.length];
      }
      function wrap(nodes, s, e, a){
        var pos = 0, first = null;
        for (var i = 0; i < nodes.length; i++) {
          var n = nodes[i], len = n.nodeValue.length, ns = pos, ne = pos + len; pos = ne;
          if (ne <= s || ns >= e) continue;
          var from = Math.max(0, s - ns), to = Math.min(len, e - ns);
          if (!n.nodeValue.slice(from, to).trim()) continue;
          var target = n;
          if (from > 0) target = target.splitText(from);
          if (to - from < target.nodeValue.length) target.splitText(to - from);
          var m = document.createElement('mark');
          m.className = a.ex ? 'm-hl m-ex' : 'm-hl m-' + (a.color || 'yellow') + (a.note ? ' m-note' : '');
          m.setAttribute('data-ann', a.id);
          if (a.note && !a.ex) m.title = a.note;
          target.parentNode.insertBefore(m, target); m.appendChild(target);
          if (!first) first = m;
        }
        return first;
      }
      // Draws one text's highlights (the paper's, or the summary's) and returns the ids it couldn't place.
      function drawInto(list, space){
        var missing = [], found = [];
        // marks add no text, so every highlight is found in the same page text (built once) …
        var text = fullText(nodesFor(space));
        for (var i = 0; i < list.length; i++) {
          var at = locate(text, list[i]);
          if (at) found.push([at[0], at[1], list[i]]); else missing.push(list[i].id);
        }
        // … then drawn last first (splitting text nodes keeps the earlier offsets valid)
        found.sort(function(x, y){ return y[0] - x[0]; });
        for (var j = 0; j < found.length; j++) {
          if (!wrap(nodesFor(space), found[j][0], found[j][1], found[j][2])) missing.push(found[j][2].id);
        }
        // explanations: a tag after the passage ("✦ Explained", drawn by the stylesheet, so not page text),
        // tapped to read it
        for (var k = 0; k < found.length; k++) if (found[k][2].ex) explainTag(found[k][2].id, false);
        return missing;
      }
      window.luntaApplyAnnotations = function(json){
        unwrapAll();
        var list = JSON.parse(json), paper = [], sum = [];
        for (var i = 0; i < list.length; i++) (list[i].space === 'summary' ? sum : paper).push(list[i]);
        var missing = drawInto(paper, '');
        if (sum.length) missing = missing.concat(drawInto(sum, 'summary'));
        return JSON.stringify(missing);
      };
      // Equations (Explain): a selection inside one equation grows to the whole of it (a long press
      // or a right-click picks one symbol, and dragging over a formula is fiddly), and its LaTeX is
      // given to the model (luntaEquationTeX), from the MathML's alttext or TeX annotation.
      function equationOf(n){
        var e = n && (n.nodeType === 1 ? n : n.parentElement);
        if (!e || !e.closest) return null;
        return e.closest('div.equation') || e.closest('math');
      }
      function selectAll(eq){
        var r = document.createRange(); r.selectNodeContents(eq);
        var s = window.getSelection(); s.removeAllRanges(); s.addRange(r);
      }
      document.addEventListener('contextmenu', function(ev){
        var eq = equationOf(ev.target); if (!eq || !eq.textContent.trim()) return;
        var s = window.getSelection();
        if (s && !s.isCollapsed && s.containsNode(eq, true)) return;   // a selection already over it: kept
        selectAll(eq);
      }, true);
      var eqTimer = null;
      document.addEventListener('selectionchange', function(){
        clearTimeout(eqTimer);
        eqTimer = setTimeout(function(){
          var s = window.getSelection(); if (!s || s.isCollapsed || s.rangeCount === 0) return;
          var a = equationOf(s.anchorNode), f = equationOf(s.focusNode);
          if (!a || a !== f || !a.textContent.trim()) return;
          var r = s.getRangeAt(0), all = document.createRange(); all.selectNodeContents(a);
          if (r.compareBoundaryPoints(Range.START_TO_START, all) <= 0 && r.compareBoundaryPoints(Range.END_TO_END, all) >= 0) return;
          selectAll(a);
        }, 250);
      });
      window.luntaEquationTeX = function(){
        var s = window.getSelection(), out = [];
        var maths = document.querySelectorAll('math');
        for (var i = 0; i < maths.length; i++) {
          var m = maths[i];
          if (!s || s.rangeCount === 0 || !s.containsNode(m, true)) continue;
          var t = m.getAttribute('alttext') || '';
          if (!t) { var an = m.querySelector('annotation[encoding*="tex" i], annotation[encoding*="TeX"]'); if (an) t = an.textContent; }
          if (t.trim()) out.push(t.trim());
          if (out.length >= 4) break;
        }
        return out.join('\n');
      };
      function explainTag(id, pending){
        var ms = document.querySelectorAll('mark[data-ann="' + id + '"]'); if (!ms.length) return;
        var last = ms[ms.length - 1];
        last.classList.add('m-ex-end'); if (pending) last.classList.add('m-ex-pending');
      }
      // the explanation being written: the passage marked, its tag saying so (gone at the next redraw)
      window.luntaExplaining = function(start, length, who){
        var s0 = start - base(); if (s0 < 0) return false;
        var id = '__explaining';
        if (!wrap(textNodes(), s0, s0 + length, { id: id, ex: true })) return false;
        explainTag(id, true);
        return true;
      };
      // the title page's author names: each one tappable (the app offers their papers, on OpenAlex too).
      // Spans around the names leave the page's text as it was, so highlights keep their places.
      function authorNames(){
        // (only where the app answers the tap: the Mac, iPhone and iPad)
        var h = window.webkit && window.webkit.messageHandlers; if (!h || !h.ann) return;
        document.querySelectorAll('p.authors').forEach(function(p){
          if (p.getAttribute('data-lunta-authors') || p.children.length) return;
          p.setAttribute('data-lunta-authors', '1');
          var parts = p.textContent.split(', ');
          p.textContent = '';
          parts.forEach(function(n, i){
            if (i) p.appendChild(document.createTextNode(', '));
            var s = document.createElement('span');
            s.className = 'lunta-author'; s.setAttribute('role', 'button'); s.textContent = n;
            p.appendChild(s);
          });
        });
      }
      authorNames();
      document.addEventListener('DOMContentLoaded', authorNames);
      document.addEventListener('click', function(ev){
        if (ext || document.body.classList.contains('listening')) return;
        var a = ev.target.closest && ev.target.closest('.lunta-author'); if (!a) return;
        var sel = window.getSelection(); if (sel && !sel.isCollapsed) return;
        // a name drawn on the title page from the library's details (TitlePage.swift) has its words in data-t
        try { window.webkit.messageHandlers.ann.postMessage('__au__:' + (a.getAttribute('data-t') || a.textContent).trim()); } catch (x) {}
        ev.preventDefault(); ev.stopPropagation();
      }, true);
      window.luntaShowAnnotation = function(id){
        var m = document.querySelector('mark[data-ann="' + id + '"]'); if (!m) return false;
        if (window.luntaMarkJump) window.luntaMarkJump();
        m.scrollIntoView({ behavior: window.__luntaReduceMotion ? 'instant' : 'smooth', block: 'center' });
        document.querySelectorAll('mark[data-ann="' + id + '"]').forEach(function(x){
          x.classList.add('m-flash'); setTimeout(function(){ x.classList.remove('m-flash'); }, 1800); });
        return true;
      };
      document.addEventListener('click', function(ev){
        if (ext || document.body.classList.contains('listening')) return;   // extending: the tap ends the passage (below)
        var sel = window.getSelection(); if (sel && !sel.isCollapsed) return;
        var m = ev.target.closest && ev.target.closest('mark.m-hl'); if (!m) return;
        // a citation, a footnote or a link inside the highlight is tapped for itself (its card opens),
        // not for the highlight's menu
        if (ev.target.closest('a[href], .m-cite-mark')) return;
        if (m.classList.contains('m-ex')) {
          // the app shows it, in a sheet
          try { window.webkit.messageHandlers.ann.postMessage('__ex__:' + m.getAttribute('data-ann')); } catch (x) {}
          ev.preventDefault(); ev.stopPropagation(); return;
        }
        try { window.webkit.messageHandlers.ann.postMessage(m.getAttribute('data-ann')); } catch (x) {}
        ev.preventDefault(); ev.stopPropagation();
      }, true);
      // a right-click: which highlight it is on (the Mac's menu offers Change Color for it), sent
      // before the menu opens; an empty id when it is on none
      document.addEventListener('contextmenu', function(ev){
        var m = ev.target.closest && ev.target.closest('mark.m-hl[data-ann]');
        var id = m && !m.classList.contains('m-ex') ? m.getAttribute('data-ann') : '';
        try { window.webkit.messageHandlers.ann.postMessage('__ctx__:' + (id || '')); } catch (x) {}
      }, true);
      // highlight mode: a finished selection is highlighted at once (the app decides the colour).
      // Mac: when the mouse is released. iPhone: when the selection has stopped changing for a
      // moment (handles can be dragged, so there is no "done" event).
      window.luntaHLMode = false;
      var hlTimer = null;
      function hlFire(){
        if (!window.luntaHLMode || document.body.classList.contains('listening')) return;
        // a selection handle still being dragged (the app says so in pages, PageTurn.swift): not finished yet
        if (window.luntaDragging) { clearTimeout(hlTimer); hlTimer = setTimeout(hlFire, 300); return; }
        var s = window.getSelection(); if (!s || s.isCollapsed || s.toString().trim().length < 2) return;
        var j = window.luntaSelection(); if (!j) return;
        // coloured here and now; the app saves it and redraws (which replaces this mark with the real one)
        try {
          var o = JSON.parse(j);
          var s0 = o.start - (o.space ? 0 : base());
          if (s0 >= 0) wrap(nodesFor(o.space || ''), s0, s0 + o.quote.length, { id: '__pending', color: window.luntaHLColor || 'yellow' });
        } catch (x) {}
        s.removeAllRanges();
        try { window.webkit.messageHandlers.ann.postMessage('__hl__:' + j); } catch (x) {}
      }
      // Apple Pencil (iPad). A stroke along the text highlights from the word under its start to
      // the word under its end; points are in the viewport (page pixels). The result is what
      // luntaSelection gives for a selection of that text.
      function selectionJSON(text, s, e){
        while (s < e && /\s/.test(text[s])) s++;
        while (e > s && /\s/.test(text[e - 1])) e--;
        if (e <= s) return '';
        return JSON.stringify({ quote: text.slice(s, e), prefix: text.slice(Math.max(0, s - 40), s), suffix: text.slice(e, e + 40), start: s + base() });
      }
      // the page text from s to e (offsets in this page's text) as a selection of it: the figure viewer's
      // caption (FigureViewer.swift) gives the passage selected there so
      window.luntaPassage = function(s, e){ return selectionJSON(fullText(textNodes()), s, e); };
      // The text offset under a point of the Pencil, or -1 when the point isn't on text. WebKit gives
      // the nearest caret wherever the point is: in the gap between paragraphs, in a margin or on a
      // figure that is a caret between elements or one lines away, and a stroke's end there took in
      // text the Pencil never touched. So the caret must be in text, and a character beside it on the
      // line under the point.
      function caretOffset(nodes, x, y){
        var r = document.caretRangeFromPoint && document.caretRangeFromPoint(x, y);
        if (!r || !r.startContainer || r.startContainer.nodeType !== 3) return -1;
        if (!onGlyph(r.startContainer, r.startOffset, x, y)) return -1;
        return offsetOf(nodes, r.startContainer, r.startOffset);
      }
      function onGlyph(n, off, x, y){
        if (!document.createRange) return true;   // (no layout to look at)
        var t = n.nodeValue, cands = [off, off - 1, off + 1, off - 2], el = n.parentNode;
        for (var k = 0; k < cands.length; k++) {
          var i = cands[k];
          if (i < 0 || i >= t.length || /\s/.test(t[i])) continue;
          var g = document.createRange(); g.setStart(n, i); g.setEnd(n, i + 1);
          var rs = g.getClientRects(), b = rs && rs[0];
          if (!b || !b.height) continue;
          // its line (a stroke runs between the lines' glyphs as often as over them)
          var tol = Math.max(6, b.height * 0.6);
          if (y < b.top - tol || y > b.bottom + tol) continue;
          // and its block, give or take a little: a stroke may run on past a line's last word
          var blk = el && el.closest ? el.closest(blockSel) : null;
          var box = blk && blk.getBoundingClientRect ? blk.getBoundingClientRect() : b, hx = Math.max(24, b.height * 1.5);
          return x >= box.left - hx && x <= box.right + hx;
        }
        return false;
      }
      // The Pencil's layout when a stroke begins: the page loaded, where it is scrolled or turned to,
      // and its size. A stroke resolved after the page moved (a fling still running, Split View
      // resized, another chapter loaded) would be read against text that was never under it.
      var layoutLoad = Math.random().toString(36).slice(2);
      window.luntaLayoutToken = function(){
        return [layoutLoad, window.scrollX, window.scrollY, window.innerWidth, window.innerHeight].join(' ');
      };
      function sameLayout(token){
        if (!token) return true;
        var o = String(token).split(' ');
        return o[0] === layoutLoad && Math.abs(o[1] - window.scrollX) < 2 && Math.abs(o[2] - window.scrollY) < 2 &&
               Math.abs(o[3] - window.innerWidth) < 1 && Math.abs(o[4] - window.innerHeight) < 1;
      }
      var wordChar = /[\p{L}\p{N}\p{M}_'’\-]/u;
      // From the word under the stroke's start to the word under its end. `via`: the stroke's points
      // between them ([x, y, x, y, …]); an end that isn't on text (begun in the margin, lifted beside a
      // figure) is the first or last of them that is. `carry`: the passage the stroke covered on the
      // pages before (luntaPencilTurn), [start, end]: the span reaches over it too.
      function strokeSpan(nodes, text, x1, y1, x2, y2, via, carry){
        var pts = [x1, y1].concat(via || [], [x2, y2]), n = pts.length / 2, a = -1, b = -1, i, j;
        for (i = 0; i < n && a < 0; i++) a = caretOffset(nodes, pts[2 * i], pts[2 * i + 1]);
        for (j = n - 1; j >= i - 1 && b < 0; j--) b = caretOffset(nodes, pts[2 * j], pts[2 * j + 1]);
        var c = carry && carry.length === 2 && carry[1] > carry[0] ? carry : null;
        if (a < 0 || b < 0) return c ? [c[0], c[1]] : null;
        var s = Math.min(a, b), e = Math.max(a, b);
        if (c) { s = Math.min(s, c[0]); e = Math.max(e, c[1]); }
        // whole words at both ends (not into the block before or after)
        return wholeWords(text, blockStarts(nodes), s, e);
      }
      // The Pencil rested at the screen's edge in pages: the page turns (if there is one that way)
      // and the stroke carries on there. Returns the passage covered so far, [start, end] as JSON,
      // for the rest of the stroke to carry (or '' when no page turned).
      window.luntaPencilTurn = function(dir, x1, y1, x2, y2, via, carry){
        var info = window.luntaPageInfo && window.luntaPageInfo();
        if (!info || !dir || info.page + dir < 0 || info.page + dir > info.pages - 1) return '';
        var nodes = textNodes(), text = fullText(nodes), w = strokeSpan(nodes, text, x1, y1, x2, y2, via, carry);
        if (!w || w[1] <= w[0]) return '';
        window.luntaGoToPage(info.page + dir, true, true);
        return JSON.stringify(w);
      };
      window.luntaSelectionBetween = function(x1, y1, x2, y2, via, carry){
        var nodes = textNodes(), text = fullText(nodes), w = strokeSpan(nodes, text, x1, y1, x2, y2, via, carry);
        return w ? selectionJSON(text, w[0], w[1]) : '';
      };
      // The words a Pencil stroke covers so far, coloured as it is drawn (the page's text untouched:
      // a custom highlight, not marks), so the highlight grows under the Pencil instead of appearing
      // only once it is lifted. Called with no points, it clears; luntaPencilHighlight clears it as
      // it draws the stroke's real highlight, so nothing blinks between the two.
      var pencilPreviewColor = null;
      // the page's custom highlights (window.C·S·S.highlights: the letters together are this script's
      // placeholder for its style sheet, filled in by Swift)
      function customHighlights(){ var c = window['css'.toUpperCase()]; return c && c.highlights && window.Highlight ? c.highlights : null; }
      window.luntaPencilPreview = function(x1, y1, x2, y2, color, via, carry){
        var hl = customHighlights(); if (!hl) return '';
        hl.delete('lunta-pencil');
        if (x1 == null || document.body.classList.contains('listening')) return '';
        var nodes = textNodes(), text = fullText(nodes), w = strokeSpan(nodes, text, x1, y1, x2, y2, via, carry);
        if (!w || w[1] <= w[0]) return '';
        var r = document.createRange(), pos = 0, started = false;
        for (var i = 0; i < nodes.length; i++) {
          var len = nodes[i].nodeValue.length;
          if (!started && w[0] < pos + len) { r.setStart(nodes[i], w[0] - pos); started = true; }
          if (started && w[1] <= pos + len) { r.setEnd(nodes[i], w[1] - pos); break; }
          pos += len;
        }
        if (!started) return '';
        var c = /^(yellow|green|blue|pink)$/.test(color) ? color : 'yellow';
        if (c !== pencilPreviewColor) {
          var st = document.getElementById('lunta-pencil-style');
          if (!st) { st = document.createElement('style'); st.id = 'lunta-pencil-style'; (document.head || document.body).appendChild(st); }
          var bg = { yellow: 'rgba(250,212,77,.45)', green: 'rgba(140,209,122,.45)', blue: 'rgba(122,184,242,.42)', pink: 'rgba(245,143,179,.42)' }[c];
          st.textContent = '::highlight(lunta-pencil) { background-color: ' + bg + '; }';
          pencilPreviewColor = c;
        }
        hl.set('lunta-pencil', new window.Highlight(r));
        return 'ok';
      };
      // the stroke's passage coloured at once (as in highlight mode); the app saves it and redraws.
      // `token`: luntaLayoutToken() as the stroke began (nothing is marked if the page has moved since)
      window.luntaPencilHighlight = function(x1, y1, x2, y2, color, via, token, carry){
        var hl = customHighlights(); if (hl) hl.delete('lunta-pencil');
        if (document.body.classList.contains('listening') || !sameLayout(token)) return '';
        var j = window.luntaSelectionBetween(x1, y1, x2, y2, via, carry); if (!j) return '';
        try { var o = JSON.parse(j), s0 = o.start - base(); wrap(textNodes(), s0, s0 + o.quote.length, { id: '__pending', color: color || 'yellow' }); } catch (x) {}
        return j;
      };
      // The Pencil as an eraser: the highlights under a stroke's points ([x, y, x, y, …]), as a JSON
      // list of their ids (an explanation is the assistant's, not a highlight: it isn't rubbed out)
      window.luntaHighlightsUnder = function(pts, token){
        if (!sameLayout(token)) return '[]';
        var ids = [];
        for (var i = 0; i + 1 < pts.length; i += 2) {
          var el = document.elementFromPoint(pts[i], pts[i + 1]);
          var m = el && el.closest ? el.closest('mark.m-hl[data-ann]') : null;
          var id = m && m.getAttribute('data-ann');
          if (id && id !== '__pending' && !/\bm-ex\b/.test(m.className) && ids.indexOf(id) < 0) ids.push(id);
        }
        return JSON.stringify(ids);
      };
      // A new highlight from s to e: the highlights already drawn that it overlaps or touches, and
      // the passage covering all of them (so they become one highlight instead of one replacing
      // or stacking on another). {ids: [...], quote, prefix, suffix, start}
      // (`exclude`: the highlight being extended, which takes the new passage as it is, so it can also shrink)
      window.luntaMergeRange = function(s, e, exclude){
        s -= base(); e -= base();
        var nodes = textNodes(), text = fullText(nodes), spans = {};
        document.querySelectorAll('mark.m-hl[data-ann]').forEach(function(m){
          var id = m.getAttribute('data-ann'); if (!id || id === '__pending' || id === exclude) return;
          var t = m.firstChild; if (!t || t.nodeType !== 3) return;
          var a = offsetOf(nodes, t, 0); if (a < 0) return;
          var b = a + t.nodeValue.length, sp = spans[id];
          spans[id] = sp ? [Math.min(sp[0], a), Math.max(sp[1], b)] : [a, b];
        });
        var us = s, ue = e, ids = [], grew = true;
        while (grew) {
          grew = false;
          for (var id in spans) {
            if (ids.indexOf(id) >= 0) continue;
            var sp = spans[id];
            // overlapping, or touching (only whitespace between)
            var gapOK = (sp[1] >= us && sp[0] <= ue) ||
                        (sp[1] < us && !text.slice(sp[1], us).trim()) || (sp[0] > ue && !text.slice(ue, sp[0]).trim());
            if (gapOK) { ids.push(id); us = Math.min(us, sp[0]); ue = Math.max(ue, sp[1]); grew = true; }
          }
        }
        var j = selectionJSON(text, us, ue); if (!j) return '';
        var o = JSON.parse(j); o.ids = ids;
        return JSON.stringify(o);
      };
      // a note on the paragraph at a point: anchored to its first sentence (or ~120 characters)
      window.luntaParagraphAt = function(x, y){
        var el = document.elementFromPoint(x, y);
        var block = el && el.closest && el.closest('p, li, blockquote, figcaption, dd, td, h1, h2, h3, h4, h5, h6');
        if (!block) return '';
        var nodes = textNodes(), text = fullText(nodes), s = -1, e = -1, pos = 0;
        for (var i = 0; i < nodes.length; i++) {
          var len = nodes[i].nodeValue.length;
          if (block.contains(nodes[i])) { if (s < 0) s = pos; e = pos + len; }
          pos += len;
        }
        if (s < 0) return '';
        var para = text.slice(s, e), lead = para.length - para.replace(/^\s+/, '').length;
        s += lead; para = para.slice(lead);
        var m = para.match(/^[\s\S]{20,}?[.!?](?=\s|$)/), q;
        if (m && m[0].length <= 160) q = m[0];
        else { q = para.slice(0, 120); if (para.length > 120) { var cut = q.lastIndexOf(' '); if (cut > 60) q = q.slice(0, cut); } }
        return selectionJSON(text, s, s + q.length);
      };

      // Extend… (a highlight's editor) and Highlight to… (the selection menu): the passage — a
      // highlight, or the selection — runs on to the word tapped next, on this page or another
      // one (turned meanwhile: a swipe in pages, scrolling otherwise), so a passage that runs over
      // the page's end becomes one highlight. Tapping before its start moves the start instead;
      // inside it, the end comes back to that word. The app shows the hint, and saves what the
      // page sends ('__extend__:' + the passage, as luntaSelection gives it, with the highlight's id).
      var ext = null;
      // where a highlight is in the page text (all its marks: it may run over paragraphs)
      function annSpan(nodes, id){
        var pos = 0, s = -1, e = -1;
        for (var i = 0; i < nodes.length; i++) {
          var len = nodes[i].nodeValue.length;
          for (var p = nodes[i].parentNode; p && p.nodeType === 1; p = p.parentNode) {
            if (p.getAttribute('data-ann') === id) { if (s < 0) s = pos; e = pos + len; break; }
          }
          pos += len;
        }
        return s < 0 ? null : [s, e];
      }
      window.luntaExtendStart = function(id, color){
        var nodes = textNodes(), span = null;
        if (id) span = annSpan(nodes, id);
        else {
          var j = window.luntaSelection();
          if (j) { var o = JSON.parse(j), s0 = o.start - base(); if (s0 >= 0) span = [s0, s0 + o.quote.length]; }
        }
        if (!span) return false;
        ext = { id: id || '', s: span[0], e: span[1] };
        if (!id) {
          // the selection goes (its menu would cover the page); its passage stays coloured meanwhile
          var sl = window.getSelection(); if (sl) sl.removeAllRanges();
          wrap(nodes, span[0], span[1], { id: '__pending', color: color || 'yellow' });
        }
        document.documentElement.classList.add('m-extending');
        return true;
      };
      window.luntaExtending = function(){ return !!ext; };
      window.luntaExtendCancel = function(){ ext = null; document.documentElement.classList.remove('m-extending'); };
      // the passage when the text at offset `a` is tapped (whole words)
      window.luntaExtendToOffset = function(a){
        if (!ext || a < 0) return '';
        var nodes = textNodes(), text = fullText(nodes), starts = blockStarts(nodes), s = ext.s, e = ext.e;
        if (a >= ext.s) { e = a; while (e < text.length && !starts[e] && wordChar.test(text[e])) e++; }
        else { s = a; while (s > 0 && !starts[s] && wordChar.test(text[s - 1])) s--; }
        var j = selectionJSON(text, s, e); if (!j) return '';
        var o = JSON.parse(j); o.id = ext.id;
        return JSON.stringify(o);
      };
      // (a finger's tap: near the word is near enough, and one between blocks is the text after it)
      window.luntaExtendTo = function(x, y){
        if (!ext) return '';
        var r = document.caretRangeFromPoint && document.caretRangeFromPoint(x, y), nodes = textNodes();
        return window.luntaExtendToOffset(r ? pointOffset(nodes, r.startContainer, r.startOffset) : -1);
      };
      // a selection handle dragged (the app says so in pages): a drag that became a pending
      // Highlight to… at the page's edge ends when the finger lifts, which is no tap on the end word
      var dragEndAt = 0;
      window.luntaSetDragging = function(on){ if (window.luntaDragging && !on) dragEndAt = Date.now(); window.luntaDragging = on; };
      // the tap (before links, citations, figures, page turns and the bars take it)
      window.addEventListener('click', function(ev){
        if (!ext) return;
        ev.preventDefault(); ev.stopImmediatePropagation();
        if (window.luntaDragging || Date.now() - dragEndAt < 400) return;
        var j = window.luntaExtendTo(ev.clientX, ev.clientY); if (!j) return;
        window.luntaExtendCancel();
        try { window.webkit.messageHandlers.ann.postMessage('__extend__:' + j); } catch (x) {}
      }, true);
      if ('ontouchstart' in window) {
        document.addEventListener('selectionchange', function(){
          if (!window.luntaHLMode) return;
          clearTimeout(hlTimer); hlTimer = setTimeout(hlFire, 500);
        });
      } else {
        document.addEventListener('mouseup', function(){ if (window.luntaHLMode) setTimeout(hlFire, 0); });
      }
      // The paper's own summary, written by a language model (PaperSummary.swift): a folded card
      // at the top of the reading view. Its words are real text in the page, so they can be
      // selected, highlighted and read; they are not the paper's text, though (textNodes leaves the
      // card out), so every highlight and reading place in the paper stays where it was. Mentions
      // of a figure, a table or a section in it become links into the paper, with Back to return
      // (FigureViewer.swift, CrossReferences.swift, JumpBack.swift). '' takes the card away.
      window.luntaShowSummary = function(json){
        var host = document.getElementById('lunta-summary');
        if (!json) { if (host) host.remove(); return false; }
        var a;
        try { a = JSON.parse(json); } catch (x) { return false; }
        if (!host) {
          host = document.createElement('aside');
          host.id = 'lunta-summary';
          host.setAttribute('role', 'complementary');
          var body = document.body;
          var title = body.querySelector('.titlepage, h1');
          var after = title && title.closest('section, div, header');
          if (after && after.parentNode === body) after.parentNode.insertBefore(host, after.nextSibling);
          else if (title && title.parentNode === body) title.parentNode.insertBefore(host, title.nextSibling);
          else body.insertBefore(host, body.firstChild);
        }
        var open = false;
        var old = host.querySelector('details');
        if (old) open = old.open;
        var esc = function(t){ var d = document.createElement('div'); d.textContent = t == null ? '' : String(t); return d.innerHTML; };
        // the model writes "## Heading" and blank-line paragraphs
        var blocks = String(a.text || '').split(/\n\s*\n/).map(function(p){
          p = p.trim(); if (!p) return '';
          var h = p.match(/^#{2,3}\s+(.*)$/);
          return h ? '<h3 class="m-sum-h">' + esc(h[1]) + '</h3>' : '<p class="m-sum-p">' + esc(p) + '</p>';
        }).join('');
        var head = 'Summary written by ' + esc(a.who || 'a language model');
        var sub = esc(a.when || '') + (a.focus ? ' · ' + esc(a.focus) : '');
        host.innerHTML =
          '<details class="m-sum"' + (open ? ' open' : '') + '><summary class="m-sum-head">' + head +
          '<span class="m-sum-sub">' + sub + '</span></summary>' +
          '<div class="m-sum-body">' + blocks + '</div>' +
          '<p class="m-sum-by">Written by ' + esc(a.who || 'a language model') + ', a language model, from this paper. It can be wrong: check it against the paper.</p>' +
          '</details>';
        // "Figure 7", "Table 2", "section 3" in the summary: links to the paper's own
        var sb = host.querySelector('.m-sum-body');
        try { if (sb && window.luntaFigures && luntaFigures.link) luntaFigures.link(sb); } catch (x) {}
        try { if (sb && window.luntaXrefs && luntaXrefs.link) luntaXrefs.link(sb); } catch (x) {}
        return true;
      };
      try { window.webkit.messageHandlers.ann.postMessage('__ready__'); } catch (x) {}
    })();
    """#.replacingOccurrences(of: "CSS", with: annotationCSS.replacingOccurrences(of: "`", with: ""))
}

/// Receives "ann" messages (a tapped highlight's id) from the page.
final class AnnotationMessageHandler: NSObject, WKScriptMessageHandler {
    weak var controller: ReaderController?
    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        guard m.fromReaderPage else { return }   // never a frame inside the paper
        guard let id = m.body as? String else { return }
        if id.hasPrefix("__ctx__:") {
            // at once (not in the Task below): the menu opens right after this, and reads it
            let ann = String(id.dropFirst(8))
            MainActor.assumeIsolated { self.controller?.contextAnnotation = ann.isEmpty ? nil : ann }
            return
        }
        Task { @MainActor in
            if id == "__ready__" { self.controller?.onPageReady?() }
            else if id.hasPrefix("__hl__:"), let d = id.dropFirst(7).data(using: .utf8) {
                // highlight mode: the page already coloured the passage; this is what to save
                self.controller?.onSelectionDone?(try? JSONDecoder().decode(PageSelection.self, from: d))
            }
            else if id.hasPrefix("__au__:") {
                // an author's name on the title page tapped (AuthorSheet.swift)
                self.controller?.shownAuthor = AuthorQuery(name: String(id.dropFirst(7)))
            }
            else if id.hasPrefix("__ex__:") {
                // an explained passage tapped (Explain.swift)
                self.controller?.showExplanation(String(id.dropFirst(7)))
            }
            else if id.hasPrefix("__extendstart__:") {
                // a selection dragged over the page's edge became a pending Highlight to… (PageTurn.swift)
                self.controller?.onExtendBegan?(HighlightColor(rawValue: String(id.dropFirst(16))) ?? .yellow)
            }
            else if id.hasPrefix("__extend__:"), let d = id.dropFirst(11).data(using: .utf8),
                    let sel = try? JSONDecoder().decode(PageSelection.self, from: d) {
                // Extend… / Highlight to…: the word that was tapped ends the passage
                self.controller?.onExtendDone?(sel)
            }
            else { self.controller?.onAnnotation?(id) }
        }
    }
}

extension ReaderController {
    /// The highlights already in the page that a new one over `sel` overlaps or touches, and the
    /// passage covering them all (nil: none, or the page couldn't tell).
    /// `excluding`: a highlight being extended (it isn't merged in, so it can also get shorter).
    func mergeRange(_ sel: PageSelection, excluding: String? = nil) async -> (ids: [String], passage: PageSelection)? {
        let end = sel.start + sel.quote.utf16.count
        let skip = (excluding ?? "").filter { $0.isLetter || $0.isNumber || $0 == "-" }
        guard sel.start >= 0,
              let json = try? await webView?.evaluateJavaScript("window.luntaMergeRange ? luntaMergeRange(\(sel.start), \(end), '\(skip)') : ''") as? String,
              let data = json.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let ids = obj["ids"] as? [String], !ids.isEmpty,
              let passage = try? JSONDecoder().decode(PageSelection.self, from: data) else { return nil }
        return (ids, passage)
    }

    func pageSelection() async -> PageSelection? {
        guard let json = try? await webView?.evaluateJavaScript("luntaSelection()") as? String,
              let data = json.data(using: .utf8) else { return nil }
        return try? JSONDecoder().decode(PageSelection.self, from: data)
    }

    /// Draws the paper's highlights into the page (replacing what's there): those made here and
    /// those made in the PDF, found by their text (a PDF highlight's position is a PDF offset,
    /// so it gives no hint here).
    func showAnnotations(_ all: [Annotation]) {
        // the title page with the library's details as they are now (TitlePage.swift): drawn, not
        // written, so nothing below moves
        showTitlePage()
        // regions marked on figures aren't in the text: their figures' cards show them (FigureMarks.swift)
        showFigureMarkBadges(all)
        // the paper's own summary sits at the top of the reading view, in a shadow root of its own
        showPaperSummary(all)
        // a book read chapter by chapter: the highlights in the part shown; those found in no part
        // are missing (ChapterReader.split)
        // highlights made in the summary card belong to the card, not to the paper's text: they are
        // not placed in a chapter (the card is on the first part, with the summary itself)
        let inSummary = all.filter { $0.isInSummary }
        var list = all.filter { !$0.isFigureMark && !$0.isInSummary }, unplaced = Set<String>()
        if let ch = chapters { (list, unplaced) = ch.split(all.filter { !$0.isInSummary }) }
        if chapters == nil || part == 0 { list += inSummary }
        // a note on the whole paper (no passage quoted, e.g. one an agent added) has nothing to find in the text:
        // it's not "missing"
        let paperNotes = Set(all.filter(\.isPaperNote).map(\.id))
        list.removeAll { paperNotes.contains($0.id) }
        unplaced.subtract(paperNotes)
        let items: [[String: Any]] = list.map { a in
            ["id": a.id, "quote": a.quote, "prefix": a.prefix, "suffix": a.suffix, "color": a.color, "note": a.note,
             "start": a.location == "epub" || a.isInSummary ? Int(a.position) ?? 0 : 0,
             // a highlight made in the summary card is found in the summary's own text
             "space": a.isInSummary ? Annotation.summaryLocation : "",
             "ex": a.isExplanation]
        }
        guard let data = try? JSONSerialization.data(withJSONObject: items), let json = String(data: data, encoding: .utf8) else { return }
        let arg = json.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "'", with: "\\'")
            .replacingOccurrences(of: "\n", with: "\\n").replacingOccurrences(of: "\u{2028}", with: "\\u2028").replacingOccurrences(of: "\u{2029}", with: "\\u2029")
        // the page answers with the ids it couldn't place in this text
        webView?.evaluateJavaScript("luntaApplyAnnotations('\(arg)')") { [weak self] result, _ in
            guard let self else { return }
            var missing = unplaced
            if let s = result as? String, let d = s.data(using: .utf8), let ids = try? JSONDecoder().decode([String].self, from: d) {
                missing.formUnion(ids)
            }
            missing.subtract(paperNotes)
            if missing != self.missingAnnotations { self.missingAnnotations = missing }
            self.annotationsShown += 1
        }
    }

    /// Tells the citation card which papers are in the library (DOIs, "arxiv:<id>"), so it says
    /// "In library" rather than "Add to Lunta" for those.
    func setLibraryIDs(_ ids: [String]) {
        guard let data = try? JSONSerialization.data(withJSONObject: ids), let json = String(data: data, encoding: .utf8) else { return }
        webView?.evaluateJavaScript("window.luntaSetLibrary && luntaSetLibrary(\(json))")
    }

    func showAnnotation(_ id: String) {
        // the paper's own summary: read in its sheet (its card in the page is folded)
        if let a = model?.annotations(paperID).first(where: { $0.id == id && $0.isPaperSummary }) {
            shownSummary = a
            return
        }
        // a region marked on a figure: the figure viewer, at the mark
        if let model, model.annotations(paperID).contains(where: { $0.id == id && $0.isFigureMark }) {
            showFigureMark(id)
            return
        }
        // a book read chapter by chapter: in its part (opened first)
        if let ch = chapters, let k = ch.part(ofAnnotation: id), k != ch.current {
            ch.go(k, then: .annotation(id))
            return
        }
        let safe = id.filter { $0.isLetter || $0.isNumber || $0 == "-" }
        webView?.evaluateJavaScript("luntaShowAnnotation('\(safe)')")
    }

    /// Highlight mode on or off in the page (call again after the page reloads).
    func setHighlightMode(_ on: Bool, color: HighlightColor = .yellow) {
        webView?.evaluateJavaScript("""
            window.luntaHLMode = \(on); window.luntaHLColor = '\(color.rawValue)';
            document.documentElement.classList.toggle('m-hlmode', \(on));
            document.documentElement.setAttribute('data-hlcolor', '\(color.rawValue)');
            """)
    }

    func clearSelection() {
        webView?.evaluateJavaScript("window.getSelection().removeAllRanges()")
    }

    /// Extend… (a highlight, `id`) or Highlight to… (the selection, `id` nil): the next tap in the
    /// page ends the passage, and `onExtendDone` gets it. False: there was nothing to extend.
    func startExtend(id: String?, color: HighlightColor = .yellow) async -> Bool {
        let safe = (id ?? "").filter { $0.isLetter || $0.isNumber || $0 == "-" }
        let ok = try? await webView?.evaluateJavaScript("window.luntaExtendStart ? luntaExtendStart('\(safe)', '\(color.rawValue)') : false") as? Bool
        return ok == true
    }

    func endExtend() {
        webView?.evaluateJavaScript("window.luntaExtendCancel && luntaExtendCancel()")
    }
}

extension LibraryModel {
    func annotations(_ paper: String) -> [Annotation] { lib.annotations(paper: paper) }

    @discardableResult
    /// `location`: nil (the usual) takes it from the passage — the paper's text, or the summary card's.
    func addHighlight(_ paper: String, _ s: PageSelection, color: HighlightColor = .yellow, note: String = "",
                      location: String? = nil, undo: UndoManager? = nil) -> Annotation? {
        var d = draftHighlight(paper, s, color: color, location: location)
        d.annotation.note = note
        return commitDraft(d, undo: undo)
    }

    /// A new highlight of `s`, not saved yet (Add Note in the PDF: saved by the note editor's Save).
    func draftHighlight(_ paper: String, _ s: PageSelection, color: HighlightColor = .yellow, location: String? = nil) -> HighlightDraft {
        HighlightDraft(annotation: Annotation(
            id: "", paperId: paper, kind: .highlight, color: color.rawValue, location: location ?? s.location,
            position: String(s.start), quote: s.quote, prefix: s.prefix, suffix: s.suffix,
            note: "", created: 0, modified: 0, spans: s.spans ?? ""))
    }

    /// Adds a highlight in the reading view. One that overlaps (or touches) highlights already there
    /// becomes one highlight with them, covering the whole passage: the first of them is stretched
    /// (keeping its id), the others are folded in, their notes kept; the new colour wins. Undo
    /// puts them back as they were.
    func addHighlightMerging(_ paper: String, _ sel: PageSelection, color: HighlightColor = .yellow,
                             controller: ReaderController, undo: UndoManager? = nil) async -> Annotation? {
        commitDraft(await draftHighlightMerging(paper, sel, color: color, controller: controller), undo: undo)
    }

    /// The highlight addHighlightMerging would make, not saved yet: Add Note (and a note made with
    /// the Pencil) opens the editor on it, and only its Save changes the paper's highlights.
    func draftHighlightMerging(_ paper: String, _ sel: PageSelection, color: HighlightColor = .yellow,
                               controller: ReaderController) async -> HighlightDraft {
        guard let (ids, passage) = await controller.mergeRange(sel) else { return draftHighlight(paper, sel, color: color) }
        let olds = annotations(paper).filter { ids.contains($0.id) && $0.location == "epub" }
        guard var merged = olds.first else { return draftHighlight(paper, sel, color: color) }
        let notes = olds.map { $0.note.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        merged.quote = passage.quote
        merged.prefix = passage.prefix
        merged.suffix = passage.suffix
        merged.position = String(passage.start)
        merged.color = color.rawValue
        merged.note = notes.joined(separator: "\n\n")
        merged.kind = merged.note.isEmpty ? .highlight : .note
        return HighlightDraft(annotation: merged, originals: olds)
    }

    /// Saves a draft (with the colour and note it has now) as one change: Undo takes it away again,
    /// putting back the highlights it folded in as they were.
    @discardableResult
    func commitDraft(_ d: HighlightDraft, undo: UndoManager? = nil) -> Annotation? {
        var a = d.annotation
        if !a.isFigureMark && !a.isExplanation { a.kind = a.note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .highlight : .note }
        // the highlights it folds in as they are now (synced from another device while the note was written)
        let now = annotations(a.paperId)
        let olds = d.originals.map { o in now.first { $0.id == o.id } ?? o }
        do {
            let saved = try lib.saveAnnotation(a: a)
            for o in olds.dropFirst() { try? lib.deleteAnnotation(paper: o.paperId, id: o.id) }
            annotationsChanged()
            if olds.isEmpty {
                undo?.registerUndo(withTarget: self) { m in MainActor.assumeIsolated { m.deleteAnnotation(saved, undo: undo) } }
                undo?.setActionName(Self.undoName(saved))
            } else {
                registerMergeUndo(merged: saved, originals: olds, undo: undo)
            }
            return saved
        } catch { errorMessage = error.readable; return nil }
    }

    /// Extend… : the highlight `id` now covers `sel` (from its start to the word tapped, over pages
    /// and paragraphs), still one highlight with its id, colour and note. Highlights the new
    /// passage overlaps or touches are folded into it, as when highlighting over them.
    func extendHighlight(_ paper: String, id: String, to sel: PageSelection,
                         controller: ReaderController, undo: UndoManager? = nil) async -> Annotation? {
        guard let original = annotations(paper).first(where: { $0.id == id }) else { return nil }
        var olds = [original], passage = sel
        if let (ids, p) = await controller.mergeRange(sel, excluding: id) {
            passage = p
            olds += annotations(paper).filter { ids.contains($0.id) && $0.location == "epub" && $0.id != id }
        }
        var merged = original
        merged.quote = passage.quote
        merged.prefix = passage.prefix
        merged.suffix = passage.suffix
        merged.position = String(passage.start)
        merged.location = "epub"
        merged.note = olds.map { $0.note.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }.joined(separator: "\n\n")
        merged.kind = merged.note.isEmpty ? .highlight : .note
        do {
            let saved = try lib.saveAnnotation(a: merged)
            for o in olds.dropFirst() { try? lib.deleteAnnotation(paper: o.paperId, id: o.id) }
            annotationsChanged()
            registerMergeUndo(merged: saved, originals: olds, undo: undo)
            return saved
        } catch { errorMessage = error.readable; return nil }
    }

    private func registerMergeUndo(merged: Annotation, originals: [Annotation], undo: UndoManager?) {
        let name = Self.undoName(merged)
        undo?.registerUndo(withTarget: self) { m in MainActor.assumeIsolated {
            // undo: the highlights as they were (the first keeps the merged one's id)
            for o in originals { _ = try? m.lib.saveAnnotation(a: o) }
            m.annotationsChanged()
            undo?.registerUndo(withTarget: m) { m in MainActor.assumeIsolated {
                _ = try? m.lib.saveAnnotation(a: merged)
                for o in originals.dropFirst() { try? m.lib.deleteAnnotation(paper: o.paperId, id: o.id) }
                m.annotationsChanged()
                m.registerMergeUndo(merged: merged, originals: originals, undo: undo)
            } }
            undo?.setActionName(name)
        } }
        undo?.setActionName(name)
    }

    func saveAnnotation(_ a: Annotation) {
        var a = a
        if !a.isFigureMark && !a.isExplanation { a.kind = a.note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .highlight : .note }
        do { _ = try lib.saveAnnotation(a: a) } catch { errorMessage = error.readable }
        annotationsChanged()
    }

    /// Saves a highlight changed in its editor (its colour, its note); Undo gives back what it was.
    func updateAnnotation(_ a: Annotation, undo: UndoManager? = nil) {
        guard let old = annotations(a.paperId).first(where: { $0.id == a.id }) else { saveAnnotation(a); return }
        guard old.color != a.color || old.note != a.note else { return }
        saveAnnotation(a)
        undo?.registerUndo(withTarget: self) { m in MainActor.assumeIsolated { m.updateAnnotation(old, undo: undo) } }
        undo?.setActionName(old.note != a.note ? (a.isExplanation ? "Explanation" : "Note") : "Color")
    }

    /// Deletes a highlight; with an undo manager, undo puts it back as it was (same id, colour, note).
    func deleteAnnotation(_ a: Annotation, undo: UndoManager? = nil) {
        try? lib.deleteAnnotation(paper: a.paperId, id: a.id)
        annotationsChanged()
        if a.isPaperSummary { NotificationCenter.default.post(name: .luntaPaperSummaryChanged, object: a.paperId) }
        undo?.registerUndo(withTarget: self) { m in MainActor.assumeIsolated { m.restoreAnnotation(a, undo: undo) } }
        undo?.setActionName(Self.undoName(a))
    }

    /// Right-click ▸ Change Color: this highlight (only) in another colour; Undo gives the old one back.
    func recolorHighlight(_ a: Annotation, to c: HighlightColor, undo: UndoManager? = nil) {
        guard a.color != c.rawValue else { return }
        var n = a
        n.color = c.rawValue
        do { _ = try lib.saveAnnotation(a: n) } catch { errorMessage = error.readable; return }
        annotationsChanged()
        undo?.registerUndo(withTarget: self) { m in
            MainActor.assumeIsolated { m.recolorHighlight(n, to: HighlightColor(rawValue: a.color) ?? .yellow, undo: undo) }
        }
        undo?.setActionName("Color")
    }

    /// What Undo and Redo call it ("Undo Explanation").
    static func undoName(_ a: Annotation) -> String {
        a.isFigureMark ? "Figure Mark" : a.isPaperSummary ? "Summary" : a.isExplanation ? "Explanation"
            : a.note.isEmpty ? "Highlight" : "Note"
    }

    /// Puts back a deleted highlight (undo of a delete, or redo of a highlight).
    func restoreAnnotation(_ a: Annotation, undo: UndoManager? = nil) {
        do { _ = try lib.saveAnnotation(a: a) } catch { errorMessage = error.readable; return }
        annotationsChanged()
        if a.isPaperSummary { NotificationCenter.default.post(name: .luntaPaperSummaryChanged, object: a.paperId) }
        undo?.registerUndo(withTarget: self) { m in MainActor.assumeIsolated { m.deleteAnnotation(a, undo: undo) } }
        undo?.setActionName(Self.undoName(a))
    }
}

/// The undo manager for highlights and notes in a reader (its own on the Mac: see ReaderUndoKeys).
private struct HighlightUndoKey: EnvironmentKey { static let defaultValue: UndoManager? = nil }
extension EnvironmentValues {
    var highlightUndo: UndoManager? {
        get { self[HighlightUndoKey.self] }
        set { self[HighlightUndoKey.self] = newValue }
    }
}

// MARK: - Editing one highlight

/// A highlight with a note being written (Add Note, or a note made with the Pencil), not saved
/// yet: the note editor's Save saves it, as one change for Undo; Cancel, or the editor swiped
/// away, leaves the paper's highlights as they were.
struct HighlightDraft: Identifiable {
    let id = UUID()
    /// What Save writes (with the editor's colour and note): a new highlight (no id yet), or the
    /// first of the highlights already there that it overlaps, stretched over them all.
    var annotation: Annotation
    /// The highlights already there that it folds in (the first keeps its id); none: a new one.
    var originals: [Annotation] = []
}

struct AnnotationEditor: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.highlightUndo) private var undo
    @State var annotation: Annotation
    /// A new note (`annotation` is its draft): nothing is saved until Save.
    var draft: HighlightDraft? = nil
    /// Extend… : the reading view takes over (the next tap there ends the highlight); nil: not offered.
    var onExtend: (() -> Void)? = nil
    /// A note just made with the Pencil: the note field gets the focus as the editor opens, ready for
    /// handwriting (Scribble). It belongs to this editor, so no other one opened meanwhile takes it.
    var handwrite = false
    var onDone: () -> Void = {}
    @FocusState private var noteFocused: Bool
    @State private var keepFocusUntil: Date?

    var body: some View {
        // a region marked on a figure has its own editor (FigureMarks.swift)
        if annotation.isFigureMark { FigureMarkEditor(annotation: annotation, onDone: onDone) } else { highlightEditor }
    }

    private var highlightEditor: some View {
        NavigationStack {
            Form {
                Section {
                    Text("“\(annotation.quote.trimmingCharacters(in: .whitespacesAndNewlines))”")
                        .font(.callout).italic().lineLimit(8)
                }
                Section("Color") {
                    HStack(spacing: 14) {
                        ForEach(HighlightColor.allCases) { c in
                            Button { annotation.color = c.rawValue } label: {
                                Circle().fill(c.color).frame(width: 28, height: 28)
                                    .overlay(Circle().stroke(Color.primary, lineWidth: annotation.color == c.rawValue ? 2.5 : 0))
                            }
                            .buttonStyle(.plain).pointerCue()
                            .accessibilityLabel(c.name)
                            .accessibilityAddTraits(annotation.color == c.rawValue ? .isSelected : [])
                        }
                    }
                    .padding(.vertical, 4)
                }
                Section("Note") {
                    TextField("Add a note", text: $annotation.note, axis: .vertical)
                        .focused($noteFocused)
                        #if os(iOS)
                        // room to write by hand (Scribble turns it into text) on iPad
                        .lineLimit(UIDevice.current.userInterfaceIdiom == .pad ? 6...16 : 3...10)
                        .frame(minHeight: UIDevice.current.userInterfaceIdiom == .pad ? 150 : nil, alignment: .topLeading)
                        #else
                        .lineLimit(3...10)
                        #endif
                }
                // findings this one disagrees or agrees with, or extends (LinkedFindings.swift)
                if draft == nil, !annotation.isExplanation, !annotation.isPaperNote {
                    LinkedFindingsSection(annotation: annotation) { onDone(); dismiss() }
                }
                Section {
                    if let onExtend, draft == nil {
                        Button("Extend…") {
                            // a colour or note changed here first is kept
                            model.updateAnnotation(annotation, undo: undo)
                            dismiss(); onExtend()
                        }
                    }
                    Button("Copy Quote") { copyText(annotation.quote) }
                    // “quote” (Smith et al., 2021) and the paper's lunta:// link (core quote_with_citation)
                    Button("Copy with Citation") {
                        if let t = model.lib.quoteWithCitation(paper: annotation.paperId, quote: annotation.quote, annotation: draft == nil ? annotation.id : "") { copyText(t) }
                    }
                    // (a new note isn't saved yet: Cancel leaves it)
                    if draft == nil {
                        Button("Delete Highlight", role: .destructive) {
                            model.deleteAnnotation(annotation, undo: undo); onDone(); dismiss()
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .task {
                guard handwrite else { return }
                // once the sheet is up: a field focused while it is still sliding in doesn't keep the focus
                // (this editor's own task: it ends with the editor)
                try? await Task.sleep(for: .milliseconds(500))
                // for the first few seconds the field takes the focus back if something else takes it
                // (the Pencil's palette closing hands it back to the page, later on a busy iPad)
                keepFocusUntil = .now + 3
                noteFocused = true
                // (a sheet still sliding in on a busy iPad may not take it the first time)
                try? await Task.sleep(for: .milliseconds(700))
                if !noteFocused { noteFocused = true }
            }
            .onChange(of: noteFocused) { _, focused in
                if !focused, let t = keepFocusUntil, Date.now < t { noteFocused = true }
            }
            .navigationTitle(draft != nil ? "New Note" : annotation.note.isEmpty ? "Highlight" : "Note")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                // a new note: only Save adds it (and changes highlights it joins); Cancel leaves them as they were
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        if var d = draft {
                            d.annotation.color = annotation.color
                            d.annotation.note = annotation.note
                            model.commitDraft(d, undo: undo)
                        } else {
                            model.updateAnnotation(annotation, undo: undo)
                        }
                        onDone(); dismiss()
                    }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 400, minHeight: 420)
        #endif
    }
}

extension Annotation: @retroactive Identifiable {}

extension Annotation {
    /// A note on the whole paper: no passage quoted (Lunta's add_note without a quote, an agent's summary).
    var isPaperNote: Bool { !isFigureMark && quote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    /// A language model's explanation of the passage (Explain.swift): the reading view's only.
    var isExplanation: Bool { kind == .explanation }
}

// MARK: - All highlights and notes of a paper

struct AnnotationsList: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.highlightUndo) private var undo
    let paperID: String
    /// Highlights the reading view couldn't find in its current text (ReaderController.missingAnnotations).
    var missing: Set<String> = []
    /// Shown over the PDF (the empty list says how to highlight there).
    var inPDF = false
    var onShow: (Annotation) -> Void
    var onEdit: (Annotation) -> Void
    /// Export Comments… shown by the caller (the Mac's popover closes first); nil: shown here.
    var onExport: (() -> Void)? = nil
    @State private var exportingComments = false

    var body: some View {
        // the paper's own summary has its place on the paper's page, not among the reader's own
        // highlights and notes (SummaryViews.swift)
        let list = model.annotations(paperID).filter { !$0.isPaperSummary }.sorted { Self.order($0) < Self.order($1) }
        let lost = list.filter { missing.contains($0.id) }.count
        List {
            if list.isEmpty {
                ContentUnavailableView("No highlights yet", systemImage: "highlighter",
                                       description: Text(inPDF ? "Select text in the PDF, then choose a highlight colour or Note."
                                                         : "Select text in the reading view, then choose Highlight or Add Note."))
            }
            if lost > 0 {
                Label(inPDF ? (lost == 1 ? "1 highlight isn’t found in this PDF. It is kept, with its quote and note."
                                         : "\(lost) highlights aren’t found in this PDF. They are kept, with their quotes and notes.")
                      : lost == 1 ? "1 highlight isn’t in this version of the reading view. It is kept, with its quote and note."
                                : "\(lost) highlights aren’t in this version of the reading view. They are kept, with their quotes and notes.",
                      systemImage: "exclamationmark.triangle")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            ForEach(list) { a in
                HStack(alignment: .top, spacing: 6) {
                Button { if a.isPaperNote { onEdit(a) } else { onShow(a) } } label: {
                    if a.isFigureMark { markRow(a) } else {
                    HStack(alignment: .top, spacing: 10) {
                        RoundedRectangle(cornerRadius: 2).fill(a.isExplanation ? Color.purple.opacity(0.7) : (HighlightColor(rawValue: a.color) ?? .yellow).color).frame(width: 4)
                        VStack(alignment: .leading, spacing: 4) {
                            if a.isPaperNote {
                                Text("Note on the paper").font(.callout.weight(.semibold))
                            } else {
                                Text(a.quote.trimmingCharacters(in: .whitespacesAndNewlines)).font(.callout).lineLimit(4)
                            }
                            if a.isExplanation {
                                Label("Explanation · \(a.color)", systemImage: "sparkles").font(.caption.weight(.semibold)).foregroundStyle(.purple)
                                Text(a.note).font(.footnote).foregroundStyle(.secondary).lineLimit(4)
                            } else if !a.note.isEmpty {
                                Label(a.note, systemImage: "note.text").font(.footnote).foregroundStyle(.secondary)
                            }
                            if missing.contains(a.id) {
                                Label(inPDF ? "Not found in the PDF" : "Not found in this reading view", systemImage: "eye.slash")
                                    .font(.caption).foregroundStyle(.orange)
                            }
                        }
                    }
                    .contentShape(Rectangle())
                    }
                }
                .buttonStyle(.plain).pointerCue()
                // editing in plain sight (the menu and the swipe are easy to miss, above all on an iPad)
                Button { onEdit(a) } label: {
                    Image(systemName: "square.and.pencil").font(.body).foregroundStyle(Color.luntaTeal)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(a.isExplanation ? "Edit explanation" : a.note.isEmpty ? "Add a note" : "Edit note")
                .accessibilityIdentifier("annotation-edit")
                }
                .contextMenu {
                    Button("Edit…") { onEdit(a) }
                    if !a.isFigureMark { Button("Copy Quote") { copyText(a.quote) } }
                    if !a.isFigureMark && !a.isPaperNote {
                        Button("Copy with Citation") {
                            if let t = model.lib.quoteWithCitation(paper: paperID, quote: a.quote, annotation: a.id) { copyText(t) }
                        }
                    }
                    Button("Delete", role: .destructive) { model.deleteAnnotation(a, undo: undo) }
                }
                .swipeActions {
                    Button("Delete", role: .destructive) { model.deleteAnnotation(a, undo: undo) }
                    Button("Edit") { onEdit(a) }
                }
            }
            if !list.isEmpty {
                Button("Export Comments…", systemImage: "square.and.arrow.up") {
                    if let onExport { onExport() } else { exportingComments = true }
                }
                .accessibilityIdentifier("export-comments")
                Button("Copy All as Markdown") { copyText(Self.markdown(list, model.paper(paperID))) }
            }
        }
        .sheet(isPresented: $exportingComments) {
            ExportCommentsSheet(paperID: paperID).environmentObject(model)
        }
    }

    /// A figure mark: the region cropped from its image, "Figure 3 · region", its note.
    private func markRow(_ a: Annotation) -> some View {
        HStack(alignment: .top, spacing: 10) {
            MarkThumbnail(annotation: a)
            VStack(alignment: .leading, spacing: 4) {
                Text(figureMarkTitle(a)).font(.callout.weight(.medium))
                if !a.note.isEmpty {
                    Label(a.note, systemImage: "note.text").font(.footnote).foregroundStyle(.secondary).lineLimit(4)
                } else if !a.suffix.isEmpty {
                    Text(a.suffix).font(.footnote).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }

    /// Where a highlight is in the paper (a mark: where its figure is), to list them in the paper's order.
    static func order(_ a: Annotation) -> Int {
        if a.isPaperNote { return -1 }   // notes on the whole paper first
        if a.isFigureMark { return Int(figureRegion(annotation: a)?.start ?? 0) }
        return Int(a.position) ?? 0
    }

    static func markdown(_ list: [Annotation], _ p: Paper?) -> String {
        var out = "## \(p?.meta.title ?? "Highlights")\n\n"
        for a in list {
            if a.isFigureMark {
                // the region as words: its figure, and the start of the caption
                out += "> **\(figureMarkTitle(a))**" + (a.suffix.isEmpty ? "" : " — \(a.suffix)") + "\n"
                if !a.note.isEmpty { out += "\n\(a.note)\n" }
                out += "\n"
                continue
            }
            out += "> \(a.quote.trimmingCharacters(in: .whitespacesAndNewlines))\n"
            if a.isExplanation {
                // marked as a model's, as Export Comments marks it (core/src/comments.rs)
                let who = a.color.trimmingCharacters(in: .whitespacesAndNewlines)
                out += "\nExplanation written by \(who.isEmpty ? "a language model" : who + ", a language model"):\n\n\(a.note.trimmingCharacters(in: .whitespacesAndNewlines))\n"
            } else if !a.note.isEmpty { out += "\n\(a.note)\n" }
            out += "\n"
        }
        return out
    }
}

// MARK: - "Highlight" and "Add Note" in the text selection menu

enum ReaderMenuAction { case highlight(HighlightColor), note, explain }

#if os(macOS)
/// A coloured dot for a Mac menu (not a template image, so the menu keeps its colour).
enum ColorSwatch {
    @MainActor static var cache: [String: NSImage] = [:]
    @MainActor static func image(_ c: HighlightColor) -> NSImage {
        if let i = cache[c.rawValue] { return i }
        let size = NSSize(width: 12, height: 12)
        let i = NSImage(size: size, flipped: false) { r in
            NSColor(c.color).setFill()
            NSBezierPath(ovalIn: r.insetBy(dx: 0.5, dy: 0.5)).fill()
            NSColor.black.withAlphaComponent(0.15).setStroke()
            NSBezierPath(ovalIn: r.insetBy(dx: 0.5, dy: 0.5)).stroke()
            return true
        }
        i.isTemplate = false
        cache[c.rawValue] = i
        return i
    }
}

final class ReaderWebView: WKWebView {
    weak var controller: ReaderController?

    override func willOpenMenu(_ menu: NSMenu, with event: NSEvent) {
        super.willOpenMenu(menu, with: event)
        guard controller?.onMenu != nil else { return }
        controller?.captureMenuSelection()
        // on a highlight: Change Color for that one (it was the right-click's target, not the selection)
        defer { addChangeColor(to: menu) }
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
        let explain = NSMenuItem(title: "Explain", action: #selector(explainSelection), keyEquivalent: "")
        explain.target = self
        let cited = NSMenuItem(title: "Copy with Citation", action: #selector(copyWithCitation), keyEquivalent: "")
        cited.target = self
        // on the device, in Apple's translation popover (Translate.swift); the system's own item goes
        removeSystemTranslate(from: menu)
        let translate = NSMenuItem(title: "Translate", action: #selector(translateSelection), keyEquivalent: "")
        translate.target = self; translate.identifier = luntaTranslateItem
        menu.insertItem(.separator(), at: 0)
        menu.insertItem(translate, at: 0)
        menu.insertItem(cited, at: 0)
        menu.insertItem(explain, at: 0)
        menu.insertItem(note, at: 0)
        menu.insertItem(colors, at: 0)
        menu.insertItem(hl, at: 0)
    }

    private func addChangeColor(to menu: NSMenu) {
        guard let c = controller, let id = c.contextAnnotation, c.onRecolor != nil,
              let a = c.model?.annotations(c.paperID).first(where: { $0.id == id }) else { return }
        let sub = NSMenu()
        for col in HighlightColor.allCases {
            let i = NSMenuItem(title: col.name, action: #selector(recolor(_:)), keyEquivalent: "")
            i.target = self; i.representedObject = [id, col.rawValue]
            i.image = ColorSwatch.image(col)
            i.state = a.color == col.rawValue ? .on : .off
            sub.addItem(i)
        }
        let item = NSMenuItem(title: "Change Highlight Color", action: nil, keyEquivalent: "")
        item.submenu = sub
        menu.insertItem(.separator(), at: 0)
        menu.insertItem(item, at: 0)
    }

    @objc private func recolor(_ sender: NSMenuItem) {
        guard let p = sender.representedObject as? [String], p.count == 2, let col = HighlightColor(rawValue: p[1]) else { return }
        controller?.onRecolor?(p[0], col)
    }

    @objc private func highlightYellow() { controller?.onMenu?(.highlight(.yellow)) }
    @objc private func highlightColor(_ sender: NSMenuItem) {
        controller?.onMenu?(.highlight(HighlightColor(rawValue: sender.representedObject as? String ?? "") ?? .yellow))
    }
    @objc private func addNote() { controller?.onMenu?(.note) }
    @objc private func explainSelection() { controller?.onMenu?(.explain) }
    @objc private func copyWithCitation() { controller?.copySelectionWithCitation() }
    @objc private func translateSelection() { controller?.translateSelection() }
}
#else
final class ReaderWebView: WKWebView {
    weak var controller: ReaderController?
    /// Apple Pencil highlighting and notes (iPad).
    private var pencil: PencilReader?

    /// The reader's undo manager (the one highlights, notes and figure marks register with), for a
    /// shake. Shaking the device undoes through the first responder's undoManager, and a tap or a
    /// selection in the text makes the web view that: WebKit's own is for editing text in the page
    /// (this page has none), so a shake found nothing to undo here, though the three-finger swipe
    /// (which asks up the responder chain for an Undo action) worked.
    /// (Which history: ReaderUndoRouting. The library's, after an edit or a click in the list.)
    override var undoManager: UndoManager? { ReaderUndoRouting.manager(for: self, reader: controller?.undo) ?? super.undoManager }
    @objc func undo(_ sender: Any?) { ReaderUndoRouting.undo(self, reader: controller?.undo, redo: false) }
    @objc func redo(_ sender: Any?) { ReaderUndoRouting.undo(self, reader: controller?.undo, redo: true) }
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(undo(_:)) { return undoManager?.canUndo == true }
        if action == #selector(redo(_:)) { return undoManager?.canRedo == true }
        return super.canPerformAction(action, withSender: sender)
    }

    /// Came into a window (or moved to another): the reader works out its page margins from it.
    var onWindow: ((ReaderWebView) -> Void)?

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil, pencil == nil, UIDevice.current.userInterfaceIdiom == .pad { pencil = PencilReader(self) }
        if window != nil { onWindow?(self) }
    }

    /// Every touch comes here first, before the gestures that may take it are chosen: the scroll view's
    /// swipe is kept from the Pencil by then (see keepScrollingFromPencil).
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        if event?.type == .touches { pencil?.keepScrollingFromPencil() }
        return super.hitTest(point, with: event)
    }

    override func buildMenu(with builder: UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard controller?.onMenu != nil else { return }
        controller?.captureMenuSelection()
        let hl = UIAction(title: "Highlight", image: UIImage(systemName: "highlighter")) { [weak self] _ in
            self?.controller?.onMenu?(.highlight(.yellow))
        }
        let note = UIAction(title: "Add Note", image: UIImage(systemName: "note.text.badge.plus")) { [weak self] _ in
            self?.controller?.onMenu?(.note)
        }
        let colors = UIMenu(title: "Color", image: UIImage(systemName: "paintpalette"), children: HighlightColor.allCases.map { c in
            UIAction(title: c.name) { [weak self] _ in self?.controller?.onMenu?(.highlight(c)) }
        })
        let explain = UIAction(title: "Explain", image: UIImage(systemName: "sparkles")) { [weak self] _ in
            self?.controller?.onMenu?(.explain)
        }
        let cited = UIAction(title: "Copy with Citation", image: UIImage(systemName: "quote.opening")) { [weak self] _ in
            self?.controller?.copySelectionWithCitation()
        }
        // on the device, in Apple's translation popover (Translate.swift); the system's own Translate goes
        let translate = UIAction(title: "Translate", image: UIImage(systemName: "translate")) { [weak self] _ in
            self?.controller?.translateSelection()
        }
        builder.replaceChildren(ofMenu: .lookup) { children in
            children.filter { e in
                let sel = (e as? UICommand).map { NSStringFromSelector($0.action).lowercased() } ?? ""
                return !sel.contains("translate") && !((e as? UIMenu)?.title ?? (e as? UIAction)?.title ?? (e as? UICommand)?.title ?? "").hasPrefix("Translate")
            }
        }
        var items: [UIMenuElement] = [hl, note, explain, colors, cited, translate]
        // a passage running over the page's end: highlight from here to the word tapped next
        if controller?.onHighlightTo != nil {
            items.append(UIAction(title: "Highlight to…", image: UIImage(systemName: "arrow.right.to.line")) { [weak self] _ in
                self?.controller?.onHighlightTo?()
            })
        }
        builder.insertChild(UIMenu(title: "", options: .displayInline, children: items), atStartOfMenu: .root)
    }
}
#endif

extension ReaderController {
    /// Copy with Citation in the text selection menu: the selected passage in curly quotes, cited
    /// author–year, and the paper's lunta:// link on the next line (core quote_with_citation).
    @MainActor
    func copySelectionWithCitation() {
        Task { @MainActor in
            var text = (await selectedText()) ?? ""
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { text = menuSelection?.text ?? "" }
            guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, let model,
                  let t = model.lib.quoteWithCitation(paper: paperID, quote: text, annotation: "") else { return }
            copyText(t)
        }
    }
}

extension WKWebViewConfiguration {
    /// Adds the highlight script and its message handler.
    func addAnnotations(_ controller: ReaderController) {
        userContentController.addUserScript(WKUserScript(source: ReaderAssets.annotationJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        userContentController.addUserScript(WKUserScript(source: ReaderAssets.positionJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        // the title page with the library's current details (TitlePage.swift; showAnnotations gives them)
        userContentController.addUserScript(WKUserScript(source: ReaderAssets.titlePageJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        let h = AnnotationMessageHandler()
        h.controller = controller
        userContentController.add(h, name: "ann")
    }
}

/// Highlight mode: every selection is highlighted as soon as it's made, in the chosen colour, so
/// marking up a paper doesn't need a menu each time. A selection that overlaps highlights already
/// there (including one just made, then extended) joins them into one highlight.
@MainActor
final class AutoHighlighter {
    func apply(_ sel: PageSelection, paper: String, color: HighlightColor, model: LibraryModel,
               controller: ReaderController, undo: UndoManager?) async {
        _ = await model.addHighlightMerging(paper, sel, color: color, controller: controller, undo: undo)
    }
}
