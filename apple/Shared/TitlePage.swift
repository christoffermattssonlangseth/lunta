import Foundation
import WebKit
import LuntaCore

// The reading view's title page with the library's current details (issue #4, part 4). The
// title, authors, journal, date and DOI are written into the reading view when it is made, so a
// correction in the library didn't reach it. titlePageJS shows the current ones when a paper
// opens, in the page only: the stored reading view is never changed. Highlights and reading
// places are anchored by the page's text (quote, prefix and suffix, and a character offset that
// counts every text node), so the written words stay in the page, hidden, and the current ones are
// drawn from attributes (CSS content, as the Summary card's are), which add no text: every
// offset is what it was. ReaderController.showTitlePage gives it the details (TitlePageDetails).

extension ReaderAssets {
    static let titlePageJS = #"""
    (function(){
      if (window.luntaTitlePage) return;
      // The title page shows the library's details as they are now (a corrected title, authors,
      // journal, date or DOI), not those written into the reading view when it was made. The reading
      // view itself is never changed, and neither is the page's text: highlights, reading places,
      // find and Listen all count the page's text nodes, so the written words stay in the page,
      // hidden (.m-tp-was), and the current ones are drawn from attributes (CSS content, like the
      // summary and figure cards), which add no text. Every offset is what it was before.
      var st = document.createElement('style');
      st.textContent =
        '.m-tp-was { display: none !important; }' +
        '.m-tp::before { content: attr(data-t); }';
      document.documentElement.appendChild(st);

      var FIELDS = ['title', 'authors', 'journal', 'doi'];
      var TAG = { title: 'h1', authors: 'p', journal: 'p', doi: 'p' };
      function squash(s){ return String(s == null ? '' : s).replace(/\s+/g, ' ').trim(); }
      // "doi:10.1/x", "https://doi.org/10.1/x", "10.1/xdoi:" -> "10.1/x" (as the converters clean it)
      function cleanDOI(d){
        d = squash(d);
        for (var i = 0; i < 3; i++) d = d.replace(/^(doi:\s*|https?:\/\/(dx\.)?doi\.org\/)/i, '');
        return d.replace(/(doi:)+$/i, '').trim();
      }
      // The title page the converters write (core/src/convert/epub.rs title_page, EPUB.swift
      // titlePage): <section class="titlepage"> that starts with <h1 class="title">, then
      // p.authors, p.journal (<em>journal</em> · date), p.doi. Nothing else is taken for it (a book's
      // <p class="titlepage"> lines, a title page of the paper's own): those pages stay as they are.
      function page(){
        var list = document.querySelectorAll('section.titlepage');
        for (var i = 0; i < list.length; i++) {
          var f = list[i].firstElementChild;
          if (f && f.localName === 'h1' && f.classList.contains('title')) return list[i];
        }
        return null;
      }
      function fieldOf(s, f){
        for (var c = s.firstElementChild; c; c = c.nextElementSibling)
          if (c.localName === TAG[f] && c.classList.contains(f)) return c;
        return null;
      }
      // the journal line as written: "<em>Journal</em> · 2024"
      function writtenJournal(e){ var em = e && e.querySelector('em'); return em ? squash(em.textContent) : ''; }
      function writtenDate(e){
        if (!e) return '';
        var t = squash(e.textContent), j = writtenJournal(e);
        if (j && t.indexOf(j) === 0) t = t.slice(j.length);
        return squash(t.replace(/^\s*\u00B7\s*/, ''));
      }
      // an empty element whose words are drawn by the stylesheet
      function drawn(tag, t, cls){
        var g = document.createElement(tag);
        g.setAttribute('class', 'm-tp' + (cls ? ' ' + cls : ''));
        g.setAttribute('data-t', t);
        return g;
      }
      // the title page as written again: the hidden words back in their places, the drawn ones gone
      function restore(s){
        var shown = s.querySelectorAll('[data-lunta-tp]');
        for (var i = 0; i < shown.length; i++) {
          var e = shown[i];
          if (e.getAttribute('data-lunta-tp') === 'added') { e.parentNode.removeChild(e); continue; }
          var kids = Array.prototype.slice.call(e.childNodes);
          for (var k = 0; k < kids.length; k++) {
            var c = kids[k];
            if (c.nodeType !== 1) continue;
            if (c.classList.contains('m-tp-was')) { while (c.firstChild) e.insertBefore(c.firstChild, c); e.removeChild(c); }
            else if (c.classList.contains('m-tp')) e.removeChild(c);
          }
          e.removeAttribute('data-lunta-tp');
          e.removeAttribute('data-lunta-say');
        }
        s.removeAttribute('data-lunta-tp-now');
      }
      // {title, authors: [...], journal, date, doi}: the library's details. An empty one leaves what is
      // written. '' or {} puts the title page back as written. True if the page has a title page.
      window.luntaTitlePage = function(json){
        var s = page(); if (!s) return false;
        var d;
        try { d = typeof json === 'string' ? (json ? JSON.parse(json) : {}) : (json || {}); } catch (x) { return false; }
        var key = JSON.stringify(d);
        if (s.getAttribute('data-lunta-tp-now') === key) return true;   // already showing these
        restore(s);
        var el = {};
        FIELDS.forEach(function(f){ el[f] = fieldOf(s, f); });
        var h = window.webkit && window.webkit.messageHandlers, tappable = !!(h && h.ann);
        var any = false;
        // one line: the written element with its words hidden, or a new one after the line before it
        function show(f, say, fill){
          var e = el[f];
          if (e) {
            var w = document.createElement('span');
            w.setAttribute('class', 'm-tp-was');
            while (e.firstChild) w.appendChild(e.firstChild);
            e.appendChild(w);
            e.setAttribute('data-lunta-tp', 'shown');
          } else {
            e = document.createElement(TAG[f]);
            e.setAttribute('class', f);
            e.setAttribute('data-lunta-tp', 'added');
            var prev = null;
            for (var i = FIELDS.indexOf(f) - 1; i >= 0 && !prev; i--) prev = el[FIELDS[i]];
            s.insertBefore(e, prev ? prev.nextSibling : s.firstChild);
            el[f] = e;
          }
          // what Listen reads for it (CloudLibrary.swift narrationJS)
          e.setAttribute('data-lunta-say', say);
          fill(e);
          any = true;
        }

        var title = squash(d.title);
        if (title && title !== squash(el.title.textContent))
          show('title', title, function(e){ e.appendChild(drawn('span', title)); });

        var au = (Array.isArray(d.authors) ? d.authors : []).map(squash).filter(Boolean);
        if (au.length && au.join(', ') !== squash(el.authors && el.authors.textContent))
          show('authors', au.join(', '), function(e){
            au.forEach(function(n, i){
              if (i) e.appendChild(drawn('span', ', '));
              // each name tappable, as the written ones are (Highlights.swift authorNames)
              var a = drawn('span', n, tappable ? 'lunta-author' : '');
              if (tappable) a.setAttribute('role', 'button');
              e.appendChild(a);
            });
          });

        // the journal and the date share a line; with only one of them known, the other as written
        if (squash(d.journal) || squash(d.date)) {
          var j = squash(d.journal) || writtenJournal(el.journal), dt = squash(d.date) || writtenDate(el.journal);
          var line = [j, dt].filter(Boolean).join(' \u00B7 ');
          if (line !== squash(el.journal && el.journal.textContent))
            show('journal', line, function(e){
              if (j) e.appendChild(drawn('em', j));
              if (j && dt) e.appendChild(drawn('span', ' \u00B7 '));
              if (dt) e.appendChild(drawn('span', dt));
            });
        }

        var doi = cleanDOI(d.doi);
        if (doi && doi.toLowerCase() !== cleanDOI(el.doi && el.doi.textContent).toLowerCase())
          show('doi', 'doi:' + doi, function(e){
            var a = drawn('a', 'doi:' + doi);
            a.setAttribute('href', 'https://doi.org/' + doi);
            e.appendChild(a);
          });

        if (any) s.setAttribute('data-lunta-tp-now', key);
        return true;
      };
    })();
    """#
}

extension ReaderController {
    /// Shows the paper's current details on the reading view's title page (titlePageJS); called
    /// with every drawing of the highlights, so it follows the page as it loads. A page without
    /// the converters' title page (a book's part, an older or imported reading view) stays as it is.
    func showTitlePage() {
        guard let m = model?.paper(paperID)?.meta,
              let json = TitlePageDetails.json(title: m.title, authors: m.authors, journal: m.journal, date: m.date, doi: m.doi)
        else { return }
        webView?.evaluateJavaScript("window.luntaTitlePage && luntaTitlePage(\(json))")
    }
}
