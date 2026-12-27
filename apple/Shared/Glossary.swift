import Foundation

/// The abbreviations a paper defines ("experimental autoimmune encephalomyelitis (EAE)"), found in
/// the reading view when it opens: tapping an abbreviation anywhere in the paper shows what it
/// stands for in a small card, with "Show Where It's Defined"; `luntaShowGlossary()` lists them all.
///
/// Found on the device, from the page's own text, with the Schwartz–Hearst rule: a short form of
/// 2–12 characters with a capital letter, in brackets after its long form, whose letters can be
/// matched in order from the end of the words before it, the first letter at the start of a word.
/// The first definition wins. Nothing is sent anywhere and no model is involved.
///
/// The page is never changed: the abbreviations are underlined with a CSS custom highlight where
/// the browser has them (never part of the text that highlights, reading positions and Listen count
/// in), and a tap is found from the caret under the finger. The card and the list are attached to
/// <html>, outside <body>, like the citation card, whose styles they share (CitationPopover.swift).
extension ReaderAssets {
    static let glossaryJS = #"""
    (function(){
      if (window.__luntaGlossary) return; window.__luntaGlossary = true;
      var SKIP = 'ol.refs, ol.references, ul.references, .ref-list, .references, .bibliography, #references, .ltx_bibliography, ' +
        'code, pre, math, .MathJax, .katex, svg, script, style, .m-cite, .m-abbr-card, .m-abbr-list, nav';
      var BLOCKS = 'p, li, dd, td, th, figcaption, blockquote, .abstract, .caption';
      var WORD = /[A-Za-z0-9\u00C0-\u024F\u0370-\u03FF\-]/;

      // a short form: 2–12 characters, starting with a letter, with a capital; not a roman numeral,
      // a single capital with digits ("P1"), or a figure/table/panel reference
      function shortOk(s){
        if (s.length < 2 || s.length > 12) return false;
        if (!/^[A-Za-z\u0370-\u03FF]/.test(s) || !/[A-Z]/.test(s)) return false;
        if (/[^A-Za-z0-9\u0370-\u03FF\-\/&+.]/.test(s)) return false;
        if ((s.match(/[A-Za-z\u0370-\u03FF]/g) || []).length < 2) return false;
        if (/^[IVXLCDM]+$/.test(s)) return false;
        if (/^(Fig|Figs|Table|Tab|Eq|Eqs|Ref|Refs|Supp|Suppl|Ext|Ed|Vol|No|Mr|Ms|Dr|Inc|Ltd|Co|Corp|NA|ND|NS|OK|USA|UK|EU)\.?$/.test(s)) return false;
        return true;
      }
      // Schwartz–Hearst: the shortest run of words before the brackets whose letters match the short
      // form's from the end, the first one at the start of a word
      var STOP = /^(of|the|and|in|on|for|to|with|by|a|an|at|from|de|der|des|la|le|und)$/i;
      // first: the letters are the first letters of the words before the brackets ("experimental
      // autoimmune encephalomyelitis (EAE)", "disease-associated (DA)"), small words skipped
      function byInitials(s, cand){
        // a plural ("ICAMs", "PRLs"): its s is the long form's plural, not a word
        var letters = s.replace(/([A-Z0-9])s$/, '$1').replace(/[^A-Za-z0-9\u0370-\u03FF]/g, '').toLowerCase();
        var toks = [], re = /[^\s\-\u2010\u2013\/]+/g, m;
        while ((m = re.exec(cand))) toks.push({ t: m[0].replace(/^[("'\u201c\[]+/, ''), at: m.index });
        var li = letters.length - 1, ti = toks.length - 1, start = -1;
        while (li >= 0 && ti >= 0) {
          var tk = toks[ti];
          if (tk.t && tk.t.charAt(0).toLowerCase() === letters.charAt(li)) { li--; start = tk.at; ti--; }
          else if (start >= 0 && STOP.test(tk.t)) ti--;
          else return null;
        }
        return li < 0 && start >= 0 ? cand.slice(start) : null;
      }
      function tidy(t){ return t.replace(/^[\s,;:(\[\u201c\u2018"']+|[\s,;:\u201d\u2019"']+$/g, ''); }
      function longFor(s, before){
        var words = before.replace(/\s+/g, ' ').trim().split(' ');
        var n = Math.min(s.length + 5, s.length * 2);
        var cand = words.slice(-n).join(' ');
        var init = byInitials(s, cand);
        if (init && !/[.!?:;]\s/.test(init)) return tidy(init);
        var si = s.length - 1, li = cand.length - 1;
        while (si >= 0) {
          var c = s.charAt(si).toLowerCase();
          if (!/[a-z0-9\u03b1-\u03c9]/.test(c)) { si--; continue; }
          while (li >= 0 && (cand.charAt(li).toLowerCase() !== c || (si === 0 && li > 0 && WORD.test(cand.charAt(li - 1))))) li--;
          if (li < 0) return null;
          li--; si--;
        }
        var start = cand.lastIndexOf(' ', li + 1) + 1;
        var long = tidy(cand.slice(start));
        if (long.length <= s.length || long.indexOf(s) >= 0) return null;
        if (long.split(' ').length > n) return null;
        if (/[.!?:;]\s/.test(long)) return null;    // not across a sentence or a clause
        return long;
      }
      // the definitions in a piece of text, in order: [{ s, long, at }] (at: the short form's offset)
      function findIn(text){
        var out = [], re = /\(([^()]{2,40})\)/g, m;
        while ((m = re.exec(text))) {
          var inner = m[1].split(/[;,]\s*|\s+(?:or|and)\s+/)[0].trim();
          // "(EAE)-glia", "(DA-glia)": the bracket's own text
          if (!shortOk(inner)) continue;
          var before = text.slice(Math.max(0, m.index - 200), m.index);
          var long = longFor(inner, before);
          if (long) out.push({ s: inner, long: long, at: m.index + 1 + m[1].indexOf(inner) });
        }
        return out;
      }
      window.luntaFindAbbreviations = findIn;

      var dict = {}, order = [];       // short form → { s, long, block, count }
      function skipped(el){ return !!(el && el.closest && el.closest(SKIP)); }
      function build(){
        dict = {}; order = [];
        if (!document.body) return;
        document.body.querySelectorAll(BLOCKS).forEach(function(b){
          if (skipped(b) || b.querySelector(BLOCKS)) return;   // the innermost block only
          findIn(b.textContent || '').forEach(function(d){
            if (dict[d.s]) return;
            dict[d.s] = { s: d.s, long: d.long, block: b, count: 0 };
            order.push(d.s);
          });
        });
        mark();
      }
      function escapeRe(s){ return s.replace(/[.*+?^${}()|[\]\\\/]/g, '\\$&'); }

      // count every use, and underline them where custom highlights exist
      function mark(){
        var hl = !!(window.CSS && CSS.highlights && window.Highlight);
        if (!order.length) { if (hl) CSS.highlights.delete('lunta-abbr'); return; }
        var keys = order.slice().sort(function(a, b){ return b.length - a.length; });
        var re = new RegExp('(^|[^A-Za-z0-9\\u00C0-\\u024F\\u0370-\\u03FF\\-])(' + keys.map(escapeRe).join('|') + ')(?:s)?(?=$|[^A-Za-z0-9\\u00C0-\\u024F\\u0370-\\u03FF])', 'g');
        var ranges = [];
        var w = document.createTreeWalker(document.body, 4, null), t;
        while ((t = w.nextNode())) {
          if (skipped(t.parentNode)) continue;
          var d = t.data || '', m; re.lastIndex = 0;
          while ((m = re.exec(d))) {
            var e = dict[m[2]]; if (!e) continue;
            e.count++;
            if (hl && document.createRange) {
              var r = document.createRange(), at = m.index + m[1].length;
              r.setStart(t, at); r.setEnd(t, at + m[2].length); ranges.push(r);
            }
            if (m[0].length === 0) re.lastIndex++;
          }
        }
        if (hl) {
          try { CSS.highlights.set('lunta-abbr', new Highlight(...ranges)); } catch (x) {}
        }
      }

      var st = document.createElement('style');
      st.textContent = '::highlight(lunta-abbr) { text-decoration: underline dotted; text-decoration-color: rgba(127,127,127,.55); text-underline-offset: 3px; }' +
        '.m-abbr-card .m-abbr-s { font-weight: 700; margin-right: .35em; }' +
        '.m-abbr-card .m-abbr-n { opacity: .6; font-size: .85em; margin: 2px 0 10px; }' +
        '.m-abbr-list { position: fixed; z-index: 2147483000; left: 50%; top: 50%; transform: translate(-50%, -50%); width: min(30em, 92vw); max-height: 70vh; overflow: auto; ' +
        'padding: 14px 16px 10px; border-radius: 14px; border: 1px solid rgba(127,127,127,.35); box-shadow: 0 10px 40px rgba(0,0,0,.28); ' +
        'font: 15px/1.45 -apple-system, "Helvetica Neue", "Segoe UI", Roboto, sans-serif; -webkit-text-size-adjust: 100%; }' +
        '.m-abbr-list h2 { font-size: 1em; margin: 0 0 8px; display: flex; justify-content: space-between; align-items: baseline; }' +
        '.m-abbr-list h2 button { all: unset; cursor: pointer; font-weight: 600; font-size: .9em; color: #2a6478; }' +
        '.m-abbr-list .m-abbr-row { display: block; padding: 6px 0; border-top: 1px solid rgba(127,127,127,.2); color: inherit; text-decoration: none; cursor: pointer; -webkit-tap-highlight-color: transparent; }' +
        '.m-abbr-list .m-abbr-row b { margin-right: .5em; }' +
        '.m-abbr-list .m-abbr-none { opacity: .65; margin: 6px 0 10px; }' +
        '@media (prefers-color-scheme: dark) { .m-abbr-list h2 button { color: #9ec9d8; } }';
      document.documentElement.appendChild(st);

      var pop = null;
      function close(){ if (pop) { pop.remove(); pop = null; } }
      function colours(el){
        var bs = getComputedStyle(document.body);
        var bg = bs.backgroundColor; if (!bg || bg === 'rgba(0, 0, 0, 0)' || bg === 'transparent') bg = getComputedStyle(document.documentElement).backgroundColor;
        el.style.background = (bg && bg !== 'rgba(0, 0, 0, 0)') ? bg : '#fff';
        el.style.color = bs.color;
      }
      // to the paragraph that defines it (an id of its own, if it has none: never in the text)
      function goTo(e){
        close();
        var b = e.block; if (!b || !b.isConnected) return;
        if (!b.id) b.id = 'm-abbr-def-' + order.indexOf(e.s);
        if (window.luntaMarkJump) { try { window.luntaMarkJump(); } catch (x) {} }
        if (location.hash === '#' + b.id) b.scrollIntoView({ block: 'center' });
        else location.hash = b.id;
      }
      function btn(label, fn){
        var a = document.createElement('a'); a.className = 'm-cite-btn'; a.textContent = label; a.setAttribute('href', '#');
        a.addEventListener('click', function(ev){ ev.preventDefault(); ev.stopPropagation(); fn(); });
        return a;
      }
      function place(rect){
        document.documentElement.appendChild(pop);
        var vw = window.innerWidth, vh = window.innerHeight;
        var ins = window.luntaPagedInsets ? window.luntaPagedInsets() : null;
        var minTop = ins ? Math.max(8, ins[0] - 14) : 8, maxBottom = vh - (ins ? Math.max(8, ins[1] - 22) : 8);
        var w = pop.offsetWidth, h = pop.offsetHeight;
        var left = Math.max(8, Math.min(vw - w - 8, rect.left + rect.width / 2 - w / 2));
        var top = (rect.bottom + 8 + h < maxBottom || rect.top < (minTop + maxBottom) / 2) ? rect.bottom + 8 : rect.top - h - 8;
        pop.style.left = left + 'px'; pop.style.top = Math.max(minTop, Math.min(maxBottom - h, top)) + 'px';
      }
      function openCard(e, rect, inDefinition){
        close();
        pop = document.createElement('div'); pop.className = 'm-cite m-abbr-card'; colours(pop);
        var p = document.createElement('div');
        var s = document.createElement('span'); s.className = 'm-abbr-s'; s.textContent = e.s;
        p.appendChild(s); p.appendChild(document.createTextNode(e.long));
        pop.appendChild(p);
        var n = document.createElement('div'); n.className = 'm-abbr-n';
        n.textContent = e.count === 1 ? 'Used once in this paper' : 'Used ' + e.count + ' times in this paper';
        pop.appendChild(n);
        var acts = document.createElement('div'); acts.className = 'm-cite-actions';
        if (!inDefinition) acts.appendChild(btn('Show Where It\u2019s Defined', function(){ goTo(e); }));
        acts.appendChild(btn('All Abbreviations', function(){ window.luntaShowGlossary(); }));
        pop.appendChild(acts);
        place(rect);
      }

      // the list of all of them, alphabetically; a row goes to its definition
      window.luntaShowGlossary = function(){
        close();
        pop = document.createElement('div'); pop.className = 'm-abbr-list'; colours(pop);
        pop.setAttribute('role', 'dialog'); pop.setAttribute('aria-label', 'Abbreviations');
        var h = document.createElement('h2'); h.appendChild(document.createTextNode('Abbreviations'));
        var x = document.createElement('button'); x.textContent = 'Done'; x.addEventListener('click', function(ev){ ev.stopPropagation(); close(); });
        h.appendChild(x); pop.appendChild(h);
        var keys = order.slice().sort(function(a, b){ return a.toLowerCase() < b.toLowerCase() ? -1 : a.toLowerCase() > b.toLowerCase() ? 1 : 0; });
        if (!keys.length) {
          var none = document.createElement('p'); none.className = 'm-abbr-none';
          none.textContent = 'This paper doesn\u2019t define any abbreviations in brackets.';
          pop.appendChild(none);
        }
        keys.forEach(function(k){
          var e = dict[k];
          var row = document.createElement('a'); row.className = 'm-abbr-row'; row.setAttribute('href', '#');
          var b = document.createElement('b'); b.textContent = e.s; row.appendChild(b);
          row.appendChild(document.createTextNode(e.long));
          row.addEventListener('click', function(ev){ ev.preventDefault(); ev.stopPropagation(); goTo(e); });
          pop.appendChild(row);
        });
        document.documentElement.appendChild(pop);
      };
      // for the apps: [{ abbreviation, meaning, uses }] as JSON
      window.luntaGlossary = function(){
        return JSON.stringify(order.map(function(k){ var e = dict[k]; return { abbreviation: e.s, meaning: e.long, uses: e.count }; }));
      };

      function caretAt(ev){
        if (document.caretRangeFromPoint) { var r = document.caretRangeFromPoint(ev.clientX, ev.clientY); if (r) return { node: r.startContainer, offset: r.startOffset }; }
        if (document.caretPositionFromPoint) { var p = document.caretPositionFromPoint(ev.clientX, ev.clientY); if (p) return { node: p.offsetNode, offset: p.offset }; }
        return null;
      }
      // the abbreviation under the tap, if any: { e, start, end, node }
      function tapped(ev){
        var c = caretAt(ev);
        if (!c || !c.node || c.node.nodeType !== 3 || skipped(c.node.parentNode)) return null;
        var d = c.node.data || '', i = c.offset, a = i, b = i;
        while (a > 0 && WORD.test(d.charAt(a - 1))) a--;
        while (b < d.length && WORD.test(d.charAt(b))) b++;
        var word = d.slice(a, b);
        if (!word) return null;
        // the whole word, without a plural s; else the part of "DA-glia" under the finger
        var tries = [[a, b]];
        if (/s$/.test(word)) tries.push([a, b - 1]);
        var parts = word.split('-'), off = a;
        parts.forEach(function(p){ if (p && i >= off && i <= off + p.length) { tries.push([off, off + p.length]); if (/s$/.test(p)) tries.push([off, off + p.length - 1]); } off += p.length + 1; });
        for (var k = 0; k < tries.length; k++) {
          var w = d.slice(tries[k][0], tries[k][1]);
          if (dict.hasOwnProperty(w)) return { e: dict[w], start: tries[k][0], end: tries[k][1], node: c.node };
        }
        return null;
      }

      document.addEventListener('click', function(ev){
        if (pop && pop.contains(ev.target)) return;
        var wasOpen = !!pop;
        close();
        var sel = window.getSelection && window.getSelection();
        if (!(sel && !sel.isCollapsed) && !document.body.classList.contains('listening') && !(ev.target.closest && ev.target.closest('a[href], .m-cite-mark, .m-cite-ay, sup'))) {
          var t = order.length ? tapped(ev) : null;
          if (t) {
            ev.preventDefault(); ev.stopPropagation();
            var r = document.createRange(); r.setStart(t.node, t.start); r.setEnd(t.node, t.end);
            var block = t.node.parentNode && t.node.parentNode.closest ? t.node.parentNode.closest(BLOCKS) : null;
            var before = (t.node.data || '').slice(Math.max(0, t.start - 1), t.start), after = (t.node.data || '').slice(t.end, t.end + 1);
            openCard(t.e, r.getBoundingClientRect(), block === t.e.block && before === '(' && after === ')');
            return;
          }
        }
        if (wasOpen) { ev.preventDefault(); ev.stopPropagation(); }
      }, true);
      window.addEventListener('scroll', close, { passive: true });
      window.addEventListener('resize', close);
      document.addEventListener('keydown', function(ev){ if (ev.key === 'Escape') close(); });
      window.luntaBuildGlossary = build;
      if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', build);
      else build();
    })();
    """#
}
