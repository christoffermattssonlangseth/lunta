import Foundation

/// Tapping a citation ("[12]", "Smith et al., 2020") shows the reference in a small card next to
/// it instead of jumping to the reference list: the reference, "Open paper" (its DOI), "Add to
/// Lunta" (or open it, if it's already in the library) and "Show in References". Tapping outside,
/// scrolling or Esc closes it, and the reader stays where it was.
///
/// The card is attached to <html>, outside <body>, so it never becomes part of the page text that
/// highlights and reading positions are counted in. "Add to Lunta" is a lunta://cite?doi=… link
/// (?arxiv=…, or ?ref=<the reference's text> without either: the app looks its DOI up), handled by
/// the app (`ExternalLinks.onLunta`), which reports back with `luntaCiteDone(text, link)`. The add is
/// the app's, not the card's: the card can be closed, another opened and added from, while it goes
/// on; the answer goes to that reference (by its link), and the card says so when it opens again.
extension ReaderAssets {
    static let citationJS = #"""
    (function(){
      if (window.__luntaCite) return; window.__luntaCite = true;
      var st = document.createElement('style');
      st.textContent = '.m-cite { position: fixed; z-index: 2147483000; max-width: min(30em, 92vw); max-height: 45vh; overflow: auto; ' +
        'padding: 12px 14px 10px; border-radius: 12px; border: 1px solid rgba(127,127,127,.35); box-shadow: 0 10px 30px rgba(0,0,0,.22); ' +
        'font: 15px/1.45 -apple-system, "Helvetica Neue", sans-serif; -webkit-text-size-adjust: 100%; }' +
        '.m-cite-ref { margin: 0 0 10px; overflow-wrap: anywhere; }' +
        '.m-cite-ref[data-num]::before { content: attr(data-num); font-weight: 600; margin-right: .4em; font-variant-numeric: tabular-nums; opacity: .7; }' +
        '.m-cite-ref a { color: inherit; text-decoration: none; pointer-events: none; }' +
        '.m-cite-actions { display: flex; flex-wrap: wrap; gap: 8px; }' +
        '.m-cite-btn { font: 600 13px -apple-system, "Helvetica Neue", sans-serif; padding: 5px 10px; border-radius: 8px; text-decoration: none; ' +
        'color: #2a6478; background: rgba(42,100,120,.10); -webkit-tap-highlight-color: transparent; }' +
        '.m-cite-sep { border-top: 1px solid rgba(127,127,127,.25); margin: 10px 0; } ' +
        '@media (prefers-color-scheme: dark) { .m-cite { box-shadow: 0 10px 30px rgba(0,0,0,.6); } .m-cite-btn { color: #9ec9d8; background: rgba(158,201,216,.14); } }' +
        // footnotes (a PDF's, an arXiv paper's): the marker, the notes at the chapter's end, margin notes
        'a.fnref { vertical-align: super; font-size: .72em; line-height: 0; text-decoration: none; color: #2a6478; }' +
        '.footnotes { margin-top: 1.6em; padding-top: .5em; border-top: 1px solid rgba(127,127,127,.35); font-size: .85em; }' +
        '.footnotes::before { content: "Notes"; display: block; font: 600 .8em -apple-system, "Helvetica Neue", sans-serif; letter-spacing: .05em; text-transform: uppercase; opacity: .6; margin-bottom: .4em; }' +
        'aside.footnote p { margin: 0 0 .45em; } aside.footnote > p > a:first-child, aside.footnote .fn-label { text-decoration: none; font-weight: 600; }' +
        'aside.sidenote { font-size: .8em; opacity: .72; margin: .1em 0 .8em 1.2em; padding-left: .6em; border-left: 2px solid rgba(127,127,127,.35); } aside.sidenote p { margin: 0; }' +
        '@media (prefers-color-scheme: dark) { a.fnref { color: #9ec9d8; } }' +
        // citations (luntaMarkCitations): the numbers underlined, the commas and dashes between them not
        '.m-cite-mark, a.m-cite-a { color: #2a6478; text-decoration: none; cursor: pointer; -webkit-tap-highlight-color: rgba(42,100,120,.18); }' +
        '.m-cite-num { text-decoration: underline; text-decoration-color: rgba(42,100,120,.45); text-decoration-thickness: 1px; text-underline-offset: 1px; }' +
        '@media (prefers-color-scheme: dark) { .m-cite-mark, a.m-cite-a { color: #9ec9d8; } .m-cite-num { text-decoration-color: rgba(158,201,216,.45); } }' +
        'html[data-theme="paper"] .m-cite-mark, html[data-theme="paper"] a.m-cite-a { color: #8a4a1c; } html[data-theme="paper"] .m-cite-num { text-decoration-color: rgba(138,74,28,.45); }' +
        'html[data-theme="quiet"] .m-cite-mark, html[data-theme="quiet"] a.m-cite-a { color: #a9c7cf; }';
      document.documentElement.appendChild(st);

      var pop = null, pending = null;   // the card; the Add button pressed last
      // what the card knows about the library: DOIs and arXiv numbers in it (from the app), and how
      // "Add to Lunta" went for references added since the page opened (by the reference's key)
      var inLib = {}, known = {}, adding = {};
      window.luntaSetLibrary = function(ids){ inLib = {}; (ids || []).forEach(function(k){ inLib[String(k).toLowerCase()] = true; }); };

      // A book read chapter by chapter (ChapterReader.swift): its reference list is in another
      // part. The app hands that part's page over (`href`: its file), parsed here but never shown,
      // so citations in this chapter still find their references (also the References list,
      // References.swift: window.luntaShelf). Not in the page: none of its text is this page's.
      window.luntaSetShelf = function(xhtml, href){
        var d = null;
        try {
          d = new DOMParser().parseFromString(xhtml, 'application/xhtml+xml');
          if (!d || !d.body || d.querySelector('parsererror')) d = null;
        } catch (x) { d = null; }
        window.luntaShelf = d ? { doc: d, href: href || '' } : null;
        window.luntaMarkCitations();
      };
      function shelf(){ return window.luntaShelf ? window.luntaShelf.doc : null; }
      function byId(id){ var s = shelf(); return document.getElementById(id) || (s ? s.getElementById(id) : null); }

      // the reference a link points to, if it points into the reference list
      function refTarget(a){
        var h = a.getAttribute('href') || '', i = h.indexOf('#');
        if (i < 0) return null;
        var id = h.slice(i + 1); try { id = decodeURIComponent(id); } catch (x) {}
        if (!id) return null;
        var t = byId(id); if (!t) return null;
        if (t.closest('figure, table, .table-wrap, h1, h2, h3, h4')) return null;
        var inRefs = !!t.closest('ol.refs, ol.references, ul.references, .ref-list, .references, .bibliography, #references, .ltx_bibliography, .ltx_biblist');
        if (!inRefs) {
          var sec = t.closest('section');
          var hd = sec && sec.querySelector('h1, h2, h3');
          inRefs = !!(hd && /^\s*(references|bibliography|literature cited|works cited|references and notes)\b/i.test(hd.textContent));
        }
        return inRefs ? (t.closest('li') || t) : null;
      }

      // A footnote a link points to: an <aside role="doc-footnote"> (reading views made from a PDF or
      // an arXiv page), a note of a JATS paper's notes (ol.notes, div.notes); null for anything else
      // and for the note's own link back to its marker
      var NOTE = '[role="doc-footnote"], [role="doc-endnote"], aside.footnote, li.footnote, div.notes, ol.notes';
      function noteTarget(a){
        var h = a.getAttribute('href') || '', i = h.indexOf('#');
        if (i < 0) return null;
        var id = h.slice(i + 1); try { id = decodeURIComponent(id); } catch (x) {}
        if (!id) return null;
        var t = byId(id); if (!t || !t.closest) return null;
        var n = t.closest(NOTE);
        if (n && n.matches('ol.notes')) n = t.closest('li');
        if (!n && (a.getAttribute('role') === 'doc-noteref' || /(^|\s)fnref(\s|$)/.test(a.getAttribute('class') || ''))) n = t;
        if (!n || n.contains(a)) return null;
        return n;
      }

      // A reference without the publisher's link buttons: bioRxiv/HighWire pages put "↵" (back to
      // the text), "OpenUrl", "CrossRef", "PubMed", "Abstract/FREE Full Text", "Google Scholar"
      // links in each entry, kept as text by "Use this page's full text"; and the "[3]." label.
      var LINK_LABEL = /^\s*(↵|↩|\^|↑|OpenUrl|CrossRef|Crossref|PubMed|Medline|MEDLINE|PMC|PubMed Central|PMC free article|Google Scholar|Web of Science|Scopus|Abstract|Full Text|FREE Full Text|Abstract\/FREE Full Text|Article|CAS|ADS|ISI|View Article|Find this author on (Google Scholar|PubMed))\s*$/i;
      function cleaned(el){
        var c = el.cloneNode(true);
        c.querySelectorAll('a').forEach(function(a){
          var href = a.getAttribute('href') || '';
          if (LINK_LABEL.test(a.textContent || '') || /^#|#xref-|\.xhtml#xref/.test(href) && /^\s*[↵↩^↑]?\s*$/.test(a.textContent || '')) a.remove();
        });
        // the entry's own label at its start ("[3].", "3.") when the list numbers it already
        (function first(node){
          for (var i = 0; i < node.childNodes.length; i++) {
            var n = node.childNodes[i];
            if (n.nodeType === 3) {
              if (!(n.data || '').trim()) continue;
              n.data = n.data.replace(/^\s*\[\d+\]\.?\s*|^\s*\d+\.\s+/, '');
              return true;
            }
            if (n.nodeType === 1 && first(n)) return true;
          }
          return false;
        })(c);
        // the next entry's number at its end, in a list cut one line late (see shifted)
        if (el.luntaNextLabel) (function last(node){
          for (var i = node.childNodes.length - 1; i >= 0; i--) {
            var n = node.childNodes[i];
            if (n.nodeType === 3) {
              if (!(n.data || '').trim()) continue;
              n.data = n.data.replace(/\s+\[?\d{1,3}[\].)]?\s*$/, '');
              return true;
            }
            if (n.nodeType === 1 && last(n)) return true;
          }
          return false;
        })(c);
        return c;
      }

      function doiOf(el){
        var a = el.querySelector('a[href*="doi.org/"]');
        if (a) { var m = a.getAttribute('href').match(/doi\.org\/(10\.[^\s?#]+)/i); if (m) { try { return decodeURIComponent(m[1]); } catch (x) { return m[1]; } } }
        // HighWire's CrossRef button: /lookup/external-ref?access_num=10.…&link_type=DOI
        var cr = el.querySelector('a[href*="link_type=DOI"]');
        if (cr) { var m3 = cr.getAttribute('href').match(/access_num=(10\.[^&]+)/); if (m3) { try { return decodeURIComponent(m3[1]); } catch (x) { return m3[1]; } } }
        var m2 = (el.textContent || '').match(/\b(10\.\d{4,9}\/[^\s"<>]+)/);
        return m2 ? m2[1].replace(/[.,;)\]]+$/, '') : '';
      }

      // numbers in a citation: "1,2", "11–13", "3, 5-7" (ranges spelled out); null if it isn't one
      function citeNumbers(t){
        t = plainDigits(t);
        if (!/^\s*\d{1,3}(\s*[,;–—\-]\s*\d{1,3})*\s*$/.test(t)) return null;
        var out = [];
        t.replace(/(\d{1,3})(?:\s*[–—\-]\s*(\d{1,3}))?/g, function(_, x, y){
          var a = +x, b = y ? +y : a;
          if (b < a || b - a > 60) b = a;
          for (var n = a; n <= b; n++) out.push(n);
        });
        return out.length ? out : null;
      }
      // the number under the click in a citation's text (by character offset), else the first
      function numberAt(t, off){
        var re = /\d{1,3}/g, m, first = null;
        while ((m = re.exec(t))) { if (first === null) first = +m[0]; if (off != null && off >= m.index && off <= m.index + m[0].length) return +m[0]; }
        return first;
      }
      // reference n of the paper's numbered list: the entry printed "n." / "[n]" / "n ", else the n-th
      // the numbered list's entries, from all its parts: a list the PDF broke with a box or a figure
      // between its entries (as Nature's "Outstanding questions") comes as several lists
      function refItems(){
        var LISTS = 'ol.refs, ol.references, ul.references';
        var lists = document.querySelectorAll(LISTS);
        if (!lists.length && shelf()) lists = shelf().querySelectorAll(LISTS);
        var items = [];
        Array.prototype.forEach.call(lists, function(list){
          Array.prototype.forEach.call(list.children || [], function(x){ if (x.tagName && x.tagName.toLowerCase() === 'li') items.push(x); });
        });
        return lists.length ? items : null;
      }
      function refNumbered(n){
        var items = refItems();
        if (!items) return null;
        if (shifted(items)) {
          var it = items[n] || null;
          if (it && n < items.length - 1) it.luntaNextLabel = n + 1;
          return it;
        }
        var labelled = false;
        for (var i = 0; i < items.length; i++) {
          var m = (items[i].textContent || '').match(/^\s*\[?(\d{1,3})[\].)]?\s/);
          if (m) { labelled = true; if (+m[1] === n) return items[i]; }
        }
        return !labelled && items[n - 1] ? items[n - 1] : null;
      }
      // a list cut one line late by an older converter (a Word PDF's "1.<tab>Valletta M, …"): the
      // first entry only "1.", each other one ending with the next one's number ("… doi:10.…/x 2.");
      // entry n is then the (n+1)-th, without that number
      function shifted(items){
        if (items.length < 3 || !/^\s*\[?1[\].)]?\s*$/.test(items[0].textContent || '')) return false;
        var ok = 0;
        for (var i = 1; i < items.length - 1; i++) {
          var m = (items[i].textContent || '').match(/\s\[?(\d{1,3})[\].)]?\s*$/);
          if (m && +m[1] === i + 1) ok++;
        }
        return ok * 2 >= items.length - 2;
      }
      // superscript digits kept as characters ("x.¹", "MRI,²˒³") and the raised or full-width
      // commas and minus signs some typesetters put between them, as plain "2,3" / "3-5"
      var SUPD = '⁰¹²³⁴⁵⁶⁷⁸⁹';
      function plainDigits(t){
        return (t || '').replace(/[⁰¹²³⁴⁵⁶⁷⁸⁹]/g, function(c){ return String(SUPD.indexOf(c)); })
          .replace(/[˒‚，⸴]/g, ',').replace(/[⁻‐‑‒−]/g, '-');
      }
      // how many references the numbered list has (its highest printed label, else its entries); 0: none
      function refCount(){
        var items = refItems();
        if (!items) return 0;
        if (shifted(items)) return items.length - 1;
        var max = 0;
        items.forEach(function(li){ var m = (li.textContent || '').match(/^\s*\[?(\d{1,3})[\].)]?\s/); if (m && +m[1] > max) max = +m[1]; });
        return max || items.length;
      }

      // ---- citations that look like citations: every number of a superscript "1", "2,3", "2,4,5",
      // "3–5", "1,3–5" (linked or not), of a "[2,3]" / "[2–5]" in the text and of superscript digits
      // ("edge.²˒⁴˒⁵") in the paper's colour, underlined, the commas and dashes not; and tappable on
      // iPhone and iPad (cursor: pointer: iOS sends taps only to what looks clickable). Only in a
      // paper with a numbered reference list, and only numbers it has; not "10³", "cm²", "x²", a
      // byline's "Smith 1,2" or anything in the reference list, figures, tables, headings or math.
      // Spans around the numbers only: the page's text (highlights' offsets) stays as it was.
      var CITE_SKIP = 'ol.refs, ol.references, ul.references, .references, .ref-list, .bibliography, figure, table, .table-wrap, h1, h2, h3, h4, h5, h6, nav, math, code, pre, header, .authors, .affiliations, .m-cite, .m-cite-mark, title, script, style';
      var BLOCK = /^(p|li|div|td|th|dd|dt|section|article|blockquote|figcaption|aside|body|html)$/i;
      function charBefore(el){
        for (var n = el; n && n.parentNode; ) {
          for (var p = n.previousSibling; p; p = p.previousSibling) { var t = p.textContent || ''; if (t.length) return t; }
          n = n.parentNode;
          if (!n.nodeName || BLOCK.test(n.nodeName)) return '';
        }
        return '';
      }
      function charAfter(el){
        for (var n = el; n && n.parentNode; ) {
          for (var p = n.nextSibling; p; p = p.nextSibling) { var t = p.textContent || ''; if (t.length) return t; }
          n = n.parentNode;
          if (!n.nodeName || BLOCK.test(n.nodeName)) return '';
        }
        return '';
      }
      // what comes before a citation: a word of three or more letters (not "x²", "cm²"), a short
      // common word ("it⁸,⁹", "in¹²"), or a punctuation mark; not a digit ("10³"), a space
      // ("Smith 1,2"), or nothing. A group ("8,9", "10–15") may follow any word: units and
      // variables take one exponent, not a list or a range.
      var SHORT_WORDS = /^(it|is|as|in|of|to|we|by|on|or|at|an|be|so|us|up|do|if|no|he|me|my|ii|iv|vi|al)$/i;
      function citeAfter(before, text){
        var c = before.charAt(before.length - 1);
        if (!c) return false;
        if (/[.,;:!?)\]”’"'%]/.test(c)) return true;
        var run = before.match(/[A-Za-zÀ-ɏͰ-Ͽ]+$/);
        if (!run) return false;
        if (run[0].length >= 3 || SHORT_WORDS.test(run[0])) return true;
        var ns = text ? citeNumbers(String(text).replace(/[()\[\]]/g, '')) : null;
        return !!ns && ns.length > 1 && run[0].length >= 2;
      }
      // A raised number the paper set as a superscript (a <sup>, not a superscript digit in the text)
      // is also a citation after a name with digits or hyphens ("PAX8⁴²", "SLC6A3", "IL-17", "UNI2-h",
      // "HEST-1k", "E-MTAB-1980"), after "H&E", and with a space before it after a lowercase word, an
      // abbreviation or a bracket ("in the liver ¹⁶⁻¹⁸", "VHL ¹²⁶", "(Fig. 3h) ³¹"). Still not after a
      // number ("10³"), a unit ("cm²", "mm³"), a letter alone ("x²", "R²") or a name in a byline
      // ("Ransohoff ¹˒²", its affiliations).
      var UNIT_POW = /^(?:[a-zµ]{0,2}m|[a-z]{0,2}l|[a-z]?g|s)[23]$/;
      function citeAfterSup(before, text){
        if (citeAfter(before, text)) return true;
        var b = before.replace(/[ \u00a0]+$/, '');
        if (!b) return false;
        if (b.length < before.length) {
          var w = (b.match(/\S+$/) || [''])[0];
          if (/[)\]]$/.test(w)) return true;
          return /^[a-z]{3,}[.,;:]?$/.test(w) || /^[A-Z]{2,}[0-9]*$/.test(w);
        }
        var tok = (b.match(/\S+$/) || [''])[0].replace(/^[(\[“‘"']+/, '');
        if (/^[A-Za-z][A-Za-z0-9]*(?:-[A-Za-z0-9]+)+$/.test(tok) && tok.length >= 4 && /[A-Za-z]{2}|[0-9]/.test(tok)) return true;
        if (/^[A-Za-z][A-Za-z0-9]*[0-9]$/.test(tok) && tok.length >= 3 && (tok.match(/[A-Za-z]/g) || []).length >= 2 && !UNIT_POW.test(tok)) return true;
        return /^[A-Z]+&[A-Z]+$/.test(tok);
      }
      function citeOk(t, max){
        var ns = citeNumbers(t.replace(/[()\[\]]/g, ''));
        return !!ns && ns.every(function(n){ return n >= 1 && n <= max; });
      }
      // the numbers of a citation's text nodes in spans
      function markNumbers(el){
        var texts = [];
        (function walk(n){ n.childNodes.forEach(function(k){ if (k.nodeType === 3) texts.push(k); else if (k.nodeType === 1) walk(k); }); })(el);
        texts.forEach(function(tn){
          var d = tn.data || '', re = /[0-9⁰¹²³⁴⁵⁶⁷⁸⁹]+/g, m, last = 0;
          if (!re.test(d)) return;
          re.lastIndex = 0;
          var f = document.createDocumentFragment();
          while ((m = re.exec(d))) {
            if (m.index > last) f.appendChild(document.createTextNode(d.slice(last, m.index)));
            var s = document.createElement('span'); s.className = 'm-cite-num'; s.appendChild(document.createTextNode(m[0]));
            f.appendChild(s); last = m.index + m[0].length;
          }
          if (last < d.length) f.appendChild(document.createTextNode(d.slice(last)));
          tn.parentNode.replaceChild(f, tn);
        });
      }
      function skipped(el){ return !!(el.closest && el.closest(CITE_SKIP)); }
      var UNI = /[⁰¹²³⁴⁵⁶⁷⁸⁹]+(?:\s?[˒,‚⁻–—\-]\s?[⁰¹²³⁴⁵⁶⁷⁸⁹]+)*/g;
      var BRACKET = /\[(\d{1,3}(?:\s*[,;–—\-]\s*\d{1,3})*)\]/g;
      var PAREN = /\((\d{1,3}(?:\s*[,;–—\-]\s*\d{1,3})*)\)/g;
      // A "(1,2)" glued to what comes before it is a citation (Vancouver style without a space:
      // "communications(1,2)", "(scRNA-seq)(3)", "seqFISH+(9)", "functions.(14)"): after a word of
      // three or more letters, a ")", "]", "+", "." or ",". Not with a space before ("(1) we…", an
      // enumeration), after a digit ("2(3)"), a short word or symbol ("f(2)", "Cu(2)"), a function
      // ("log(2)"), "Fig.", "Table", "Eq.", "step", "Theorem" and the like, and not glued to what follows.
      var PAREN_NOT = /(?:^|[^A-Za-z])(fig|figs|figure|figures|table|tables|tab|eq|eqs|equation|equations|formula|step|steps|stage|phase|section|sections|sec|chapter|panel|panels|appendix|supplementary|lemma|theorem|proposition|corollary|definition|condition|criterion|sin|cos|tan|log|ln|exp|max|min|sqrt|det|lim|arg|mod|var|cov|prob|poly)\.?$/i;
      function citeParen(before, after){
        if (/^[A-Za-zÀ-ɏͰ-Ͽ0-9]/.test(after || '')) return false;
        var w = /[.,]$/.test(before) ? before.slice(0, -1) : before;
        var c = w.charAt(w.length - 1);
        if (!c || PAREN_NOT.test(w)) return false;
        if (/[)\]+]/.test(c)) return true;
        // a word: three letters or more, not right after a digit ("10kDa(2)")
        var run = w.match(/[A-Za-zÀ-ɏͰ-Ͽ]+$/);
        return !!run && run[0].length >= 3 && !/\d$/.test(w.slice(0, w.length - run[0].length));
      }
      window.luntaMarkCitations = function(){
        var max = refCount();
        if (max) markNumbered(max);
        markAuthorYear();
      };
      function markNumbered(max){
        var root = document.body || document.documentElement;
        root.querySelectorAll('sup').forEach(function(sup){
          if (sup.classList.contains('m-cite-mark') || skipped(sup)) return;
          var t = sup.textContent || '';
          if (!citeOk(t, max)) return;
          var outer = sup.closest('a'), inner = sup.querySelectorAll('a');
          var links = (outer ? [outer] : []).concat(Array.prototype.slice.call(inner));
          // linked: only links into the reference list (a footnote's marker is a note, not a citation)
          if (links.length && !links.every(function(a){ return a.getAttribute('href') && refTarget(a); })) return;
          if (!links.length && !citeAfterSup(charBefore(sup), t)) return;
          sup.classList.add('m-cite-mark');
          links.forEach(function(a){ a.classList.add('m-cite-a'); });
          markNumbers(sup);
        });
        // "[2,3]" and superscript digits in the text
        var texts = [];
        (function walk(n){
          n.childNodes.forEach(function(k){
            if (k.nodeType === 3) { if (/[\[(⁰¹²³⁴⁵⁶⁷⁸⁹]/.test(k.data || '')) texts.push(k); }
            else if (k.nodeType === 1 && !/^(a|sup|sub)$/i.test(k.nodeName) && !(k.matches && k.matches(CITE_SKIP))) walk(k);
          });
        })(root);
        texts.forEach(function(tn){
          var d = tn.data || '', hits = [], m;
          BRACKET.lastIndex = 0;
          while ((m = BRACKET.exec(d))) if (citeOk(m[1], max)) hits.push([m.index, m[0].length]);
          UNI.lastIndex = 0;
          while ((m = UNI.exec(d))) {
            var before = d.slice(0, m.index) || charBefore(tn);
            if (citeOk(m[0], max) && citeAfter(before, m[0])) hits.push([m.index, m[0].length]);
          }
          PAREN.lastIndex = 0;
          while ((m = PAREN.exec(d))) {
            var pb = d.slice(0, m.index) || charBefore(tn), end = m.index + m[0].length;
            var pa = end < d.length ? d.slice(end) : charAfter(tn);
            if (citeOk(m[1], max) && citeParen(pb, pa)) hits.push([m.index, m[0].length]);
          }
          if (!hits.length) return;
          hits.sort(function(a, b){ return a[0] - b[0]; });
          var f = document.createDocumentFragment(), last = 0;
          hits.forEach(function(h){
            if (h[0] < last) return;
            if (h[0] > last) f.appendChild(document.createTextNode(d.slice(last, h[0])));
            var s = document.createElement('span'); s.className = 'm-cite-mark';
            s.appendChild(document.createTextNode(d.slice(h[0], h[0] + h[1])));
            markNumbers(s);
            f.appendChild(s); last = h[0] + h[1];
          });
          if (last < d.length) f.appendChild(document.createTextNode(d.slice(last)));
          tn.parentNode.replaceChild(f, tn);
        });
      }
      // ---- author–year citations marked alike: "(Smith et al., 2020)", "(Smith and Jones, 2019;
      // Lee et al., 2021a, 2021b)", "(e.g., Smith et al. 2020)", "(see Smith 2020, p. 12)", "Smith et
      // al. (2020)", "Smith & Jones (2019)", "de Boer et al., 2019", "Garcia Pombo, 2021": the names
      // and each year in the paper's colour and underlined (not the brackets, commas, semicolons or
      // "e.g."); a tap on a year opens the card with its reference, on the names with every year's.
      // Only when the first author's surname and the year, with its letter, are those of an entry of
      // the reference list ("Smith and Jones": the second author's too); not a plain year ("in 2020"),
      // a name without a reference, links, the reference list, tables, headings, math or code
      // (captions yes). Spans around the names and years only: the page's text stays as it was.
      var ayGroups = [];                 // the references of each marked name or year (data-ay)
      var AY_SKIP = CITE_SKIP.replace('figure, ', '');
      var SP = '[ \\u00a0]';
      var NAMEW = '(?:(?:van|von|de|der|den|di|da|du|del|della|la|le|dos|das|ten|ter|el|al|zu|vom)' + SP + '+|(?:[dD]|[aA]l|[eE]l)[\'’\\-])*' +
        '\\p{Lu}[\\p{L}\\p{M}\'’\\-]*[\\p{L}\\p{M}]';
      var SURNAME = NAMEW + '(?:' + SP + '+' + NAMEW + '){0,3}';
      var ETAL = ',?' + SP + '+et\\.?' + SP + '*al(?:ii|ia)?\\.?(?:[\'’]s)?';
      var AND = ',?' + SP + '+(?:and|&)' + SP + '+|' + SP + '*&' + SP + '*';
      var YEAR = '(?:1[6-9]\\d\\d|20\\d\\d)[a-z]?(?![\\p{L}\\p{M}\\d])';
      var YEARS = YEAR + '(?:' + SP + '*,' + SP + '*(?:' + YEAR + '|[a-z](?![\\p{L}\\p{M}\\d])))*';
      var SEP = '(?:' + SP + '*,' + SP + '*|' + SP + '+)\\(?' + SP + '*|' + SP + '*\\(' + SP + '*';
      var AY = new RegExp('(^|[^\\p{L}\\p{M}\\d])(' + SURNAME + ')(' + ETAL + '|(?:' + AND + ')(' + SURNAME + '))?(' + SEP + ')(' + YEARS + ')', 'gu');
      var NOT_NAME = /^(january|february|march|april|may|june|july|august|september|october|november|december|jan|feb|mar|apr|jun|jul|aug|sep|sept|oct|nov|dec|figure|figures|fig|figs|table|tables|supplementary|version|release|in|on|since|from|by|until|before|after|during|summer|winter|spring|autumn|fall|year|years)$/;
      var INITIALS = /^(?:\p{Lu}\.?[\-‐]?){1,4}\.?$/u;
      function foldName(t){ return fold(t).replace(/[’]/g, "'").replace(/\s+/g, ' ').trim(); }
      // a reference's author, as a surname or a full name: "Abascal F", "Garcia Pombo J", "J. Smith",
      // "Smith, J. A." (the initials apart), "Laurens van der Maaten" → its name without initials
      function nameOf(piece){
        var w = piece.trim().split(/\s+/).filter(Boolean);
        while (w.length > 1 && INITIALS.test(w[w.length - 1])) w.pop();
        while (w.length > 1 && INITIALS.test(w[0])) w.shift();
        return foldName(w.join(' '));
      }
      // the reference list's entries by year: their authors' names (the first, the second, how many) and the year's letter
      function ayIndex(entries){
        var byYear = {}, n = 0;
        entries.forEach(function(el){
          var t = (el.textContent || '').replace(/^\s*(\[\d+\]\.?|\d+\.)\s*/, '');
          var y = t.match(/(^|[^\d])((?:1[6-9]|20)\d\d)([a-z]?)(?![\p{L}\d])/u);
          if (!y) return;
          var a = t.slice(0, y.index + y[1].length).slice(0, 400);
          var etal = a.search(/\bet\.?\s?al\b/);
          if (etal >= 0) a = a.slice(0, etal);
          // the names end before the title when the year comes after it: "Crook ZR, Housman D.
          // Huntington's disease…", "Sevda Ogut and Kim Lee. A study. Journal, 2023." (not at
          // "Smith, J. A., & Jones" or "Andrew H. Song, …")
          var dot = a.search(/(?:\p{Ll}{2}|(?:^|\s)\p{Lu}{1,3})\.\s+(?=\p{Lu}[\p{L}'’\-]*[\s:]+(?!and\b|&)[\p{L}\d])|\p{Ll}{2}\.\s/u);
          if (dot >= 0) a = a.slice(0, a.indexOf('.', dot));
          a = a.replace(/[\s(.,:;]+$/, '');
          if (a.length < 2) return;
          var pieces = (a.indexOf(';') >= 0 ? a.split(';') : a.split(/,|\s(?:and|&)\s|&/))
            .map(function(p){ return p.replace(/^\s*(?:and|&)\s+/, '').trim(); })
            .filter(function(p){ return p && !p.split(/\s+/).every(function(w){ return INITIALS.test(w); }); });
          if (!pieces.length) return;
          var names = pieces.map(nameOf);
          var e = { el: el, names: names, many: etal >= 0 || names.length >= 3, suffix: y[3] || '' };
          (byYear[y[2]] = byYear[y[2]] || []).push(e); n++;
        });
        return n ? byYear : null;
      }
      function sameName(n, c){ return !!n && (n === c || (n.length > c.length && n.slice(-(c.length + 1)) === ' ' + c)); }
      function prefer(xs, f){ var ys = xs.filter(f); return ys.length ? ys : xs; }
      // the references of "Smith et al." / "Smith and Jones" / "Smith" with a year ("2020", "2020a")
      function ayRefs(index, first, kind, second, year, suffix){
        var cands = (index[year] || []).filter(function(e){ return sameName(e.names[0], first); });
        if (kind === 'and') cands = cands.filter(function(e){ return sameName(e.names[1], second); });
        if (kind === 'etal') cands = prefer(cands, function(e){ return e.many; });
        else if (kind === 'and') cands = prefer(cands, function(e){ return e.names.length === 2 && !e.many; });
        else cands = prefer(cands, function(e){ return e.names.length === 1 && !e.many; });
        if (suffix) cands = cands.filter(function(e){ return e.suffix === suffix; });
        else cands = prefer(cands, function(e){ return !e.suffix; });
        return cands.map(function(e){ return e.el; });
      }
      // the page's text as runs of text nodes (one per paragraph, broken at links, superscripts and
      // anything skipped), each with its text and where each node starts in it
      function ayRuns(root, entrySet){
        var runs = [], cur = null;
        (function walk(n){
          n.childNodes.forEach(function(k){
            if (k.nodeType === 3) {
              if (!cur) { cur = { nodes: [], starts: [], text: '' }; runs.push(cur); }
              cur.nodes.push(k); cur.starts.push(cur.text.length); cur.text += k.data || '';
            } else if (k.nodeType === 1) {
              if (/^(a|sup|sub|br|script|style)$/i.test(k.nodeName) || (k.matches && k.matches(AY_SKIP)) || entrySet.has(k)) { cur = null; return; }
              if (BLOCK.test(k.nodeName)) { cur = null; walk(k); cur = null; } else walk(k);
            }
          });
        })(root);
        return runs;
      }
      function markAuthorYear(){
        var entries = refEntries(), index = ayIndex(entries);
        if (!index) return;
        var entrySet = new Set(entries);
        var root = document.body || document.documentElement;
        ayRuns(root, entrySet).forEach(function(run){
          var d = run.text, segs = [], m;
          if (!/(?:1[6-9]|20)\d\d/.test(d)) return;
          AY.lastIndex = 0;
          while ((m = AY.exec(d))) {
            var at = m.index + m[1].length;          // where the names start
            var retry = at + 1;
            var kind = m[3] ? (m[4] ? 'and' : 'etal') : 'one';
            var second = m[4] ? foldName(m[4]) : '';
            // the years: "2020", "2019, 2020", "2021a, 2021b", "2021a,b"
            var ys = [], yre = /((?:1[6-9]|20)\d\d)([a-z]?)|([a-z])/g, ym, y0 = at + m[2].length + (m[3] || '').length + m[5].length;
            while ((ym = yre.exec(m[6]))) {
              if (ym[3]) { var prev = ys[ys.length - 1]; if (!prev || !prev.suffix) break; ys.push({ year: prev.year, suffix: ym[3], at: y0 + ym.index, len: 1 }); }
              else ys.push({ year: ym[1], suffix: ym[2], at: y0 + ym.index, len: ym[0].length });
            }
            // the surname: the longest end of the capitalised words before the year that is a
            // reference's first author ("In Smith et al." → "Smith")
            var words = m[2].split(new RegExp(SP + '+')), found = null, start = at, offs = [], o = 0;
            words.forEach(function(w){ var i = m[2].indexOf(w, o); offs.push(i); o = i + w.length; });
            for (var w = 0; w < words.length && !found; w++) {
              var first = foldName(m[2].slice(offs[w]));
              if (kind === 'one' && NOT_NAME.test(first) && m[5].indexOf(',') < 0) continue;     // "in May 2020", not "(May, 2020)"
              var hit = ys.map(function(y){ return ayRefs(index, first, kind, second, y.year, y.suffix); });
              if (hit.some(function(r){ return r.length; })) { found = hit; start = at + offs[w]; }
            }
            // one name: "Smith (2020)", else only inside brackets: "(see Smith 2020, p. 12)", "(Smith, 2020)"
            if (found && kind === 'one' && m[5].indexOf('(') < 0) {
              var before = d.slice(0, start);
              if (before.lastIndexOf('(') <= before.lastIndexOf(')')) found = null;
            }
            if (!found) { AY.lastIndex = retry; continue; }
            var all = [];
            found.forEach(function(r){ r.forEach(function(el){ if (all.indexOf(el) < 0) all.push(el); }); });
            var namesEnd = at + m[2].length + (m[3] || '').length, lastEnd = namesEnd;
            ayGroups.push(all);
            segs.push([start, namesEnd, ayGroups.length - 1]);
            ys.forEach(function(y, i){
              if (!found[i].length) return;
              ayGroups.push(found[i]);
              segs.push([y.at, y.at + y.len, ayGroups.length - 1]);
              lastEnd = y.at + y.len;
            });
            AY.lastIndex = lastEnd;
          }
          if (!segs.length) return;
          // each text node of the run with its pieces of names and years in spans
          run.nodes.forEach(function(tn, i){
            var s0 = run.starts[i], s1 = s0 + (tn.data || '').length;
            var mine = segs.filter(function(s){ return s[0] < s1 && s[1] > s0; });
            if (!mine.length) return;
            var t = tn.data, f = document.createDocumentFragment(), last = 0;
            mine.forEach(function(s){
              var a = Math.max(s[0], s0) - s0, b = Math.min(s[1], s1) - s0;
              if (a > last) f.appendChild(document.createTextNode(t.slice(last, a)));
              var sp = document.createElement('span'); sp.className = 'm-cite-mark m-cite-ay m-cite-num';
              sp.setAttribute('data-ay', String(s[2]));
              sp.appendChild(document.createTextNode(t.slice(a, b)));
              f.appendChild(sp); last = b;
            });
            if (last < t.length) f.appendChild(document.createTextNode(t.slice(last)));
            tn.parentNode.replaceChild(f, tn);
          });
        });
      }
      // A linked citation's whole group: "[1-3]" with links on 1 and 3, a superscript "11–13": the
      // references of all its numbers, found from the clicked one's place in the list
      function group(a, ref){
        var n0 = +plainDigits((a.textContent || '').trim());
        if (!(n0 > 0)) return [ref];
        var ctx = null, sup = a.closest('sup');
        if (sup) ctx = sup.textContent || '';
        else {
          // the text around the link, within its brackets
          var par = a.parentNode, before = '', after = '', seen = false;
          (par ? par.childNodes : []).forEach(function(k){
            if (k === a || (k.contains && k.contains(a))) { seen = true; return; }
            var t = k.textContent || ''; if (seen) after += t; else before += t;
          });
          var l = before.lastIndexOf('['), r = after.indexOf(']');
          if (l < 0 || r < 0 || before.length - l > 40 || r > 40) return [ref];
          ctx = before.slice(l + 1) + a.textContent + after.slice(0, r);
        }
        var ns = citeNumbers(ctx.replace(/[()\[\]]/g, ''));
        if (!ns || ns.length < 2 || ns.indexOf(n0) < 0) return [ref];
        var li = ref.closest ? (ref.closest('li') || ref) : ref, list = li.parentNode;
        if (!list) return [ref];
        var items = Array.prototype.filter.call(list.children || [], function(x){ return x.tagName && x.tagName.toLowerCase() === 'li'; });
        var at = items.indexOf(li);
        if (at < 0) return [ref];
        var out = ns.map(function(n){ return items[at + (n - n0)]; }).filter(Boolean);
        return out.length ? out : [ref];
      }
      // ---- author–year citations: "(Jaume et al., 2024)", "(Smith and Jones, 2019; Lee, 2020a)",
      // "Jaume et al. (2024)" — matched to the reference list by the first author's surname and year
      function fold(t){ return (t || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase(); }
      // the reference list's entries: its list items, else the paragraphs under a References heading
      function refEntries(){
        var out = entriesIn(document);
        return out.length || !shelf() ? out : entriesIn(shelf());
      }
      function entriesIn(document){
        var hs = Array.prototype.filter.call(document.querySelectorAll('h1, h2, h3'), function(h){
          return /^\s*(references|bibliography|literature cited|works cited|references and notes)\b/i.test(h.textContent || ''); });
        var out = [];
        hs.forEach(function(h){
          var sec = h.closest('section');
          var scope = sec || h.parentNode;
          if (!scope) return;
          Array.prototype.forEach.call(scope.querySelectorAll('li, p'), function(e){
            if (e.closest('figure, table') || (e.tagName.toLowerCase() === 'p' && e.closest('li'))) return;
            if ((e.textContent || '').length > 20) out.push(e);
          });
        });
        if (!out.length) Array.prototype.forEach.call(document.querySelectorAll('ol.refs, ol.references, ul.references'), function(l){
          Array.prototype.forEach.call(l.children || [], function(e){ if (e.tagName && e.tagName.toLowerCase() === 'li') out.push(e); });
        });
        return out;
      }
      function refByAuthor(entries, surname, year){
        var who = fold(surname), y = year.replace(/[a-z]$/, ''), best = null;
        for (var i = 0; i < entries.length; i++) {
          var t = entries[i].textContent || '', ft = fold(t).replace(/^\s*(\[\d+\]|\d+\.)\s*/, '');
          if (t.indexOf(y) < 0) continue;
          // the first author: up to the first comma, or "and", in the entry's first words
          var first = ft.slice(0, 80).split(/,| and | & |\(/)[0];
          var re = new RegExp('(^|[^a-z])' + who.replace(/[^a-z]/g, '.') + '([^a-z]|$)');
          if (re.test(first)) { if (t.indexOf(year) >= 0) return entries[i]; best = best || entries[i]; }
        }
        return best;
      }
      function authorYear(c){
        // the paragraph's text around the click (its citations marked split it into several nodes)
        var blk = c.node.parentNode, base = 0, d = '';
        while (blk && blk.parentNode && !BLOCK.test(blk.nodeName || '')) blk = blk.parentNode;
        if (blk) (function walk(n){ n.childNodes.forEach(function(k){ if (k === c.node) base = d.length; if (k.nodeType === 3) d += k.data || ''; else if (k.nodeType === 1) walk(k); }); })(blk);
        else d = c.node.data || '';
        var o = base + c.offset;
        var l = d.lastIndexOf('(', o), r = d.indexOf(')', Math.max(o - 1, 0));
        if (l < 0 || r < 0 || r < l || r - l > 200 || o < l || o > r + 1) return null;
        var inner = d.slice(l + 1, r), YEAR = /((?:1[89]|20)\d\d[a-z]?)/;
        var parts = [];
        if (/^\s*(?:1[89]|20)\d\d[a-z]?\s*$/.test(inner)) {
          // narrative: "Jaume et al. (2024)", "Smith and Jones (2019)"
          var before = d.slice(Math.max(0, l - 60), l), m = before.match(/([A-Z][A-Za-z\u00C0-\u024F'\-]+)(?:\s+et\s+al\.?|\s+(?:and|&)\s+[A-Z][A-Za-z\u00C0-\u024F'\-]+)?\s*$/);
          if (m) parts.push([m[1], inner.trim()]);
        } else {
          inner.split(/;/).forEach(function(p){
            var m = p.match(/([A-Z][A-Za-z\u00C0-\u024F'\-]+)(?:\s+et\s+al\.?|\s+(?:and|&)\s+[A-Z][A-Za-z\u00C0-\u024F'\-]+)?,?\s+(?:e\.g\.,?\s*)?((?:1[89]|20)\d\d[a-z]?)/);
            if (m) parts.push([m[1], m[2]]);
          });
        }
        if (!parts.length) return null;
        var p0 = c.node.parentNode;
        if (p0 && p0.closest && p0.closest('ol.refs, ol.references, .references, figure, table')) return null;
        var entries = refEntries();
        if (!entries.length) return null;
        var refs = [];
        parts.forEach(function(pt){ var e = refByAuthor(entries, pt[0], pt[1]); if (e && refs.indexOf(e) < 0) refs.push(e); });
        if (!refs.length) return null;
        var len = (c.node.data || '').length;
        var range = document.createRange(); range.setStart(c.node, Math.max(0, Math.min(len, l - base))); range.setEnd(c.node, Math.max(0, Math.min(len, r + 1 - base)));
        return { anchor: { getBoundingClientRect: function(){ return range.getBoundingClientRect(); } }, ref: refs };
      }
      function caretAt(ev){
        if (document.caretRangeFromPoint) { var r = document.caretRangeFromPoint(ev.clientX, ev.clientY); if (r) return { node: r.startContainer, offset: r.startOffset }; }
        if (document.caretPositionFromPoint) { var p = document.caretPositionFromPoint(ev.clientX, ev.clientY); if (p) return { node: p.offsetNode, offset: p.offset }; }
        return null;
      }
      function plainCitation(ev){
        var t = ev.target;
        var ay = t && t.closest && t.closest('.m-cite-ay');
        if (ay) { var g = ayGroups[+ay.getAttribute('data-ay')]; return g && g.length ? { anchor: ay, ref: g } : null; }
        var sup = t && t.closest && t.closest('sup, .m-cite-mark');
        var c = caretAt(ev);
        if (sup && !sup.closest('ol.refs, ol.references, .references, figure, table')) {
          var txt = sup.textContent || '';
          if (!citeNumbers(txt.replace(/[()\[\]]/g, ''))) return null;
          var off = null;
          if (c && c.node && sup.contains(c.node)) {
            // the offset within the superscript's text
            off = 0; var found = false;
            (function walk(n){ for (var i = 0; i < n.childNodes.length && !found; i++) { var k = n.childNodes[i];
              if (k === c.node) { off += c.offset; found = true; } else if (k.nodeType === 3) off += (k.data || '').length; else walk(k); } })(sup);
            if (!found) off = null;
          }
          var all = citeNumbers(txt.replace(/[()\[\]]/g, '')).map(refNumbered).filter(Boolean);
          return all.length ? { anchor: sup, ref: all } : null;
        }
        // "[1-3]" in running text; else an author–year citation
        if (!c || !c.node || c.node.nodeType !== 3) return null;
        var ay = authorYear(c);
        if (ay) return ay;
        var d = c.node.data || '', o = c.offset;
        var l = d.lastIndexOf('[', o), r = d.indexOf(']', Math.max(o - 1, 0));
        if (l < 0 || r < 0 || r < l || r - l > 40 || o < l || o > r + 1) return null;
        var inner = d.slice(l + 1, r);
        if (!citeNumbers(inner)) return null;
        var p = c.node.parentNode;
        if (p && p.closest && p.closest('ol.refs, ol.references, .references, figure, table')) return null;
        var ref2 = citeNumbers(inner).map(refNumbered).filter(Boolean);
        if (!ref2.length) return null;
        var range = document.createRange(); range.setStart(c.node, l); range.setEnd(c.node, r + 1);
        return { anchor: { numbered: true, getBoundingClientRect: function(){ return range.getBoundingClientRect(); } }, ref: ref2 };
      }

      // the number a reference has in a numbered list (an ol shown with numbers), or null
      // the reference's number: its own label ("12. …", "[12] …", which the card leaves out of the
      // text), else its place in a list shown with numbers; null for an unnumbered (author–year) list
      function refListNumber(ref){
        if (!ref) return null;
        var own = (ref.textContent || '').match(/^\s*\[?(\d{1,4})[\].)]?\s/);
        if (own) return +own[1];
        var li = ref.closest ? ref.closest('li') : null; if (!li) return null;
        var ol = li.parentNode;
        if (!ol || !ol.tagName || ol.tagName.toLowerCase() !== 'ol') return null;
        var items = Array.prototype.filter.call(ol.children || [], function(x){ return x.tagName && x.tagName.toLowerCase() === 'li'; });
        var i = items.indexOf(li); if (i < 0) return null;
        // a list cut one line late: the first entry is only "1.", each label at the end of the entry before
        var late = items.length > 1 && /^\s*\[?\d{1,4}[\].)]?\s*$/.test(items[0].textContent || '');
        if (late) return i >= 1 ? i : null;
        var st = ''; try { st = getComputedStyle(ol).listStyleType || ''; } catch (x) {}
        if (st === 'none' || /list-style(-type)?\s*:\s*none/.test(ol.getAttribute('style') || '')) return null;
        return (parseInt(ol.getAttribute('start') || '1', 10) || 1) + i;
      }
      function close(){ if (pop) { pop.remove(); pop = null; } }
      // the key of the reference a lunta://cite link is for (as lunta() makes them)
      function keyOfLink(link){
        var m = /[?&](doi|arxiv|ref)=([^&#]*)/.exec(String(link || ''));
        if (!m) return null;
        var v = m[2]; try { v = decodeURIComponent(v); } catch (x) {}
        return m[1] === 'doi' ? 'doi:' + v.toLowerCase() : m[1] === 'arxiv' ? 'arxiv:' + v : 'ref:' + v.slice(0, 160);
      }
      // The app's answer to "Add to Lunta": for the reference its link is for (the card open may be
      // another one's by now, or none), else (an app that doesn't say) the button pressed last.
      // Not added: the button says why, and tapping it tries again.
      window.luntaCiteDone = function(text, link){
        var k = link ? keyOfLink(link) : null, b = null;
        if (pop && k) pop.querySelectorAll('.m-cite-lunta').forEach(function(x){ if (!b && x.getAttribute('data-key') === k) b = x; });
        if (pop && !link) { b = (pending && pop.contains(pending)) ? pending : pop.querySelector('.m-cite-lunta'); k = b && b.getAttribute('data-key'); }
        if (!link && !b && pending) k = pending.getAttribute('data-key');
        var ok = !/couldn|nothing|fail|error/i.test(text);
        if (k) { delete adding[k]; if (ok) known[k] = text; }
        if (!b) return;
        if (ok) { b.textContent = text; b.removeAttribute('href'); } else b.textContent = text + ' · Try again';
      };
      // pressed: the app adds it (or looks it up first); the card may be closed meanwhile
      function pressed(b, label){
        pending = b;
        var k = b.getAttribute('data-key');
        if (label !== 'Opening…' && k) adding[k] = label;
        setTimeout(function(){ if (pop && b.getAttribute('href')) b.textContent = label; }, 0);
      }

      // the card: one reference, or each reference of a citation like "11–13" / "[1-3]" in turn
      function open(a, refs){
        close();
        if (!refs.length) refs = [refs];
        refs = refs.slice(0, 12);
        // numbers in the card only for a citation that is a number in the text ("[2]", "1–3"), not
        // for one by author and year, even when the References list is numbered (bioRxiv's pages)
        var numbered = !!(a && (a.numbered || citeNumbers((a.textContent || '').replace(/[()\[\]]/g, ''))));
        pop = document.createElement('div'); pop.className = 'm-cite';
        var bs = getComputedStyle(document.body);
        var bg = bs.backgroundColor; if (!bg || bg === 'rgba(0, 0, 0, 0)' || bg === 'transparent') bg = getComputedStyle(document.documentElement).backgroundColor;
        pop.style.background = (bg && bg !== 'rgba(0, 0, 0, 0)') ? bg : '#fff';
        pop.style.color = bs.color;
        function section(ref){
        var doi = doiOf(ref);
        var body = document.createElement('div'); body.className = 'm-cite-ref';
        var copy = cleaned(ref);
        copy.querySelectorAll('[id]').forEach(function(x){ x.removeAttribute('id'); });
        copy.removeAttribute && copy.removeAttribute('id');
        body.innerHTML = copy.innerHTML;
        // its number, as the References list shows it (not when the text has its own: "[12] …", "12. …")
        var num = numbered ? refListNumber(ref) : null;
        if (num != null) body.setAttribute('data-num', num + '.');   // drawn before it (not part of its text)
        pop.appendChild(body);
        var acts = document.createElement('div'); acts.className = 'm-cite-actions';
        function btn(label, href, cls){ var b = document.createElement('a'); b.className = 'm-cite-btn' + (cls ? ' ' + cls : ''); b.textContent = label; b.setAttribute('href', href); acts.appendChild(b); return b; }
        // Add to Lunta, or what is already known: added since the page opened, or in the library
        // (then it opens the paper: the app opens a paper it already has)
        function lunta(key, href, inLibrary){
          var b = btn(known[key] || adding[key] || (inLibrary ? 'In library · Open' : 'Add to Lunta'), href, 'm-cite-lunta');
          b.setAttribute('data-key', key);
          if (known[key]) b.removeAttribute('href');
          return b;
        }
        if (doi) {
          btn('Open paper', 'https://doi.org/' + doi);
          var l = lunta('doi:' + doi.toLowerCase(), 'lunta://cite?doi=' + encodeURIComponent(doi), inLib[doi.toLowerCase()]);
          l.addEventListener('click', function(){ pressed(l, /In library/.test(l.textContent) ? 'Opening…' : 'Adding…'); });
        }
        else {
          // no DOI: an arXiv number, else a search for the reference
          var ax = (ref.textContent || '').match(/arXiv:\s*(\d{4}\.\d{4,5})(v\d+)?/i);
          if (ax) {
            btn('Open paper', 'https://arxiv.org/abs/' + ax[1]);
            var la = lunta('arxiv:' + ax[1], 'lunta://cite?arxiv=' + ax[1], inLib['arxiv:' + ax[1]] || inLib['10.48550/arxiv.' + ax[1]]);
            la.addEventListener('click', function(){ pressed(la, 'Adding…'); });
          } else {
            // neither: the app looks the reference up (Crossref's bibliographic search) and adds what it finds
            var full = (copy.textContent || '').replace(/\s+/g, ' ').trim();
            var lr = lunta('ref:' + full.slice(0, 160), 'lunta://cite?ref=' + encodeURIComponent(full.slice(0, 600)), false);
            lr.addEventListener('click', function(){ pressed(lr, 'Looking it up…'); });
            btn('Search', 'https://scholar.google.com/scholar?q=' + encodeURIComponent(full.slice(0, 200)));
          }
        }
        var go = btn('Show in References', '#');
        go.addEventListener('click', function(ev){
          ev.preventDefault(); ev.stopPropagation(); close();
          if (ref.ownerDocument !== document && window.luntaShelf) {
            // in the reference list's own chapter: the app opens it at this reference
            var at = window.luntaReferenceIndex ? window.luntaReferenceIndex(ref) : -1;
            window.location.href = window.luntaShelf.href + (at >= 0 ? '#lunta-ref-' + at : (ref.id ? '#' + ref.id : ''));
          }
          else if (ref.id) location.hash = ref.id; else ref.scrollIntoView({ block: 'center' });
        });
        pop.appendChild(acts);
        }
        refs.forEach(function(ref, k){ if (k) { var hr = document.createElement('div'); hr.className = 'm-cite-sep'; pop.appendChild(hr); } section(ref); });
        place(a);
      }

      // the card for a footnote: the note's text and "Show in Notes"
      function openNote(a, note){
        close();
        pop = document.createElement('div'); pop.className = 'm-cite m-note';
        var bs = getComputedStyle(document.body);
        var bg = bs.backgroundColor; if (!bg || bg === 'rgba(0, 0, 0, 0)' || bg === 'transparent') bg = getComputedStyle(document.documentElement).backgroundColor;
        pop.style.background = (bg && bg !== 'rgba(0, 0, 0, 0)') ? bg : '#fff';
        pop.style.color = bs.color;
        var body = document.createElement('div'); body.className = 'm-cite-ref';
        var copy = note.cloneNode(true);
        copy.querySelectorAll('[id]').forEach(function(x){ x.removeAttribute('id'); });
        // (not its label leading back to the marker)
        copy.querySelectorAll('a[href^="#fnref"], .fn-label').forEach(function(x){ x.remove(); });
        body.innerHTML = copy.innerHTML;
        pop.appendChild(body);
        var acts = document.createElement('div'); acts.className = 'm-cite-actions';
        var go = document.createElement('a'); go.className = 'm-cite-btn'; go.textContent = 'Show in Notes'; go.setAttribute('href', '#');
        go.addEventListener('click', function(ev){
          ev.preventDefault(); ev.stopPropagation(); close();
          if (note.ownerDocument !== document && window.luntaShelf) window.location.href = window.luntaShelf.href + (note.id ? '#' + note.id : '');
          else if (note.id) location.hash = note.id; else note.scrollIntoView({ block: 'center' });
        });
        acts.appendChild(go);
        pop.appendChild(acts);
        place(a);
      }

      // outside <body>: never part of the page text; below the anchor, or above it near the bottom.
      // In pages the page fills the screen under the bars (and the banner): the card keeps out of
      // them (above a citation low on the page, its first lines were under the toolbar)
      function place(a){
        document.documentElement.appendChild(pop);
        var r = a.getBoundingClientRect(), vw = window.innerWidth, vh = window.innerHeight;
        var ins = window.luntaPagedInsets ? window.luntaPagedInsets() : null;
        var minTop = ins ? Math.max(8, ins[0] - 14) : 8, maxBottom = vh - (ins ? Math.max(8, ins[1] - 22) : 8);
        var w = pop.offsetWidth, h = pop.offsetHeight;
        var left = Math.max(8, Math.min(vw - w - 8, r.left + r.width / 2 - w / 2));
        var top = (r.bottom + 8 + h < maxBottom || r.top < (minTop + maxBottom) / 2) ? r.bottom + 8 : r.top - h - 8;
        pop.style.left = left + 'px'; pop.style.top = Math.max(minTop, Math.min(maxBottom - h, top)) + 'px';
      }

      document.addEventListener('click', function(ev){
        if (pop && pop.contains(ev.target)) return;            // the card's own buttons
        var wasOpen = !!pop;
        close();
        var a = ev.target.closest && ev.target.closest('a[href]');
        var sel = window.getSelection();
        var note = a && !document.body.classList.contains('listening') ? noteTarget(a) : null;
        if (note && !(sel && !sel.isCollapsed)) { ev.preventDefault(); ev.stopPropagation(); openNote(a, note); return; }
        var ref = a && !document.body.classList.contains('listening') ? refTarget(a) : null;
        if (ref && !(sel && !sel.isCollapsed)) { ev.preventDefault(); ev.stopPropagation(); open(a, group(a, ref)); return; }
        // a citation that isn't a link (reading views made from a PDF): a superscript "1,2" / "11–13"
        // or "[1-3]" in the text, when the paper has a numbered reference list
        if (!a && !(sel && !sel.isCollapsed) && !document.body.classList.contains('listening')) {
          var pc = plainCitation(ev);
          if (pc) { ev.preventDefault(); ev.stopPropagation(); open(pc.anchor, pc.ref); return; }
        }
        // a tap that only closed the card does nothing else (no page turn, no highlight menu)
        if (wasOpen) { ev.preventDefault(); ev.stopPropagation(); }
      }, true);
      window.addEventListener('scroll', close, { passive: true });
      window.addEventListener('resize', close);
      document.addEventListener('keydown', function(ev){ if (ev.key === 'Escape') close(); });
      if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', window.luntaMarkCitations);
      else window.luntaMarkCitations();
    })();
    """#
}
