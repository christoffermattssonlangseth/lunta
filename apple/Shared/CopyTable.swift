import Foundation

/// Copy Table: tapping a table in the reading view shows "Copy Table" above it; that puts the
/// table on the clipboard for a spreadsheet: tab-separated text (Numbers, Excel and Google Sheets
/// paste it into cells) and the table as HTML (Excel and Numbers keep the header row), with the
/// caption above it and the table's notes (units, abbreviations, statistics) below.
///
/// Merged cells are repeated into every cell they cover, so each row has all its columns and a
/// pasted table sorts and filters as it should. Line breaks and tabs inside a cell become spaces.
///
/// Like the citation card, the button is attached to <html>, outside <body>: the page's text,
/// which highlights, reading positions and Listen count in, is never changed. The copy uses the
/// tap on the button (a user gesture): the page's own copy event where the browser fires one,
/// else the clipboard API.
extension ReaderAssets {
    static let copyTableJS = #"""
    (function(){
      if (window.__luntaCopyTable) return; window.__luntaCopyTable = true;
      var SKIP = '.m-cite, .m-abbr-card, .m-abbr-list, .m-copy-table';

      // the table as a grid of cell texts, merged cells repeated: [[…], …]
      function grid(table){
        var rows = [], spans = [];
        var trs = Array.prototype.filter.call(table.querySelectorAll('tr'), function(tr){ return tr.closest('table') === table; });
        trs.forEach(function(tr, r){
          var row = rows[r] || (rows[r] = []), c = 0;
          Array.prototype.forEach.call(tr.children, function(cell){
            if (!/^(TD|TH)$/.test(cell.tagName)) return;
            while (row[c] !== undefined) c++;
            var text = clean(cell.textContent);
            var rs = Math.max(1, Math.min(100, parseInt(cell.getAttribute('rowspan') || '1', 10) || 1));
            var cs = Math.max(1, Math.min(50, parseInt(cell.getAttribute('colspan') || '1', 10) || 1));
            for (var i = 0; i < rs && r + i < trs.length; i++) {
              var rr = rows[r + i] || (rows[r + i] = []);
              for (var j = 0; j < cs; j++) rr[c + j] = text;
            }
            c += cs;
          });
        });
        var width = rows.reduce(function(w, row){ return Math.max(w, row.length); }, 0);
        return rows.map(function(row){ var out = []; for (var i = 0; i < width; i++) out.push(row[i] === undefined ? '' : row[i]); return out; });
      }
      function clean(t){ return String(t || '').replace(/[\t\r\n\u00a0\u2028\u2029]+/g, ' ').replace(/\s{2,}/g, ' ').trim(); }

      // the caption and the notes of the table's box (a JATS table-wrap, a LaTeXML figure, a <caption>)
      function box(table){ return table.closest('.table-wrap, figure, .ltx_table') || null; }
      function caption(table){
        var c = table.querySelector('caption');
        if (c) return clean(c.textContent);
        var b = box(table), p = b && b.querySelector('.caption, figcaption');
        return p ? clean(p.textContent) : '';
      }
      function notes(table){
        var b = box(table), f = b && b.querySelector('.tablefoot, tfoot, .ltx_note');
        return f ? clean(f.textContent) : '';
      }

      // what goes on the clipboard: { text, html }
      function copied(table){
        var g = grid(table), cap = caption(table), foot = notes(table);
        var lines = [];
        if (cap) lines.push(cap);
        g.forEach(function(row){ lines.push(row.join('\t')); });
        if (foot) lines.push(foot);
        var esc = function(s){ return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'); };
        var th = table.querySelector('thead'), tr1 = table.querySelector('tr');
        var head = th ? th.querySelectorAll('tr').length : (tr1 && tr1.querySelector('th') ? 1 : 0);
        var html = '<table>' + (cap ? '<caption>' + esc(cap) + '</caption>' : '') +
          g.map(function(row, r){ var t = r < head ? 'th' : 'td'; return '<tr>' + row.map(function(c){ return '<' + t + '>' + esc(c) + '</' + t + '>'; }).join('') + '</tr>'; }).join('') +
          '</table>' + (foot ? '<p>' + esc(foot) + '</p>' : '');
        return { text: lines.join('\n') + '\n', html: html };
      }
      window.luntaTableText = function(table){ return copied(table); };

      function copy(data, done){
        var ok = false;
        try {
          var on = function(ev){ ev.clipboardData.setData('text/plain', data.text); ev.clipboardData.setData('text/html', data.html); ev.preventDefault(); ok = true; };
          document.addEventListener('copy', on, true);
          document.execCommand('copy');
          document.removeEventListener('copy', on, true);
        } catch (x) {}
        if (ok) return done(true);
        try {
          if (navigator.clipboard && window.ClipboardItem) {
            navigator.clipboard.write([new ClipboardItem({
              'text/plain': new Blob([data.text], { type: 'text/plain' }),
              'text/html': new Blob([data.html], { type: 'text/html' })
            })]).then(function(){ done(true); }, function(){
              navigator.clipboard.writeText(data.text).then(function(){ done(true); }, function(){ done(false); });
            });
            return;
          }
          if (navigator.clipboard) { navigator.clipboard.writeText(data.text).then(function(){ done(true); }, function(){ done(false); }); return; }
        } catch (x) {}
        done(false);
      }

      var st = document.createElement('style');
      st.textContent = '.m-copy-table { position: fixed; z-index: 2147483000; display: flex; gap: 6px; padding: 5px; border-radius: 12px; ' +
        'background: rgba(44,44,48,.92); box-shadow: 0 4px 16px rgba(0,0,0,.25); font: 600 13px -apple-system, "Helvetica Neue", "Segoe UI", Roboto, sans-serif; }' +
        '.m-copy-table button { all: unset; cursor: pointer; color: #fff; padding: 6px 12px; border-radius: 8px; -webkit-tap-highlight-color: transparent; }' +
        '.m-copy-table button:active { background: rgba(255,255,255,.14); }';
      document.documentElement.appendChild(st);

      var pill = null;
      function close(){ if (pill) { pill.remove(); pill = null; } }
      function open(table){
        close();
        pill = document.createElement('div'); pill.className = 'm-copy-table';
        var b = document.createElement('button'); b.textContent = 'Copy Table';
        b.setAttribute('aria-label', 'Copy this table for a spreadsheet');
        b.addEventListener('click', function(ev){
          ev.preventDefault(); ev.stopPropagation();
          copy(copied(table), function(ok){
            b.textContent = ok ? 'Copied' : 'Couldn\u2019t Copy';
            setTimeout(close, ok ? 900 : 1800);
          });
        });
        pill.appendChild(b);
        document.documentElement.appendChild(pill);
        // above the table where it shows, else at the top of the screen over it; never under the bars
        var r = table.getBoundingClientRect(), vw = window.innerWidth;
        var ins = window.luntaPagedInsets ? window.luntaPagedInsets() : null;
        var minTop = ins ? Math.max(8, ins[0] - 14) : 8;
        var w = pill.offsetWidth, h = pill.offsetHeight;
        var top = r.top - h - 6 >= minTop ? r.top - h - 6 : Math.max(minTop, Math.min(r.bottom - h - 6, minTop + 4));
        var left = Math.max(8, Math.min(vw - w - 8, Math.min(r.right, vw) - w));
        pill.style.left = left + 'px'; pill.style.top = top + 'px';
      }

      document.addEventListener('click', function(ev){
        if (pill && pill.contains(ev.target)) return;
        var wasOpen = !!pill;
        close();
        var t = ev.target;
        var sel = window.getSelection && window.getSelection();
        if (ev.defaultPrevented || (sel && !sel.isCollapsed) || document.body.classList.contains('listening')) return;
        if (!t.closest || t.closest('a[href], ' + SKIP)) return;
        var table = t.closest('table');
        if (table && document.body.contains(table)) {
          var g = grid(table);
          if (g.length >= 2 && g[0].length >= 2) { ev.preventDefault(); ev.stopPropagation(); open(table); return; }
        }
        if (wasOpen) { ev.preventDefault(); ev.stopPropagation(); }
      }, true);
      window.addEventListener('scroll', close, { passive: true });
      window.addEventListener('resize', close);
      document.addEventListener('keydown', function(ev){ if (ev.key === 'Escape') close(); });
    })();
    """#
}
