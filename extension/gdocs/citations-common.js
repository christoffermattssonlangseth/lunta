// Citation formatting shared by the Word add-in and the Google Docs sidebar (and tested with node:
// apple/citations-tests). A citation is a list of paper ids; numbered styles number papers by
// first appearance. Everything here is plain functions of the document's citations, what Lunta
// answers and what the document keeps of its papers; the panels only read and write documents.
var LuntaCite = (function () {
  // The styles of Lunta's core (CitationStyle), with their in-text form. Author–year styles:
  // `and` joins two authors, `sep` goes between name and year, `noYear` leaves the year out (MLA),
  // `etAl` is the number of authors from which only the first is named. Numbered styles: `open`
  // and `close` wrap the numbers, `superscript` raises them, `prefix` numbers the reference list.
  // `barePage`: a page locator without "p." ("(Smith 2020, 12)").
  var STYLES = {
    apa: { name: 'APA 7', and: '&', sep: ', ', etAl: 3 },
    harvard: { name: 'Harvard', and: 'and', sep: ', ', etAl: 4 },
    chicago: { name: 'Chicago (author-date)', and: 'and', sep: ' ', etAl: 4, serial: true, barePage: true },
    cell: { name: 'Cell', and: 'and', sep: ', ', etAl: 3 },
    mla: { name: 'MLA 9', and: 'and', noYear: true, etAl: 3, barePage: true },
    vancouver: { name: 'Vancouver', numeric: true, open: '[', close: ']' },
    ieee: { name: 'IEEE', numeric: true, open: '[', close: ']', prefix: function (n) { return '[' + n + '] '; } },
    ama: { name: 'AMA', numeric: true, superscript: true },
    nature: { name: 'Nature', numeric: true, superscript: true },
    science: { name: 'Science', numeric: true, open: '(', close: ')' },
    pnas: { name: 'PNAS', numeric: true, open: '(', close: ')' },
    acs: { name: 'ACS', numeric: true, superscript: true }
  };

  // ---- citations in documents ----
  // Word: a content control tagged "margins:<id>,<id>"; the bibliography is tagged "margins-bib".
  // Google Docs: text linked to https://margins.local/cite?ids=<id>,<id> (escaped). These names
  // are in documents people have written, so they stay.
  var TAG = 'margins:', BIB_TAG = 'margins-bib';
  var CITE_URL = 'https://margins.local/cite?ids=', BIB_URL = 'https://margins.local/bib';

  function unique(list) {
    var seen = {}, out = [];
    (list || []).forEach(function (x) {
      x = String(x == null ? '' : x).trim();
      if (x && !seen.hasOwnProperty(x)) { seen[x] = true; out.push(x); }
    });
    return out;
  }

  /** The paper ids of a citation's Word tag; null when the tag isn't a citation's. */
  function parseTag(tag) {
    if (typeof tag !== 'string' || tag.indexOf(TAG) !== 0) return null;
    return unique(tag.slice(TAG.length).split(','));
  }
  function makeTag(ids) { return TAG + unique(ids).join(','); }

  /** The paper ids of a Google Docs citation link; null when the link isn't a citation's. */
  function parseLink(url) {
    if (typeof url !== 'string' || url.indexOf(CITE_URL) !== 0) return null;
    var raw = url.slice(CITE_URL.length);
    try { raw = decodeURIComponent(raw); } catch (e) {}
    return unique(raw.split(','));
  }
  function makeLink(ids) { return CITE_URL + encodeURIComponent(unique(ids).join(',')); }

  /** Ids in order of first citation. */
  function citedIds(citations) {
    return unique([].concat.apply([], citations || []));
  }

  // ---- numbers ----

  /** "1–3,5,7": sorted, without repeats, runs of three or more as ranges. */
  function compress(nums) {
    var seen = {};
    nums = nums.filter(function (n) { if (seen[n]) return false; seen[n] = true; return true; }).sort(function (a, b) { return a - b; });
    var out = [], i = 0;
    while (i < nums.length) {
      var j = i;
      while (j + 1 < nums.length && nums[j + 1] === nums[j] + 1) j++;
      if (j - i >= 2) out.push(nums[i] + '–' + nums[j]);
      else for (var k = i; k <= j; k++) out.push(String(nums[k]));
      i = j + 1;
    }
    return out.join(',');
  }

  /** Numbers papers by first appearance in a list of citations (each a list of ids). */
  function numbering(citations) {
    var order = {}, list = [], n = 0;
    citations.forEach(function (ids) {
      ids.forEach(function (id) { if (!order.hasOwnProperty(id)) { order[id] = ++n; list.push(id); } });
    });
    return { order: order, list: list };
  }

  // ---- names ----

  var PARTICLES = ['van', 'von', 'de', 'der', 'den', 'da', 'das', 'do', 'dos', 'di', 'du', 'del', 'della', 'des', 'la', 'le', 'ten', 'ter', 'zu', 'vom'];
  /** The family name in an author's name, as the core reads it ("Ludwig van Beethoven" and
   *  "Beethoven, Ludwig van" → "van Beethoven"; a stray full stop after it dropped: "Leonard." → "Leonard"). */
  function familyOf(name) {
    name = String(name || '').trim();
    var family;
    var comma = name.indexOf(',');
    if (comma >= 0) {
      family = name.slice(0, comma).trim();
      var given = name.slice(comma + 1).split(/\s+/).filter(Boolean);
      if (PARTICLES.indexOf(family.split(/\s+/)[0]) < 0) {
        while (given.length > 1 && PARTICLES.indexOf(given[given.length - 1]) >= 0) family = given.pop() + ' ' + family;
      }
    } else {
      var parts = name.split(/\s+/).filter(Boolean);
      if (parts.length <= 1) return name;
      var start = parts.length - 1;
      while (start > 1 && PARTICLES.indexOf(parts[start - 1].toLowerCase()) >= 0) start--;
      family = parts.slice(start).join(' ');
    }
    var last = family.split(' ').pop();
    if (/^\S[a-z\u00df-\u024f'-]{3,}\.$/.test(last)) family = family.slice(0, -1);
    return family;
  }

  /** The names part of an author–year citation: "Smith", "Smith & Lee", "Smith et al." */
  function names(p, st) {
    var f = (p && p.families) || [];
    if (!f.length) return (p && p.title ? shortTitle(p.title) : 'Anonymous');
    if (f.length === 1) return f[0];
    if (f.length >= (st.etAl || 3)) return f[0] + ' et al.';
    if (f.length === 2) return f[0] + ' ' + (st.and || '&') + ' ' + f[1];
    return f.slice(0, -1).join(', ') + (st.serial ? ', ' : ' ') + (st.and || '&') + ' ' + f[f.length - 1];   // three (Harvard, Chicago)
  }

  function shortTitle(t) {
    var w = String(t).replace(/[*]/g, '').split(/\s+/).filter(Boolean);
    return w.slice(0, 3).join(' ') + (w.length > 3 ? '…' : '');
  }

  function yearOf(p) { return (p && p.year) ? String(p.year) : 'n.d.'; }

  // ---- markup: *italic* and **bold** in Lunta's entries ----
  // A "*" counts as markup only where Markdown would take it (an opening one before a letter and
  // after a space or punctuation, a closing one the other way round), so "A* search" or "p*"
  // in a title stays text.

  function isSpace(c) { return !c || /\s/.test(c); }
  function isPunct(c) { return !!c && /[!-\/:-@\[-`{-~‐-‧　-〿]/.test(c); }
  // CommonMark's flanking rules: an opening "*" is followed by a non-space, and when that is
  // punctuation it must itself follow a space or punctuation; a closing one the mirror image
  function opens(s, i, len) {
    var after = s.charAt(i + len), before = s.charAt(i - 1);
    if (isSpace(after)) return false;
    return !isPunct(after) || isSpace(before) || isPunct(before);
  }
  function closes(s, i, len) {
    var before = s.charAt(i - 1), after = s.charAt(i + len);
    if (isSpace(before)) return false;
    return !isPunct(before) || isSpace(after) || isPunct(after);
  }

  /** Splits *italic* and **bold** markup into runs [{text, italic, bold}]. */
  function runs(md) {
    md = String(md == null ? '' : md);
    // a closing "*" pairs with the nearest opening one before it, as in CommonMark
    var stack = [], pairs = [];
    for (var i = 0; i < md.length;) {
      if (md.charAt(i) !== '*') { i++; continue; }
      var j = i;
      while (md.charAt(j) === '*') j++;
      var n = j - i;
      if (n <= 2) {
        var matched = false;
        if (closes(md, i, n)) {
          for (var k = stack.length - 1; k >= 0; k--) {
            if (stack[k].len === n) { pairs.push({ open: stack[k].at, close: i, len: n }); stack.length = k; matched = true; break; }
          }
        }
        if (!matched && opens(md, i, n)) stack.push({ at: i, len: n });
      }
      i = j;
    }
    pairs.sort(function (a, b) { return a.open - b.open; });
    var out = [], pos = 0;
    pairs.forEach(function (p) {
      if (p.open < pos) return;   // inside another pair: stays text
      if (p.open > pos) out.push({ text: md.slice(pos, p.open) });
      var inner = md.slice(p.open + p.len, p.close);
      out.push(p.len === 2 ? { text: inner, bold: true } : { text: inner, italic: true });
      pos = p.close + p.len;
    });
    if (pos < md.length) out.push({ text: md.slice(pos) });
    return out.filter(function (r) { return r.text; });
  }

  function escapeHTML(s) {
    return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  /** *italic* and **bold** to HTML, everything else escaped. */
  function toHTML(md) {
    return runs(md).map(function (r) {
      var t = escapeHTML(r.text);
      return r.bold ? '<b>' + t + '</b>' : r.italic ? '<i>' + t + '</i>' : t;
    }).join('');
  }

  /** The text without markup. */
  function plain(md) {
    return runs(md).map(function (r) { return r.text; }).join('');
  }

  // ---- what a document keeps of the papers it cites ----
  // {id: {m: details (as Lunta's API gives them), f: family names, y: year, t: title, e: {style: entry},
  // c: when Lunta last confirmed these details are the library's paper (ms; see "a cited paper's version")}}
  // Fields a later Lunta adds are kept as they are (RECORD_KEYS: the ones this one writes).
  // With it, Update All still works for a paper deleted from the library, merged into another
  // (Lunta finds it again by DOI or title), cited by a co-author with another library, or when
  // Lunta isn't running (the entries of the last style used).

  function clip(s, n) { s = String(s == null ? '' : s); return s.length > n ? s.slice(0, n) : s; }

  /** A paper's details for the document, from what the API returned (also older Lunta versions). */
  function detailsOf(e) {
    var m = e.meta || { title: e.title, authors: e.authors, date: e.year ? String(e.year) : '', journal: e.journal, doi: e.doi };
    var out = {};
    Object.keys(m).forEach(function (k) {
      var v = m[k];
      if (v == null || v === '') return;
      if (k === 'authors') {
        var a = (v || []).map(function (x) { return clip(x, 300); });
        out.authors = a.length > 21 ? a.slice(0, 20).concat([a[a.length - 1]]) : a;
      } else out[k] = clip(v, 1000);
    });
    return out;
  }

  var RECORD_KEYS = ['m', 'f', 'y', 't', 'e', 'c'];

  /** The fields of `old` this version doesn't write, copied into `rec` (written by a later Lunta: kept). */
  function keepUnknown(rec, old, known) {
    if (!old || typeof old !== 'object') return rec;
    Object.keys(old).forEach(function (k) {
      if ((known || []).indexOf(k) < 0 && !rec.hasOwnProperty(k) && old[k] !== undefined) rec[k] = old[k];
    });
    return rec;
  }

  /** `confirmed`: the writer said the library's details are right (see "a cited paper's version"). */
  function record(e, style, old, confirmed) {
    var rec = {
      m: detailsOf(e),
      f: (e.families && e.families.length ? e.families : (e.authors || []).map(familyOf)).slice(0, 21),
      y: e.year ? String(e.year) : '',
      t: clip(e.title || '', 1000),
      e: {}
    };
    if (style && e.entry) rec.e[style] = clip(e.entry, 4000);
    else if (old && old.e) rec.e = old.e;
    // the library's paper, without a doubt: confirmed (once: Update All twice writes the same); the writer's word: now
    var src = e.source, plainly = !e.fromDocument && !(src && src.state && (src.state !== 'resolved' || src.how === 'switched'));
    if (confirmed) rec.c = Date.now();
    else if (old && old.c) rec.c = old.c;
    else if (plainly) rec.c = Date.now();
    return keepUnknown(rec, old, RECORD_KEYS);
  }

  /** The details to send Lunta with a request: the ones the document keeps of these ids. */
  function detailsFor(store, ids) {
    var out = {};
    (ids || []).forEach(function (id) { if (store && store[id] && store[id].m) out[id] = store[id].m; });
    return out;
  }

  // ---- what the writer adds to a cited paper (Zotero's citation dialog) ----
  // Per paper in a citation: {prefix ("see"), suffix ("for a review"), locator ("12"), label (a CSL
  // locator type, "page" when empty), mode ("" | "suppress": without the author, "(2020)" |
  // "narrative": the author in the text, "Smith (2020)")}. A citation's options: {id: options}.
  // Kept outside the paper ids, so panels from before them still read the citation: in Word in
  // the content control's title ("Citation lunta-o:<code>"), in Google Docs in named ranges over
  // the citation's text ("lunta-o:<key>:<i>:<n>:<part of the code>"); the code is base64url of
  // the JSON with short keys.

  var LOCATORS = [
    // [CSL type, short, short plural, name in the menu]
    ['page', 'p.', 'pp.', 'Page'], ['chapter', 'chap.', 'chaps.', 'Chapter'], ['section', 'sec.', 'secs.', 'Section'],
    ['figure', 'fig.', 'figs.', 'Figure'], ['table', 'tbl.', 'tbls.', 'Table'], ['paragraph', 'para.', 'paras.', 'Paragraph'],
    ['line', 'l.', 'll.', 'Line'], ['note', 'n.', 'nn.', 'Note'], ['volume', 'vol.', 'vols.', 'Volume'],
    ['equation', 'eq.', 'eqs.', 'Equation'], ['supplement', 'suppl.', 'suppls.', 'Supplement'], ['appendix', 'app.', 'apps.', 'Appendix']
  ];
  var MODES = ['', 'suppress', 'narrative'];
  var OPTS_TITLE = 'Citation', OPTS_MARK = 'lunta-o:', OPTS_CHUNK = 200;

  function locatorType(label) {
    var l = String(label || '').trim().toLowerCase();
    for (var i = 0; i < LOCATORS.length; i++) if (LOCATORS[i][0] === l) return LOCATORS[i];
    return LOCATORS[0];
  }

  /** One paper's options without empty fields; null when there is nothing. */
  function cleanOption(o) {
    if (!o || typeof o !== 'object') return null;
    var out = {}, any = false;
    ['prefix', 'suffix', 'locator'].forEach(function (k) {
      var v = clip(String(o[k] == null ? '' : o[k]).replace(/\s+/g, ' ').trim(), 300);
      if (v) { out[k] = v; any = true; }
    });
    if (out.locator && o.label && locatorType(o.label)[0] !== 'page') out.label = locatorType(o.label)[0];
    if (o.mode && MODES.indexOf(o.mode) > 0) { out.mode = o.mode; any = true; }
    return any ? out : null;
  }

  /** A citation's options, only for its papers and only what isn't empty; null when none. */
  function cleanOptions(map, ids) {
    if (!map) return null;
    var out = {}, any = false;
    (ids || Object.keys(map)).forEach(function (id) {
      var o = cleanOption(map[id]);
      if (o) { out[id] = o; any = true; }
    });
    return any ? out : null;
  }

  // UTF-8 and base64url by hand: the same in browsers, node, JavaScriptCore and Apps Script
  var B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
  function utf8(str) {
    var out = [];
    for (var i = 0; i < str.length; i++) {
      var c = str.charCodeAt(i);
      if (c >= 0xd800 && c < 0xdc00 && i + 1 < str.length) { c = 0x10000 + ((c - 0xd800) << 10) + (str.charCodeAt(++i) - 0xdc00); }
      if (c < 0x80) out.push(c);
      else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
      else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    }
    return out;
  }
  function fromUtf8(b) {
    var s = '';
    for (var i = 0; i < b.length;) {
      var c = b[i++];
      if (c >= 0xf0) c = ((c & 7) << 18) | ((b[i++] & 63) << 12) | ((b[i++] & 63) << 6) | (b[i++] & 63);
      else if (c >= 0xe0) c = ((c & 15) << 12) | ((b[i++] & 63) << 6) | (b[i++] & 63);
      else if (c >= 0xc0) c = ((c & 31) << 6) | (b[i++] & 63);
      if (c >= 0x10000) { c -= 0x10000; s += String.fromCharCode(0xd800 + (c >> 10), 0xdc00 + (c & 1023)); } else s += String.fromCharCode(c);
    }
    return s;
  }
  function b64url(bytes) {
    var out = '';
    for (var i = 0; i < bytes.length; i += 3) {
      var n = (bytes[i] << 16) | ((bytes[i + 1] || 0) << 8) | (bytes[i + 2] || 0);
      out += B64[n >> 18] + B64[(n >> 12) & 63] + (i + 1 < bytes.length ? B64[(n >> 6) & 63] : '') + (i + 2 < bytes.length ? B64[n & 63] : '');
    }
    return out;
  }
  function unB64url(s) {
    var out = [], acc = 0, bits = 0;
    for (var i = 0; i < s.length; i++) {
      var v = B64.indexOf(s.charAt(i));
      if (v < 0) throw new Error('bad code');
      acc = (acc << 6) | v; bits += 6;
      if (bits >= 8) { bits -= 8; out.push((acc >> bits) & 255); }
    }
    return out;
  }

  var SHORT = { prefix: 'p', suffix: 's', locator: 'l', label: 't', mode: 'm' };
  /** A citation's options as a code ("" when none). */
  function encodeOptions(map) {
    map = cleanOptions(map);
    if (!map) return '';
    var j = {};
    Object.keys(map).forEach(function (id) {
      var o = {};
      Object.keys(map[id]).forEach(function (k) { o[SHORT[k]] = map[id][k]; });
      j[id] = o;
    });
    return b64url(utf8(JSON.stringify(j)));
  }
  /** The options in a code; null when none or unreadable. */
  function decodeOptions(code) {
    if (!code) return null;
    try {
      var j = JSON.parse(fromUtf8(unB64url(String(code)))), out = {};
      Object.keys(j || {}).forEach(function (id) {
        var o = {};
        Object.keys(SHORT).forEach(function (k) { if (j[id][SHORT[k]] != null) o[k] = j[id][SHORT[k]]; });
        out[id] = o;
      });
      return cleanOptions(out);
    } catch (e) { return null; }
  }

  /** Word: the content control's title for a citation with these options. */
  function optionsTitle(map) {
    var code = encodeOptions(map);
    return code ? OPTS_TITLE + ' ' + OPTS_MARK + code : OPTS_TITLE;
  }
  /** Word: the options in a content control's title (null when none). */
  function optionsOfTitle(title) {
    var t = String(title || ''), i = t.indexOf(OPTS_MARK);
    return i < 0 ? null : decodeOptions(t.slice(i + OPTS_MARK.length).split(/\s/)[0]);
  }

  /** Google Docs: the named ranges' names for a citation's options code ([] when none). */
  function optionRangeNames(code, key) {
    if (!code) return [];
    key = key || newKey();
    var n = Math.ceil(code.length / OPTS_CHUNK), out = [];
    for (var i = 0; i < n; i++) out.push(OPTS_MARK + key + ':' + i + ':' + n + ':' + code.slice(i * OPTS_CHUNK, (i + 1) * OPTS_CHUNK));
    return out;
  }
  /** {key, i, n, data} of an options range's name, or null. */
  function optionRangePart(name) {
    var m = /^lunta-o:([A-Za-z0-9]+):(\d+):(\d+):([A-Za-z0-9_-]*)$/.exec(String(name || ''));
    return m ? { key: m[1], i: +m[2], n: +m[3], data: m[4] } : null;
  }
  /** The options code from the names of the ranges over one citation ("" when incomplete). */
  function optionsCodeOf(names) {
    var groups = {};
    (names || []).forEach(function (name) {
      var p = optionRangePart(name);
      if (!p) return;
      var g = groups[p.key] = groups[p.key] || { n: p.n, parts: {} };
      if (p.n === g.n && p.i < p.n) g.parts[p.i] = p.data;
    });
    var best = '';
    Object.keys(groups).forEach(function (k) {
      var g = groups[k], code = '';
      for (var i = 0; i < g.n; i++) { if (g.parts[i] === undefined) return; code += g.parts[i]; }
      if (!best) best = code;
    });
    return best;
  }
  function newKey() {
    var s = '';
    for (var i = 0; i < 8; i++) s += 'abcdefghijklmnopqrstuvwxyz0123456789'.charAt(Math.floor(Math.random() * 36));
    return s;
  }

  /** "p. 12", "pp. 3–5", "chap. 2"; `bare`: a page without its label ("12"). */
  function locatorText(o, bare) {
    if (!o || !o.locator) return '';
    var loc = String(o.locator).replace(/(\d)\s*-\s*(\d)/g, '$1–$2');
    var t = locatorType(o.label), plural = /[–,&]|\band\b/.test(loc);
    if (bare && t[0] === 'page') return loc;
    return (plural ? t[2] : t[1]) + ' ' + loc;
  }

  /** A prefix and a suffix around a part of a citation ("see " + x + " for a review"). */
  function affix(o, text) {
    if (!o) return text;
    var out = text;
    if (o.prefix) out = o.prefix + ' ' + out;
    if (o.suffix) out += (/^[,.;:)\]]/.test(o.suffix) ? '' : ' ') + o.suffix;
    return out;
  }

  /** A short line for a paper's options, for the panels ("see · p. 12 · without author"). */
  function optionsLabel(o) {
    o = cleanOption(o);
    if (!o) return '';
    var out = [];
    if (o.prefix) out.push('“' + o.prefix + '” before');
    if (o.locator) out.push(locatorText(o));
    if (o.suffix) out.push('“' + o.suffix + '” after');
    if (o.mode === 'suppress') out.push('without author');
    if (o.mode === 'narrative') out.push('author in text');
    return out.join(' · ');
  }

  /** The options for Lunta's /render (one per citation, null when none), or null when no citation has any. */
  function renderOptions(options, citations) {
    var any = false;
    var out = (citations || []).map(function (l, i) {
      var m = cleanOptions((options || [])[i], l);
      if (m) any = true;
      return m;
    });
    return any ? out : null;
  }

  // ---- formatting a document ----

  /**
   * Everything Update All writes, for a built-in style.
   *   citations: the document's citations in order (lists of ids)
   *   entries:   Lunta's answer to /api/bibliography (null: Lunta can't be reached)
   *   store:     what the document keeps of its papers (see above)
   *   options:   per citation, its papers' options ({id: options}, see above) or null
   *   confirmed: ids whose library details the writer confirmed (see "a cited paper's version")
   * Returns {texts (one per citation), superscript, superscripts (one per citation: a narrative
   * citation isn't raised), befores and afters (one per citation: the start and end of a raised
   * citation's text that stay on the line, "see " in "see ⁴"; '' when none), bibliography [{id, text}], unknown (ids with
   * nothing to format them from: write nothing), fromDocument (ids formatted from the document's
   * copy, because the library lacks them), store (to keep), references, sources (the papers whose
   * version may have changed, to show: sourcesOf)}.
   */
  function format(style, citations, entries, store, options, confirmed) {
    options = options || [];
    confirmed = confirmed || [];
    var st = STYLES[style];
    if (!st) throw new Error('Unknown citation style: ' + style);
    store = store || {};
    var ids = citedIds(citations);
    var byId = {}, unknown = [], fromDocument = [];
    (entries || []).forEach(function (e) { if (e && e.id && !e.missing && e.entry) byId[e.id] = e; });
    ids.forEach(function (id) {
      var e = byId[id];
      if (e) { if (e.fromDocument) fromDocument.push(id); return; }
      var rec = store[id];
      if (rec && rec.e && rec.e[style]) {
        byId[id] = { id: id, families: rec.f, year: rec.y, title: rec.t, entry: rec.e[style], meta: rec.m, fromDocument: true };
        fromDocument.push(id);
      } else unknown.push(id);
    });
    var newStore = {};
    ids.forEach(function (id) {
      if (byId[id]) newStore[id] = record(byId[id], style, store[id], confirmed.indexOf(id) >= 0);
      else if (store[id]) newStore[id] = store[id];
    });
    var result = { texts: [], superscript: !!st.superscript, superscripts: citations.map(function () { return !!st.superscript; }),
      befores: citations.map(function () { return ''; }), afters: citations.map(function () { return ''; }),
      bibliography: [], unknown: unknown, fromDocument: fromDocument.filter(function (id) { return !versioned(byId[id]); }), store: newStore, references: 0,
      sources: sourcesOf(ids, byId, store, confirmed) };
    if (unknown.length) return result;

    // the same paper under two ids (merged in the library): one reference
    var canon = function (id) { return byId[id].libraryId || id; };
    var lists = citations.map(function (l) { return unique(l.map(canon)); });
    // each citation's options, by the papers' ids as numbered
    var opts = citations.map(function (l, i) {
      var m = options[i], out = {};
      if (!m) return out;
      l.forEach(function (id) { var o = cleanOption(m[id]); if (o) out[canon(id)] = o; });
      return out;
    });
    var papers = {};
    ids.forEach(function (id) { if (!papers[canon(id)]) papers[canon(id)] = byId[id]; });
    var num = numbering(lists);
    result.references = num.list.length;

    if (st.numeric) {
      result.texts = lists.map(function (l, i) {
        if (!l.length) return null;
        var o = opts[i], plainNums = [], extra = [], narrative = [];
        l.forEach(function (id) {
          var n = num.order[id], x = o[id];
          var inner = x && x.locator ? (st.superscript ? n + '(' + locatorText(x).replace(/\.\s?/g, '') + ')' : n + ', ' + locatorText(x)) : String(n);
          if (x && x.mode === 'narrative') narrative.push(affix(x, names(papers[id], st) + ' ' + (st.open || '[') + n + (x.locator ? ', ' + locatorText(x) : '') + (st.close || ']')));
          else if (x && (x.prefix || x.suffix || x.locator)) extra.push({ n: n, text: affix(x, inner), inner: inner, o: x });
          else plainNums.push(n);
        });
        // raised: the first paper's prefix and the last one's suffix stay on the line ("see ⁴")
        var before = '', after = '';
        if (st.superscript && !narrative.length && extra.length) {
          var nums = plainNums.concat(extra.map(function (x) { return x.n; }));
          var lo = Math.min.apply(null, nums), hi = Math.max.apply(null, nums);
          extra.forEach(function (x) {
            if (x.n === lo && x.o.prefix) { before = affix({ prefix: x.o.prefix }, '').replace(/^\s*/, ''); x.text = affix({ suffix: x.n === hi ? '' : x.o.suffix }, x.inner); }
            if (x.n === hi && x.o.suffix) { after = affix({ suffix: x.o.suffix }, ''); x.text = affix({ prefix: x.n === lo ? '' : x.o.prefix }, x.inner); }
          });
        }
        result.befores[i] = before; result.afters[i] = after;
        // in number order; plain numbers between them as ranges ("[1–3; see 4, p. 2]")
        var parts = [];
        if (!extra.length) parts = plainNums.length ? [compress(plainNums)] : [];
        else {
          var all = plainNums.map(function (n) { return { n: n }; }).concat(extra).sort(function (a, b) { return a.n - b.n; }), run = [];
          all.forEach(function (x) {
            if (x.text === undefined) { run.push(x.n); return; }
            if (run.length) { parts.push(compress(run)); run = []; }
            parts.push(x.text);
          });
          if (run.length) parts.push(compress(run));
        }
        var body = parts.length ? (st.open || '') + parts.join(extra.length ? '; ' : ',') + (st.close || '') : '';
        if (!narrative.length) return before + body + after;
        result.superscripts[i] = false;
        // the rest of a narrative citation can't be raised in the same text: in brackets
        if (body && st.superscript) body = '[' + parts.join(extra.length ? '; ' : ',') + ']';
        return narrative.join('; ') + (body ? ' ' + body : '');
      });
      var prefix = st.prefix || function (n) { return n + '. '; };
      result.bibliography = num.list.map(function (id) { return { id: id, text: prefix(num.order[id]) + papers[id].entry }; });
      return result;
    }

    // author–year: the reference list sorted, then a/b for works with the same names and year
    var sorted = num.list.slice().sort(function (a, b) {
      return plain(papers[a].entry).localeCompare(plain(papers[b].entry), undefined, { sensitivity: 'base' }) || (a < b ? -1 : 1);
    });
    var groups = {}, suffix = {};
    sorted.forEach(function (id) {
      var k = names(papers[id], st) + '\u0000' + (st.noYear ? '' : yearOf(papers[id]));
      (groups[k] = groups[k] || []).push(id);
    });
    Object.keys(groups).forEach(function (k) {
      var g = groups[k];
      if (g.length > 1) g.forEach(function (id, i) { suffix[id] = st.noYear ? '' : letter(i); });
      if (g.length > 1 && st.noYear) g.forEach(function (id) { suffix[id] = 'title'; });
    });
    result.bibliography = sorted.map(function (id) {
      return { id: id, text: suffix[id] && suffix[id] !== 'title' ? addSuffix(papers[id].entry, papers[id].year, suffix[id]) : papers[id].entry };
    });
    result.texts = lists.map(function (l, i) {
      if (!l.length) return null;
      var o = opts[i];
      var parts = l.map(function (id) {
        var p = papers[id], who = names(p, st);
        // (no year: "n.d.-a", as in the reference list)
        var what = st.noYear ? (suffix[id] === 'title' ? '“' + shortTitle(p.title || '') + '”' : '') : yearOf(p) + (suffix[id] ? (p.year ? '' : '-') + suffix[id] : '');
        return { who: who, what: what, o: o[id] || null };
      }).sort(function (a, b) {
        return a.who.localeCompare(b.who, undefined, { sensitivity: 'base' }) || a.what.localeCompare(b.what);
      });
      // works by the same names together: "Smith, 2020a, 2020b" (not those with options)
      var out = [], narrative = [];
      parts.forEach(function (x) {
        var last = out[out.length - 1];
        if (x.o && x.o.mode === 'narrative') narrative.push(x);
        else if (last && !last.o && !x.o && last.who === x.who && x.what) last.whats.push(x.what);
        else out.push({ who: x.who, whats: x.what ? [x.what] : [], o: x.o });
      });
      // "(Smith, 2020, p. 12)", MLA "(Smith 12)"
      var loc = function (x) {
        var t = locatorText(x.o, st.barePage);
        if (!t) return '';
        return (st.noYear && locatorType(x.o.label)[0] === 'page' ? ' ' : ', ') + t;
      };
      var inner = out.map(function (x) {
        var suppress = x.o && x.o.mode === 'suppress';
        var text = suppress ? x.whats.join(', ') : !x.whats.length ? x.who : x.who + (st.noYear ? ', ' : st.sep) + x.whats.join(', ');
        if (!text) return affix(x.o, x.who + loc(x));   // MLA without the author: nothing else to cite by
        return affix(x.o, text + (suppress && !x.whats.length ? '' : loc(x)));
      }).join('; ');
      // "Smith (2020, p. 12)": the prefix before the names, the suffix in the brackets
      var told = narrative.map(function (x) {
        var t = (x.what + loc(x)).replace(/^[ ,]+/, '');
        t = affix({ suffix: x.o.suffix }, t).trim();
        return (x.o.prefix ? x.o.prefix + ' ' : '') + x.who + (t ? ' (' + t + ')' : '');
      });
      return told.concat(inner ? ['(' + inner + ')'] : []).join(told.length && inner ? ' ' : '');
    });
    return result;
  }

  function letter(i) {
    var s = '';
    i += 1;
    while (i > 0) { var r = (i - 1) % 26; s = String.fromCharCode(97 + r) + s; i = Math.floor((i - 1) / 26); }
    return s;
  }

  /** "Smith, J. (2020)." → "Smith, J. (2020a)."; without a year, "n.d." → "n.d.-a". */
  function addSuffix(entry, year, s) {
    if (year) {
      var re = new RegExp('(^|[^0-9])' + String(year).replace(/[^0-9a-z]/gi, '') + '(?![0-9])');
      if (re.test(entry)) return entry.replace(re, function (m, pre) { return pre + year + s; });
      return entry;
    }
    return entry.indexOf('n.d.') >= 0 ? entry.replace('n.d.', 'n.d.-' + s) : entry;
  }

  /**
   * Everything Update All writes, for a journal style: Lunta's answer to /api/render. A citation
   * Lunta left empty (it couldn't find its papers) is not written over.
   */
  function formatJournal(res, citations, store, confirmed) {
    store = store || {};
    confirmed = confirmed || [];
    var ids = citedIds(citations);
    var unknown = unique((res.missing || []).filter(function (id) { return ids.indexOf(id) >= 0; }));
    var texts = (res.citations || []).map(function (c) { return c && c.text ? c.text : null; });
    // an older Lunta doesn't say which papers it lacks: an empty citation tells
    citations.forEach(function (l, i) {
      if (l.length && !texts[i] && !(res.missing)) l.forEach(function (id) { if (unknown.indexOf(id) < 0) unknown.push(id); });
    });
    // a raised citation's start and end that aren't raised ("see " before "⁴"); an older Lunta doesn’t say
    var ends = function (i, k) {
      var c = res.citations && res.citations[i], t = texts[i] || '', v = c && c.superscript && typeof c[k] === 'string' ? c[k] : '';
      return v && (k === 'before' ? t.indexOf(v) === 0 : t.length >= v.length && t.slice(t.length - v.length) === v) ? v : '';
    };
    var items = {};
    (res.items || []).forEach(function (e) { if (e && e.id) items[e.id] = e; });
    var newStore = {};
    ids.forEach(function (id) {
      if (items[id]) newStore[id] = record(items[id], null, store[id], confirmed.indexOf(id) >= 0);
      else if (store[id]) newStore[id] = store[id];
    });
    return {
      sources: sourcesOf(ids, items, store, confirmed),
      texts: citations.map(function (l, i) { return texts[i] === undefined ? null : texts[i]; }),
      superscripts: citations.map(function (l, i) { return !!(res.citations && res.citations[i] && res.citations[i].superscript); }),
      befores: citations.map(function (l, i) { return ends(i, 'before'); }),
      afters: citations.map(function (l, i) { return ends(i, 'after'); }),
      bibliography: (res.bibliography || []).map(function (e) { return { id: e.id, text: e.text }; }),
      unknown: unknown,
      fromDocument: ids.filter(function (id) { return items[id] && items[id].fromDocument && !versioned(items[id]); }),
      store: newStore,
      references: (res.bibliography || []).length,
      title: res.title
    };
  }

  /** What to tell the writer when papers can't be formatted. */
  function unknownMessage(n, offline) {
    var s = n === 1 ? '1 cited paper isn’t' : n + ' cited papers aren’t';
    if (offline) return 'Lunta isn’t running, and this document has no saved copy of ' + (n === 1 ? 'one cited paper' : n + ' cited papers') + ' in this style. Open Lunta and click Update All again. Nothing was changed.';
    return s + ' in your Lunta library, and this document has no copy of ' + (n === 1 ? 'it' : 'them') +
      ' (deleted from the library, or the document was written with another library). Nothing was changed. ' +
      'The first such citation is selected: delete it and cite the paper again, or add the paper back to Lunta.';
  }

  /** "12 citations, 9 references · APA 7", with what came from the document's own copy. */
  function summary(n, refs, name, fromDocument, offline) {
    var s = n + ' citation' + (n === 1 ? '' : 's') + ', ' + refs + ' reference' + (refs === 1 ? '' : 's') + ' · ' + name;
    if (offline) s += ' · Lunta isn’t running: updated from the copy saved in this document';
    else if (fromDocument && fromDocument.length) s += ' · ' + fromDocument.length + ' from the copy saved in this document (not in your library)';
    return s;
  }

  // ---- a cited paper's version (Lunta's core/src/docsource.rs) ----
  // The document keeps its own copy of each paper it cites. When the library's paper under that id
  // is now another version (a preprint switched to its published version) or has other identifiers,
  // or an id the library lacks matches several papers or one by its title only, Lunta formats the
  // document's copy and says so (`source` in its answer): nothing in the document changes until the
  // writer chooses. Lasting choices are in the store's `links`: {id: {decision: "keep" | "use:<id>",
  // at}}. "update" (cite the library's paper) is sent once, with the Update All that makes the
  // library's paper the document's copy; "ok" (the details are right) only marks the copy confirmed.

  /** The store's fields this version writes; any other (a later Lunta's) is kept as it is. */
  var STORE_KEYS = ['v', 'at', 'style', 'styleTitle', 'bibStyle', 'papers', 'limits', 'links'];

  /** `next` with every field of the old store(s) it doesn't set (a later Lunta's: kept), the first given first. */
  function carryStore(next) {
    for (var i = 1; i < arguments.length; i++) {
      var old = arguments[i];
      if (old && typeof old === 'object') Object.keys(old).forEach(function (k) { if (!next.hasOwnProperty(k) && old[k] !== undefined) next[k] = old[k]; });
    }
    return next;
  }

  /** The store's links after the writer's choices ({id: "keep" | "use:<id>" | "update" | "ok"}). */
  function applyDecisions(links, decide) {
    var out = {};
    Object.keys(links || {}).forEach(function (id) { if (links[id] && typeof links[id] === 'object') out[id] = links[id]; });
    Object.keys(decide || {}).forEach(function (id) {
      var d = String(decide[id] || '');
      if (d === 'keep' || /^use:\S+$/.test(d)) out[id] = { decision: d, at: Date.now() };
      else delete out[id];
    });
    return out;
  }

  /** What to send Lunta with a request ({id: decision}), or null: the lasting ones and "update" once. */
  function decisionsFor(links, ids, decide) {
    var out = {}, any = false;
    (ids || []).forEach(function (id) {
      var once = decide && decide[id], d = once === 'update' ? 'update' : links && links[id] && links[id].decision;
      if (typeof d === 'string' && d) { out[id] = d; any = true; }
    });
    return any ? out : null;
  }

  /** An entry from the document's copy because of its version (shown as such, not as "not in your library"). */
  function versioned(e) { return !!(e && e.source && e.source.state && e.source.state !== 'resolved' && (e.source.state !== 'from_document' || e.source.how === 'kept')); }

  /** The ids the writer confirmed in `decide` ("update" or "ok"). */
  function confirmedIn(decide) {
    return Object.keys(decide || {}).filter(function (id) { return decide[id] === 'update' || decide[id] === 'ok'; });
  }

  /**
   * The cited papers to show the writer, from Lunta's answer: [{id, state, how, choose (a choice is
   * needed), soft (the details may have changed earlier, before the document kept which version),
   * kept, cited (the document's copy), current (the library's paper), changed, candidates, switchedAt}].
   */
  function sourcesOf(ids, byId, store, confirmed) {
    var out = [];
    ids.forEach(function (id) {
      var e = byId[id], s = e && e.source;
      if (!s || !s.state) return;
      var old = store[id];
      var soft = s.state === 'resolved' && s.how === 'switched';
      // confirmed since the switch (by this Lunta, or the writer): nothing to say
      if (soft && ((old && old.c && old.c >= (s.switchedAt || 0)) || confirmed.indexOf(id) >= 0)) return;
      if (s.state === 'resolved' && !soft) return;
      out.push({ id: id, state: s.state, how: s.how || '', soft: soft, kept: s.state === 'from_document' && s.how === 'kept',
        choose: ['version_changed', 'identity_changed', 'ambiguous'].indexOf(s.state) >= 0,
        cited: (old && old.m) || e.meta || {}, current: s.current || null, changed: s.changed || [], candidates: s.candidates || [],
        switchedAt: s.switchedAt || 0, evidenceVersion: s.evidenceVersion || '' });
    });
    return out;
  }

  var VERSION_NOTE = 'New in Lunta: when a paper in your library becomes another version (a preprint switched to its published version, say), a document keeps citing the version it cites until you choose.';

  /** The one-line explanation, the first time a document shows a version marker on this computer ('' after). */
  function versionNoteOnce() {
    var st = storage();
    try { if (!st || st.getItem('luntaVersionNote')) return ''; st.setItem('luntaVersionNote', '1'); } catch (e) { return ''; }
    return VERSION_NOTE;
  }

  /** "1 cited paper may have changed version: kept as cited until you choose." ('' when none). */
  function sourcesLine(list) {
    var n = function (f) { return (list || []).filter(f).length; };
    var choose = n(function (s) { return s.choose && s.state !== 'ambiguous'; }), which = n(function (s) { return s.state === 'ambiguous'; });
    var soft = n(function (s) { return s.soft; }), kept = n(function (s) { return s.kept; });
    var parts = [];
    if (choose) parts.push(choose + ' cited paper' + (choose === 1 ? '' : 's') + ' may have changed version: ' + (choose === 1 ? 'it is' : 'they are') + ' cited as before until you choose');
    if (which) parts.push(which + ' cited paper' + (which === 1 ? ' fits' : 's fit') + ' more than one in your library, or one by its title only: cited as before until you choose');
    if (kept) parts.push(kept + ' kept as cited (your library has another version)');
    if (soft) parts.push(soft + ' may have changed version earlier: check ' + (soft === 1 ? 'it' : 'them'));
    return parts.join('; ') + (parts.length ? '.' : '');
  }

  function dayOf(ms) {
    if (!ms) return '';
    try { return new Date(ms).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric' }); } catch (e) { return ''; }
  }

  function detailLine(m) {
    m = m || {};
    var a = m.authors || [];
    return [m.title || 'Untitled', a.slice(0, 3).map(familyOf).join(', ') + (a.length > 3 ? ' et al.' : ''), String(m.date || m.year || '').slice(0, 4), m.journal, m.doi ? 'DOI ' + m.doi : '']
      .filter(Boolean).join(' · ');
  }

  var FIELD_NAMES = { title: 'title', authors: 'authors', year: 'year', journal: 'journal', doi: 'DOI' };

  /**
   * The papers whose version may have changed, in `box`: per paper what the document cites, what the
   * library has, what differs, and the choices; `decide(id, decision)` with "keep", "update",
   * "use:<id>" or "ok". Returns {rows}.
   */
  function sourcesReview(doc, box, list, decide, note) {
    var el = function (tag, cls, text) { var e = doc.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
    box.innerHTML = '';
    if (note) box.appendChild(el('p', 'vs-note', note));
    var rows = [];
    (list || []).forEach(function (s) {
      var row = el('div', 'vs-item');
      var badge = s.soft ? 'May have changed' + (s.switchedAt ? ' on ' + dayOf(s.switchedAt) : '')
        : s.kept ? 'Kept as cited' : s.state === 'ambiguous' ? 'Which paper?' : s.state === 'identity_changed' ? 'Details changed in your library' : 'Version may have changed';
      var head = el('div', 'vs-h');
      head.appendChild(el('span', 'cl-badge cl-maybe vs-badge', badge));
      row.appendChild(head);
      row.appendChild(el('div', 'vs-l', (s.soft ? 'Cited now: ' : 'This document cites: ') + detailLine(s.cited)));
      if (s.current && !s.soft) row.appendChild(el('div', 'vs-l', 'Your library has: ' + detailLine(s.current.meta || s.current)));
      if (s.soft) row.appendChild(el('div', 'vs-l', 'This paper was switched to its published version' + (s.switchedAt ? ' on ' + dayOf(s.switchedAt) : '') + ', and the document was updated since: it may have cited the preprint before.'));
      var diff = (s.changed || []).map(function (k) { return FIELD_NAMES[k] || k; });
      if (diff.length && !s.soft && s.current) row.appendChild(el('div', 'vs-l vs-diff', 'Different: ' + diff.join(', ')));
      var b = el('div', 'buttons vs-btns');
      var button = function (text, decision, primary) {
        var x = el('button', 'btn' + (primary ? ' primary' : ''), text);
        x.type = 'button';
        x.onclick = function () { decide(s.id, decision); };
        b.appendChild(x);
        return x;
      };
      var preprint = s.how === 'switched' || s.how === 'published';
      if (s.state === 'ambiguous') {
        s.candidates.forEach(function (c) {
          var line = el('div', 'vs-l vs-cand', 'Maybe: ' + detailLine(c.meta || c));
          row.appendChild(line);
          var x = el('button', 'btn', 'Cite This One');
          x.type = 'button';
          x.onclick = function () { decide(s.id, 'use:' + c.id); };
          line.appendChild(el('span', null, ' '));
          line.appendChild(x);
        });
        button('Keep as Cited', 'keep');
      } else if (s.soft) {
        button('Looks Right', 'ok', true);
      } else if (s.kept) {
        button('Cite Library’s Version', 'update');
      } else {
        button(preprint ? 'Keep Cited Preprint' : 'Keep as Cited', 'keep', true);
        button(preprint ? 'Cite Published Version' : 'Use Library’s Details', 'update');
      }
      row.appendChild(b);
      box.appendChild(row);
      rows.push({ el: row, source: s });
    });
    return { rows: rows };
  }

  // ---- reference and length limits (a grant or a journal's) ----
  // The writer sets them per document; the document keeps them with its papers (Word: the custom XML
  // part, Google Docs: the store's named ranges), so they travel with it. The panels measure the text
  // (paragraph by paragraph, the bibliography's apart) and show "32/30 references · 4,218/4,000
  // characters", what is over the limit in red. References: the distinct papers cited.

  var LIMIT_UNITS = ['characters', 'words'];

  // Accept a whole number, optionally grouped in thousands. Don't turn "2.5" into 25 or "4k" into 4.
  function limitNumber(v) {
    if (typeof v === 'string') {
      v = v.trim();
      if (!/^(?:\d+|\d{1,3}([,\s.’'])\d{3}(?:\1\d{3})*)$/.test(v)) return null;
      v = Number(v.replace(/\D/g, ''));
    }
    return Number.isInteger(v) && v > 0 && v <= 100000000 ? v : null;
  }

  /** {references, length (or null), unit: "characters" | "words", spaces (count them), excludeBibliography}, or null: no limits. */
  function cleanLimits(l) {
    if (!l || typeof l !== 'object' || Array.isArray(l)) return null;
    var out = {
      references: limitNumber(l.references), length: limitNumber(l.length),
      unit: LIMIT_UNITS.indexOf(l.unit) >= 0 ? l.unit : 'characters',
      spaces: l.spaces !== false, excludeBibliography: l.excludeBibliography !== false
    };
    return out.references || out.length ? out : null;
  }

  /** What one text counts: {characters, noSpaces, words}. Zero-width characters and paragraph marks don't count. */
  function countText(text) {
    var t = String(text || '').replace(/[\u200B-\u200D\u2060\uFEFF]/g, '');
    var chars = 0, noSpaces = 0;
    for (var i = 0; i < t.length; i++) {
      var c = t.charCodeAt(i);
      // A manual line break separates words but contributes no characters.
      if (/[\r\n\u000B\u000C\u2028\u2029]/.test(t.charAt(i))) continue;
      if (c >= 0xDC00 && c <= 0xDFFF && i > 0) { var p = t.charCodeAt(i - 1); if (p >= 0xD800 && p <= 0xDBFF) continue; }   // a pair: one character
      chars++;
      if (!/\s/.test(t.charAt(i))) noSpaces++;
    }
    var words = (t.match(/\S+/g) || []).filter(function (w) { return /[0-9A-Za-z\u00C0-\uFFFF]/.test(w); }).length;
    return { characters: chars, noSpaces: noSpaces, words: words };
  }

  /** The counts of paragraphs together. */
  function countParagraphs(list) {
    var out = { characters: 0, noSpaces: 0, words: 0 };
    (list || []).forEach(function (p) {
      var c = countText(p);
      out.characters += c.characters; out.noSpaces += c.noSpaces; out.words += c.words;
    });
    return out;
  }

  /**
   * What the panels measure: {references: distinct papers cited, text: counts of the whole text (the
   * bibliography's paragraphs in it), bibliography: counts of the bibliography's paragraphs}.
   */
  function measure(citations, paragraphs, bibParagraphs) {
    return { references: citedIds(citations).length, text: countParagraphs(paragraphs), bibliography: countParagraphs(bibParagraphs) };
  }

  /** 4218 → "4,218". */
  function thousands(n) { return String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ','); }

  /**
   * The limits against what was measured: {parts: [{text, over}], over (any), text} ("32/30 references ·
   * 4,218/4,000 characters"), or null without limits.
   */
  function limitsReport(limits, m) {
    limits = cleanLimits(limits);
    if (!limits || !m) return null;
    var parts = [];
    if (limits.references) {
      parts.push({ text: thousands(m.references) + '/' + thousands(limits.references) + ' references',
        over: m.references > limits.references });
    }
    if (limits.length) {
      var key = limits.unit === 'words' ? 'words' : limits.spaces ? 'characters' : 'noSpaces';
      var bib = m.bibliography || {}, n = (m.text || {})[key] || 0;
      if (limits.excludeBibliography) n = Math.max(0, n - (bib[key] || 0));
      parts.push({ text: thousands(n) + '/' + thousands(limits.length) + ' ' + (limits.unit === 'words' ? 'words' : 'characters'), over: n > limits.length });
    }
    return { parts: parts, over: parts.some(function (p) { return p.over; }), text: parts.map(function (p) { return p.text; }).join(' · ') };
  }

  /** How the limits are counted, for the line's tooltip: "Characters with spaces, the reference list left out". */
  function limitsHow(limits) {
    limits = cleanLimits(limits);
    if (!limits || !limits.length) return '';
    return (limits.unit === 'words' ? 'Words' : limits.spaces ? 'Characters with spaces' : 'Characters without spaces') +
      (limits.excludeBibliography ? ', the reference list left out' : ', the reference list counted');
  }

  /** Keep the Count now button in place while the numbers change. */
  function showLimits(doc, el, limits, m) {
    if (!el) return;
    limits = cleanLimits(limits);
    var r = limitsReport(limits, m);
    var counts = el.querySelector('.counts'), how = el.querySelector('.how');
    counts.innerHTML = '';
    how.textContent = '';
    el.hidden = !limits;
    el.title = limitsHow(limits);
    if (!limits) return;
    if (!r) { counts.textContent = 'Count unavailable.'; return; }
    r.parts.forEach(function (p, i) {
      if (i) { var dot = doc.createElement('span'); dot.textContent = ' · '; counts.appendChild(dot); }
      var s = doc.createElement('span');
      if (p.over) s.className = 'over';
      s.textContent = p.text;
      counts.appendChild(s);
    });
    if (limits.length) {
      counts.appendChild(doc.createElement('br'));
      how.textContent = (limits.unit === 'words' ? '' : limits.spaces ? 'With spaces · ' : 'Without spaces · ') +
        (limits.excludeBibliography ? 'Reference list excluded' : 'Reference list included');
    }
  }

  /**
   * A form for the document's limits: references, length (characters or words), whether spaces count
   * and whether the reference list does. Save calls `save(limits or null)`, Remove Limits `save(null)`,
   * Escape or Cancel `cancel()`.
   */
  function limitsForm(doc, limits, save, cancel) {
    var l = cleanLimits(limits) || { references: null, length: null, unit: 'characters', spaces: true, excludeBibliography: true };
    var box = doc.createElement('div');
    box.className = 'opts limits-form';
    var el = function (tag, cls, attrs) {
      var e = doc.createElement(tag);
      if (cls) e.className = cls;
      Object.keys(attrs || {}).forEach(function (k) { e.setAttribute ? e.setAttribute(k, attrs[k]) : (e[k] = attrs[k]); });
      return e;
    };
    var row = function () { var r = el('div', 'orow'); box.appendChild(r); return r; };
    var check = function (cls, label, on) {
      var lab = el('label', 'ocheck'), c = el('input', cls, { type: 'checkbox' });
      c.checked = !!on;
      var t = doc.createElement('span'); t.textContent = ' ' + label;
      lab.appendChild(c); lab.appendChild(t);
      return { label: lab, input: c };
    };
    var r1 = row();
    var refs = el('input', 'lrefs', { type: 'text', inputmode: 'numeric', placeholder: 'No limit', 'aria-label': 'Most references', autocomplete: 'off' });
    refs.value = l.references || '';
    var t1 = el('span', 'olabel-t'); t1.textContent = 'References';
    r1.appendChild(t1); r1.appendChild(refs);
    var r2 = row();
    var len = el('input', 'llen', { type: 'text', inputmode: 'numeric', placeholder: 'No limit', 'aria-label': 'Longest length', autocomplete: 'off' });
    len.value = l.length || '';
    var unit = el('select', 'lunit', { title: 'Count', 'aria-label': 'Count' });
    [['characters', 'Characters'], ['words', 'Words']].forEach(function (u) { var op = doc.createElement('option'); op.value = u[0]; op.textContent = u[1]; unit.appendChild(op); });
    unit.value = l.unit;
    r2.appendChild(len); r2.appendChild(unit);
    var spaces = check('lspaces', 'Count spaces', l.spaces);
    row().appendChild(spaces.label);
    var bib = check('lbib', 'Leave out the reference list', l.excludeBibliography);
    row().appendChild(bib.label);
    var sync = function () { spaces.label.hidden = unit.value === 'words'; };
    unit.onchange = sync; sync();
    var error = el('div', 'rs-state err', { role: 'alert' });
    error.hidden = true;
    box.appendChild(error);
    var r5 = row();
    var ok = el('button', 'lsave primary btn'), clear = el('button', 'lclear btn'), no = el('button', 'lcancel btn');
    ok.textContent = 'Save'; clear.textContent = 'Remove Limits'; no.textContent = 'Cancel';
    [ok, clear, no].forEach(function (b) { b.type = 'button'; r5.appendChild(b); });
    var value = function () {
      return cleanLimits({ references: refs.value, length: len.value, unit: unit.value, spaces: spaces.input.checked, excludeBibliography: bib.input.checked });
    };
    ok.onclick = function () {
      var invalid = [refs, len].find(function (input) { return String(input.value).trim() && !limitNumber(input.value); });
      if (invalid) {
        error.textContent = 'Enter a whole number from 1 to 100,000,000 or leave the box empty.';
        error.hidden = false;
        invalid.focus();
        return;
      }
      save(value());
    };
    clear.onclick = function () { save(null); };
    no.onclick = function () { if (cancel) cancel(); };
    if (box.addEventListener) box.addEventListener('keydown', function (e) {
      if (e.key === 'Enter' && e.target && e.target.tagName === 'INPUT' && e.target.type !== 'checkbox') { e.preventDefault(); ok.onclick(); }
      else if (e.key === 'Escape') { e.preventDefault(); if (cancel) cancel(); }
    });
    box.focusFirst = function () { try { refs.focus(); } catch (e) {} };
    box.value = value;
    return box;
  }

  // ---- the options form (the panels' Edit Citation: one per paper) ----

  /**
   * A form for one paper's options: locator (kind and number), prefix, suffix and how the author
   * is shown. Enter or Apply calls `save(options)`, Escape or Cancel `cancel()`. Every field is a
   * plain input or select, in reading order, so Tab moves through it.
   */
  function optionsForm(doc, o, save, cancel) {
    o = cleanOption(o) || {};
    var box = doc.createElement('div');
    box.className = 'opts';
    var el = function (tag, cls, attrs) {
      var e = doc.createElement(tag);
      if (cls) e.className = cls;
      Object.keys(attrs || {}).forEach(function (k) { e.setAttribute ? e.setAttribute(k, attrs[k]) : (e[k] = attrs[k]); });
      return e;
    };
    var row = function () { var r = el('div', 'orow'); box.appendChild(r); return r; };
    var r1 = row();
    var label = el('select', 'olabel', { title: 'Kind of locator', 'aria-label': 'Kind of locator' });
    LOCATORS.forEach(function (t) { var op = doc.createElement('option'); op.value = t[0]; op.textContent = t[3]; label.appendChild(op); });
    label.value = locatorType(o.label)[0];
    var loc = el('input', 'oloc', { type: 'text', placeholder: '12 or 3–5', 'aria-label': 'Locator', autocomplete: 'off' });
    loc.value = o.locator || '';
    r1.appendChild(label); r1.appendChild(loc);
    var r2 = row();
    var pre = el('input', 'opre', { type: 'text', placeholder: 'Prefix: see, e.g.', 'aria-label': 'Prefix', autocomplete: 'off' });
    var suf = el('input', 'osuf', { type: 'text', placeholder: 'Suffix: for a review', 'aria-label': 'Suffix', autocomplete: 'off' });
    pre.value = o.prefix || ''; suf.value = o.suffix || '';
    r2.appendChild(pre); r2.appendChild(suf);
    var r3 = row();
    var mode = el('select', 'omode', { title: 'The author', 'aria-label': 'The author' });
    [['', 'Author and year: (Smith, 2020)'], ['suppress', 'Without author: (2020)'], ['narrative', 'Author in the text: Smith (2020)']].forEach(function (m) {
      var op = doc.createElement('option'); op.value = m[0]; op.textContent = m[1]; mode.appendChild(op);
    });
    mode.value = o.mode || '';
    r3.appendChild(mode);
    var r4 = row();
    var apply = el('button', 'oapply primary btn'), no = el('button', 'ocancel btn');
    apply.textContent = 'Apply'; no.textContent = 'Cancel';
    r4.appendChild(apply); r4.appendChild(no);
    var value = function () {
      return cleanOption({ label: label.value, locator: loc.value, prefix: pre.value, suffix: suf.value, mode: mode.value }) || {};
    };
    apply.onclick = function () { save(value()); };
    no.onclick = function () { if (cancel) cancel(); };
    var keys = function (e) {
      if (e.key === 'Enter' && e.target && e.target.tagName !== 'BUTTON') { e.preventDefault(); save(value()); }
      else if (e.key === 'Escape') { e.preventDefault(); if (cancel) cancel(); }
    };
    if (box.addEventListener) box.addEventListener('keydown', keys);
    box.focusFirst = function () { try { loc.focus(); } catch (e) {} };
    box.value = value;
    return box;
  }

  // ---- converting citations made with Zotero, EndNote or Mendeley ----
  // The panels read the other manager's citations from the document (Word: word/fields.js; Google
  // Docs: Zotero's links and named ranges), each a list of works {meta, options}. Lunta finds the
  // works in the library (/match), the writer confirms the papers to add, and only then is anything
  // written. A citation is converted only when every one of its works has a paper; the others stay
  // as they are and are listed.

  /** The JSON object starting at the first "{" from `from` (Zotero may put text after it). */
  function jsonAt(s, from) {
    s = String(s || '');
    var start = s.indexOf('{', from || 0);
    if (start < 0) return null;
    var depth = 0, inStr = false;
    for (var i = start; i < s.length; i++) {
      var c = s.charAt(i);
      if (inStr) {
        if (c === '\\') i++;
        else if (c === '"') inStr = false;
      } else if (c === '"') inStr = true;
      else if (c === '{') depth++;
      else if (c === '}' && --depth === 0) {
        try { return JSON.parse(s.slice(start, i + 1)); } catch (e) { return null; }
      }
    }
    return null;
  }

  function stripTags(s) {
    // the markup CSL-JSON allows in titles (<i>, <b>, <sup>, <sub>, <span style=…>, <sc>), not "<10 Hz"
    return String(s == null ? '' : s).replace(/<\/?(?:i|b|em|strong|sup|sub|sc|span)(?:\s[^>]*)?>/gi, '').replace(/&amp;/g, '&').replace(/&lt;/g, '<').replace(/&gt;/g, '>')
      .replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/\s+/g, ' ').trim();
  }

  function pad(n) { n = String(n); return n.length === 1 ? '0' + n : n; }

  /** A CSL-JSON date ({date-parts}, {raw}, {literal}) as "2020-03-01", "2020" or "". */
  function cslDate(d) {
    if (!d) return '';
    var parts = d['date-parts'] && d['date-parts'][0];
    if (parts && parts.length && /^\d{4}$/.test(String(parts[0]).trim())) {
      var out = String(parts[0]).trim();
      if (parts[1] && +parts[1] >= 1 && +parts[1] <= 12) out += '-' + pad(+parts[1]);
      if (parts[1] && parts[2] && +parts[2] >= 1 && +parts[2] <= 31) out += '-' + pad(+parts[2]);
      return out;
    }
    var y = /\b(1[5-9]\d\d|20\d\d)\b/.exec(String(d.raw || d.literal || d.season || ''));
    return y ? y[1] : '';
  }

  function cslName(n) {
    if (!n) return '';
    if (n.literal) return stripTags(n.literal);
    var family = [n['non-dropping-particle'], n.family].filter(Boolean).join(' ');
    var given = [n.given, n['dropping-particle']].filter(Boolean).join(' ');
    var suffix = n.suffix ? ', ' + n.suffix : '';
    return stripTags(given ? given + ' ' + family + suffix : family + suffix);
  }

  /** A work's details (as Lunta's API takes them) from CSL-JSON (Zotero's and Mendeley's itemData). */
  function cslMeta(d) {
    d = d || {};
    var get = function (k) { var v = d[k] != null ? d[k] : d[k.toLowerCase()]; return v == null ? '' : stripTags(v); };
    var m = { title: get('title'), authors: (d.author || []).map(cslName).filter(Boolean), date: cslDate(d.issued),
      journal: get('container-title'), volume: get('volume'), issue: get('issue'), pages: get('page'), publisher: get('publisher'),
      doi: get('DOI').replace(/^https?:\/\/(dx\.)?doi\.org\//i, '').replace(/^doi:\s*/i, ''), pmid: get('PMID'), pmcid: get('PMCID'), url: get('URL') };
    if (!m.authors.length && d.editor) m.authors = d.editor.map(cslName).filter(Boolean);
    // a web page or blog post (Zotero's "Web Page" and "Blog Post"): its type, and the day it was read
    var type = String(d.type || '').toLowerCase();
    if (type === 'webpage' || type === 'post-weblog' || type === 'post') {
      m.work_type = type === 'post' ? 'webpage' : type;
      m.accessed = cslDate(d.accessed);
    }
    // other works keep their type (Crossref's words, as Lunta stores them), so a thesis is cited
    // as one ("[Doctoral dissertation, Stockholm University]"), and a report or standard its number
    var types = { thesis: /master/i.test(String(d.genre || '')) ? 'mastersthesis' : 'dissertation', book: 'book', chapter: 'book-chapter',
      'paper-conference': 'proceedings-article', report: 'report', dataset: 'dataset', standard: 'standard' };
    // CSL's "article" is Zotero's Preprint, and other documents: a preprint only when it says so
    if (type === 'article' && /preprint|rxiv|research square|ssrn/i.test([d.genre, d.publisher, d['container-title']].join(' '))) types.article = 'posted-content';
    if (types.hasOwnProperty(type)) {
      m.work_type = types[type];
      if ((type === 'report' || type === 'standard') && !m.issue) m.issue = get('number');
    }
    if (!m.pmid) { var pm = /PMID:\s*(\d+)/i.exec(String(d.note || '')); if (pm) m.pmid = pm[1]; }
    Object.keys(m).forEach(function (k) { if (!m[k] || (Array.isArray(m[k]) && !m[k].length)) delete m[k]; });
    return m;
  }

  /** The options of a CSL cite item (locator, label, prefix, suffix, suppress-author, author-only). */
  function cslOptions(it) {
    return cleanOption({
      locator: it.locator != null ? stripTags(it.locator) : '', label: it.label || '',
      prefix: stripTags(it.prefix), suffix: stripTags(it.suffix),
      mode: it['suppress-author'] ? 'suppress' : it['author-only'] ? 'narrative' : ''
    });
  }

  /** The works of a CSL citation (Zotero's or Mendeley's field code JSON): [{meta, options}] or null. */
  function cslCitation(json) {
    if (!json || !Array.isArray(json.citationItems)) return null;
    return json.citationItems.map(function (it) {
      return { meta: cslMeta(it.itemData || {}), options: cslOptions(it) };
    });
  }

  /**
   * A Zotero code in Google Docs (named ranges "Z_F<key><nnn><part>", put together):
   * {kind: "cite", works} for "ITEM CSL_CITATION {…}", {kind: "bib"} for "BIBL …", or null.
   */
  function zoteroDocsCode(code) {
    code = String(code || '');
    if (/^BIBL\b/.test(code)) return { kind: 'bib' };
    if (!/^ITEM CSL_CITATION/.test(code)) return null;
    var works = cslCitation(jsonAt(code, 0));
    return works ? { kind: 'cite', works: works } : null;
  }

  /** Zotero's named ranges for one field key put together in order ("" when a part is missing). */
  function zoteroDocsJoin(names, key) {
    var prefix = 'Z_F' + key, parts = [];
    (names || []).forEach(function (n) {
      if (String(n).indexOf(prefix) !== 0) return;
      var i = parseInt(n.substr(prefix.length, 3), 10);
      if (!isNaN(i)) parts[i] = n.substr(prefix.length + 3);
    });
    for (var i = 0; i < parts.length; i++) if (parts[i] === undefined) return '';
    return parts.join('');
  }
  var ZOTERO_DOCS_URL = 'https://www.zotero.org/google-docs/?';

  /** A work's key for finding the same work in several citations: its DOI, else its title and year, else its PubMed id. */
  function workKey(m) {
    var doi = String(m.doi || '').toLowerCase().replace(/^https?:\/\/(dx\.)?doi\.org\//, '').trim();
    if (doi) return 'doi:' + doi;
    var t = String(m.title || '').toLowerCase().replace(/[^a-z0-9À-\uffff]+/g, '');
    if (t) return 't:' + t + ':' + String(m.date || '').slice(0, 4);
    // only a PubMed id (a ReadCube Papers citation whose bibliography entry wasn't found)
    return /^\d+$/.test(String(m.pmid || '').trim()) ? 'pmid:' + String(m.pmid).trim() : '';
  }

  /**
   * The conversion worked out from the citations found ([{works: [{meta, options}], text, source}])
   * and Lunta's /match answer for `plan.works` (in that order): {citations, works: [{key, meta,
   * id, how}], unusable (works with nothing to find them by)}. Call convertPlan(found) first for the
   * works to ask about, then convertPlan(found, matches).
   */
  function convertPlan(found, matches) {
    var works = [], byKey = {};
    (found || []).forEach(function (c) {
      (c.works || []).forEach(function (w) {
        var k = workKey(w.meta || {});
        if (!k) return;
        if (!byKey.hasOwnProperty(k)) { byKey[k] = works.length; works.push({ key: k, meta: w.meta, id: '', how: '' }); }
      });
    });
    (matches || []).forEach(function (m, i) { if (works[i] && m && m.id) { works[i].id = m.id; works[i].how = m.how || ''; } });
    return { citations: found || [], works: works, byKey: byKey };
  }

  /** "12 citations, 34 papers: 30 in your library, 4 to add" */
  function convertSummary(plan) {
    var n = plan.citations.length, w = plan.works.length;
    var have = plan.works.filter(function (x) { return x.id; }).length;
    var s = n + ' citation' + (n === 1 ? '' : 's') + ', ' + w + ' paper' + (w === 1 ? '' : 's') + ': ' + have + ' in your library';
    if (w - have) s += ', ' + (w - have) + ' to add';
    return s;
  }

  /**
   * What to write once the papers to add are added (`added`: {work key: library id}): {convert:
   * [{index, ids, options}], left: [{index, text, reason}]} — a citation is converted only when
   * every work in it has a paper.
   */
  function convertResolve(plan, added) {
    added = added || {};
    var out = { convert: [], left: [] };
    plan.citations.forEach(function (c, i) {
      var ids = [], options = {}, missing = '';
      (c.works || []).forEach(function (w) {
        var k = workKey(w.meta || {}), x = k ? plan.works[plan.byKey[k]] : null;
        // added: also a work the writer said isn't the library's paper found by a similar title
        var id = x ? (added[k] || x.id || '') : '';
        if (!id) { if (!missing) missing = (w.meta && w.meta.title) ? '“' + w.meta.title + '” isn’t in your library' : 'a work without a title or DOI'; return; }
        if (ids.indexOf(id) < 0) ids.push(id);
        if (w.options) options[id] = w.options;
      });
      if (!c.works || !c.works.length) missing = 'no details in the citation';
      if (missing) out.left.push({ index: i, text: c.text || '', reason: missing });
      else out.convert.push({ index: i, ids: ids, options: cleanOptions(options, ids) });
    });
    return out;
  }

  /**
   * The review before converting, in `box`: the summary, the papers to add (each can be unticked),
   * the papers found only by a similar title (each can be unticked: then it's added as a paper of
   * its own), what can't be converted, and Convert / Cancel. `onConvert(keysToAdd)`; nothing is
   * written before.
   */
  function convertReview(doc, box, plan, extra, onConvert, onCancel) {
    box.innerHTML = '';
    var add = plan.works.filter(function (w) { return !w.id; });
    var el = function (tag, cls, text) { var e = doc.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
    box.appendChild(el('p', 'cv-sum', convertSummary(plan) + '.'));
    var checks = [];
    if (add.length) {
      box.appendChild(el('div', 'cv-h', 'To add to your library'));
      add.forEach(function (w) {
        var row = el('label', 'cv-row');
        var cb = el('input'); cb.type = 'checkbox'; cb.checked = true;
        checks.push({ cb: cb, key: w.key });
        var t = el('span', 'cv-t');
        t.textContent = (w.meta.title || (w.meta.doi ? 'doi:' + w.meta.doi : w.meta.pmid ? 'PMID ' + w.meta.pmid : 'Untitled')) + ' · ' + hitMeta({ authors: w.meta.authors, year: String(w.meta.date || '').slice(0, 4), journal: w.meta.journal });
        row.appendChild(cb); row.appendChild(t);
        box.appendChild(row);
      });
    }
    // found by first author, year and a similar title only: a companion paper may look the same
    var close = plan.works.filter(function (w) { return w.id && w.how === 'close'; });
    var notSame = [];
    if (close.length) {
      box.appendChild(el('div', 'cv-h', 'Found in your library by a similar title (untick any that is another paper: it’s added instead)'));
      close.forEach(function (w) {
        var row = el('label', 'cv-row');
        var cb = el('input'); cb.type = 'checkbox'; cb.checked = true;
        notSame.push({ cb: cb, key: w.key });
        var t = el('span', 'cv-t');
        t.textContent = (w.meta.title || (w.meta.doi ? 'doi:' + w.meta.doi : w.meta.pmid ? 'PMID ' + w.meta.pmid : 'Untitled')) + ' · ' + hitMeta({ authors: w.meta.authors, year: String(w.meta.date || '').slice(0, 4), journal: w.meta.journal });
        row.appendChild(cb); row.appendChild(t);
        box.appendChild(row);
      });
    }
    (extra || []).forEach(function (line) { box.appendChild(el('p', 'cv-note', line)); });
    box.appendChild(el('p', 'cv-note', 'Nothing changes until you click Convert. A citation whose papers aren’t all in your library (or added now) stays as it is and is listed afterwards. Keep a copy of the document first: File › Save a Copy in Word; Google Docs keeps the old version in its version history.'));
    var b = el('div', 'buttons');
    var go = el('button', 'primary btn cv-go', 'Convert'), no = el('button', 'btn cv-no', 'Cancel');
    go.onclick = function () {
      onConvert(checks.filter(function (c) { return c.cb.checked; }).concat(notSame.filter(function (c) { return !c.cb.checked; })).map(function (c) { return c.key; }));
    };
    no.onclick = function () { onCancel(); };
    b.appendChild(go); b.appendChild(no);
    box.appendChild(b);
    return { go: go, checks: checks, close: notSame };
  }

  /** What the panel says after converting. */
  function convertDone(n, left, added) {
    var s = 'Converted ' + n + ' citation' + (n === 1 ? '' : 's') + (added ? ' (' + added + ' paper' + (added === 1 ? '' : 's') + ' added to your library)' : '') + '.';
    if (left.length) s += ' ' + left.length + ' left as they were: ' + left.slice(0, 5).map(function (l) { return (l.text ? '“' + l.text + '”: ' : '') + l.reason; }).join('; ') + (left.length > 5 ? '; …' : '') + '.';
    return s;
  }

  // ---- the writer's text inside a citation ----
  // Word puts what is typed right after a citation (at the end of its content control) inside the
  // control; Update All would then write the citation over it. Such text is found here and kept,
  // outside the citation: "28 with GSEApy" is the citation "28" and the writer's " with GSEApy".

  var NUMBER_RUN = /\d+(?:\s*[-\u2010-\u2015,;]\s*\d+)*/g;
  /** The text with each run of numbers as "#" ("1–3, 5" is one run), and where each of its characters came from. */
  function numberSkeleton(s) {
    var out = '', at = [], last = 0, m;
    NUMBER_RUN.lastIndex = 0;
    while ((m = NUMBER_RUN.exec(s))) {
      for (var i = last; i < m.index; i++) { out += s.charAt(i); at.push(i); }
      out += '#'; at.push(m.index);
      last = m.index + m[0].length;
    }
    for (var j = last; j < s.length; j++) { out += s.charAt(j); at.push(j); }
    at.push(s.length);
    return { s: out, at: at };
  }
  function balanced(s) {
    var depth = 0;
    for (var i = 0; i < s.length; i++) {
      var c = s.charAt(i);
      if (c === '(' || c === '[') depth++;
      else if (c === ')' || c === ']') { if (--depth < 0) return false; }
    }
    return depth === 0;
  }

  /**
   * The writer's text inside a citation's control (`text`, as it is now) around the citation
   * (`cite`, as Lunta writes it now: renumbered, maybe in another style): {before, after}, or null
   * when it is all citation. The citation is found as it is, else with other numbers ("28 with
   * GSEApy" → "27"), else as the citation the text starts with ("(Smith, 2020) and"), and only
   * where words begin and end, never cutting a bracket in two: a citation in another style
   * ("(Smith, 2020)" → "4") stays all citation.
   */
  function strayText(text, cite) {
    text = String(text || ''); cite = String(cite || '');
    if (!text || !cite || text === cite) return null;
    var word = /[0-9A-Za-z\u00C0-\u024F]/;
    var split = function (i, n) {
      var before = text.slice(0, i), after = text.slice(i + n);
      if (!/\S/.test(before + after) || !balanced(before) || !balanced(after)) return null;
      if (before && word.test(before.charAt(before.length - 1)) && word.test(text.charAt(i))) return null;
      if (after && word.test(after.charAt(0)) && word.test(text.charAt(i + n - 1))) return null;
      return { before: before, after: after };
    };
    var i = text.indexOf(cite);
    var found = i >= 0 ? split(i, cite.length) : null;
    if (found) return found;
    var t = numberSkeleton(text), c = numberSkeleton(cite), k = t.s.indexOf(c.s);
    if (k >= 0) {
      found = split(t.at[k], t.at[k + c.s.length] - t.at[k]);
      if (found) return found;
    }
    var lead = /^\s*(?:\([^()]*\)|\[[^[\]]*\]|\d+(?:\s*[-\u2010-\u2015,;]\s*\d+)*)/.exec(text);
    if (lead && lead[0].length < text.length) {
      var rest = text.slice(lead[0].length).trim();
      if (/[A-Za-z\u00C0-\u024F]/.test(rest) && cite.indexOf(rest) < 0) return split(0, lead[0].length);
    }
    return null;
  }

  /** What the panel says of the text found inside citations and kept after them. */
  function strayNote(list) {
    if (!list.length) return '';
    var shown = list.slice(0, 3).map(function (s) { return '“' + [s.before.trim(), s.after.trim()].filter(Boolean).join(' … ') + '”'; }).join(', ');
    return 'Text typed inside ' + (list.length === 1 ? 'a citation' : list.length + ' citations') + ' was kept, outside ' + (list.length === 1 ? 'it' : 'them') + ': ' + shown + (list.length > 3 ? ', …' : '') + '.';
  }

  // ---- Convert Citations to Plain Text: for the version you submit ----

  var PLAIN_WARNING = 'This can’t be undone. Every Lunta citation and the bibliography become ordinary text, as they look now (superscript and italics kept), ' +
    'and the copy of the cited papers Lunta keeps in the document is removed: Lunta can’t update them any more. ' +
    'Save a copy of the document first and do this on the copy, for the version you submit.';

  /** What the panel says after converting to plain text. */
  function plainDone(cites, bib) {
    if (!cites && !bib) return 'This document has no Lunta citations or bibliography.';
    var what = [];
    if (cites) what.push(cites + ' citation' + (cites === 1 ? '' : 's'));
    if (bib) what.push('the bibliography');
    return 'Converted ' + what.join(' and ') + ' to plain text. The document has no Lunta citations now.';
  }

  // ---- Check Citations (Lunta's /claims; core/src/claims) ----
  // For each citation, the sentence it is in and the cited papers' passages that best match it,
  // with (when Lunta has an on-device model) a suggested verdict whose quotes are checked word for
  // word against the paper. Lunta proposes, the writer decides: "Looks right" or "Dismiss" per
  // citation, remembered on this computer. Nothing in the document changes.

  var CLAIM_VERDICTS = ['contradicted', 'versionChanged', 'unresolved', 'notFound', 'partly', 'possible', 'noText', 'supported'];
  var CLAIM_NAMES = { supported: 'supported', partly: 'partly supported', contradicted: 'contradicted', notFound: 'not found in the paper',
    possible: 'possible support', noText: 'no text to check', noMatch: 'no matching passage',
    versionChanged: 'version may have changed', unresolved: 'not sure which paper' };
  var CLAIM_PRIVACY = 'Checked on this computer by Lunta: the sentences and the papers stay on it, nothing is sent anywhere.';
  var CLAIM_PRINCIPLE = 'Lunta proposes, you decide: for each citation, the passages of the cited paper that best match the sentence, and, with an on-device model, a suggested verdict whose quotes are checked word for word against the paper. It can be wrong: read the passages.';

  /**
   * The citations to check, from paragraphs as the panel reads them: [{text, cites: [{text, ids}]}]
   * (a paragraph's text as shown, its citations in order, each as its text shows). Each citation
   * is found in its paragraph after the one before it: [{ids, text, start, end, others, before,
   * cite, key}] (offsets are JavaScript's, UTF-16, as Lunta wants them). `before`: the paragraph before.
   */
  function claimSites(paras) {
    var out = [], prev = '';
    (paras || []).forEach(function (p) {
      var text = String(p.text || ''), at = 0, spans = [];
      (p.cites || []).forEach(function (c) {
        var t = String(c.text || '');
        if (!t) return;
        var i = text.indexOf(t, at);
        if (i < 0) return;
        spans.push({ start: i, end: i + t.length, ids: unique(c.ids), cite: t });
        at = i + t.length;
      });
      spans.forEach(function (s, k) {
        if (!s.ids.length) return;
        out.push({ ids: s.ids, text: text, start: s.start, end: s.end, cite: s.cite, before: prev,
          others: spans.filter(function (o, j) { return j !== k; }).map(function (o) { return [o.start, o.end]; }) });
      });
      if (text.trim()) prev = text;
    });
    return out;
  }

  /** What to ask Lunta for a citation (POST /claims); `links`: the store's (the writer's choices about versions). */
  function claimBody(site, store, judge, links) {
    var body = { text: clip(site.text, 20000), start: site.start, end: site.end, others: site.others || [], before: clip(site.before || '', 20000),
      ids: site.ids, papers: detailsFor(store, site.ids), judge: judge !== false };
    var d = decisionsFor(links, site.ids);
    if (d) body.decisions = d;
    return body;
  }

  // ---- decisions about citations (Looks right, Dismiss) ----
  // Kept under a keyed digest of the papers and the sentence checked (HMAC-SHA-256 with a random
  // key of this browser's or add-in's own), never the sentence itself: a manuscript's sentences
  // stay out of the storage. Forgotten at Disconnect (forgetClaims).

  function sha256(bytes) {
    var K = [0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
      0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
      0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
      0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
      0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
      0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2];
    var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    var n = bytes.length, total = ((n + 9 + 63) >> 6) << 6, m = new Array(total), i, j;
    for (i = 0; i < total; i++) m[i] = i < n ? bytes[i] : 0;
    m[n] = 0x80;
    var bits = n * 8;
    for (i = 0; i < 8; i++) { m[total - 1 - i] = bits & 0xff; bits = Math.floor(bits / 256); }
    var w = new Array(64);
    for (var off = 0; off < total; off += 64) {
      for (i = 0; i < 16; i++) w[i] = (m[off + 4 * i] << 24) | (m[off + 4 * i + 1] << 16) | (m[off + 4 * i + 2] << 8) | m[off + 4 * i + 3];
      for (i = 16; i < 64; i++) {
        var x = w[i - 15], y = w[i - 2];
        var s0 = ((x >>> 7) | (x << 25)) ^ ((x >>> 18) | (x << 14)) ^ (x >>> 3);
        var s1 = ((y >>> 17) | (y << 15)) ^ ((y >>> 19) | (y << 13)) ^ (y >>> 10);
        w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0;
      }
      var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
      for (i = 0; i < 64; i++) {
        var S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
        var t1 = (h + S1 + ((e & f) ^ (~e & g)) + K[i] + w[i]) | 0;
        var S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
        var t2 = (S0 + ((a & b) ^ (a & c) ^ (b & c))) | 0;
        h = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2) | 0;
      }
      H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
      H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
    }
    var out = [];
    for (i = 0; i < 8; i++) for (j = 3; j >= 0; j--) out.push((H[i] >>> (8 * j)) & 0xff);
    return out;
  }
  function utf8Bytes(s) {
    var t = unescape(encodeURIComponent(String(s))), out = new Array(t.length);
    for (var i = 0; i < t.length; i++) out[i] = t.charCodeAt(i);
    return out;
  }
  function hexOf(bytes) { return bytes.map(function (b) { return (b < 16 ? '0' : '') + b.toString(16); }).join(''); }
  /** HMAC-SHA-256 of a text under a key (both UTF-8), as hex. */
  function hmacSha256Hex(key, text) {
    var k = utf8Bytes(key);
    if (k.length > 64) k = sha256(k);
    var inner = [], outer = [];
    for (var i = 0; i < 64; i++) { var b = k[i] || 0; inner.push(b ^ 0x36); outer.push(b ^ 0x5c); }
    return hexOf(sha256(outer.concat(sha256(inner.concat(utf8Bytes(text))))));
  }

  var claimSecretInMemory = null;
  function randomHex(n) {
    var a = [], c = (typeof crypto !== 'undefined' && crypto.getRandomValues) ? crypto : null;
    if (c) { var u = new Uint8Array(n); c.getRandomValues(u); for (var i = 0; i < n; i++) a.push(u[i]); }
    else for (var j = 0; j < n; j++) a.push(Math.floor(Math.random() * 256));
    return hexOf(a);
  }
  /** This browser's (add-in's) key for the digests, made the first time. */
  function claimSecret() {
    var s = storage(), k = null;
    try { k = s && s.getItem('luntaClaimsKey'); } catch (e) { k = null; }
    if (/^[0-9a-f]{64}$/.test(k || '')) return k;
    if (!s) return claimSecretInMemory || (claimSecretInMemory = randomHex(32));
    k = randomHex(32);
    try { s.setItem('luntaClaimsKey', k); } catch (e) { return claimSecretInMemory || (claimSecretInMemory = k); }
    return k;
  }
  function plainClaimKey(ids, claim) { return unique(ids).join(',') + '|' + String(claim || '').replace(/\s+/g, ' ').trim(); }
  function digestOf(plain) { return 'h1:' + hmacSha256Hex(claimSecret(), plain).slice(0, 32); }
  /** Where a decision about a citation is remembered: a keyed digest of its papers and the sentence checked. */
  function claimKey(ids, claim) { return digestOf(plainClaimKey(ids, claim)); }

  function saveClaims(all) { try { storage().setItem('luntaClaims', JSON.stringify(all)); } catch (e) {} }
  function claimDecisions() {
    var all;
    try { all = JSON.parse((storage() && storage().getItem('luntaClaims')) || '{}') || {}; } catch (e) { return {}; }
    // an earlier version kept "ids|sentence": the same decisions under their digests, the sentences gone
    var keys = Object.keys(all), old = keys.filter(function (k) { return k.indexOf('h1:') !== 0; });
    if (!old.length) return all;
    var out = {};
    keys.forEach(function (k) {
      if (k.indexOf('h1:') === 0) { out[k] = all[k]; return; }
      var bar = k.indexOf('|');
      if (bar < 0 || (all[k] !== 'right' && all[k] !== 'dismissed')) return;
      out[digestOf(plainClaimKey(k.slice(0, bar).split(','), k.slice(bar + 1)))] = all[k];
    });
    saveClaims(out);
    return out;
  }
  /** Remembers "right" (Looks right), "dismissed", or nothing (null). At most 2,000 kept. */
  function rememberClaim(key, state) {
    var all = claimDecisions();
    if (state) all[key] = state; else delete all[key];
    var keys = Object.keys(all);
    if (keys.length > 2000) keys.slice(0, keys.length - 2000).forEach(function (k) { delete all[k]; });
    saveClaims(all);
    return all;
  }
  /**
   * Checks the citations one after another: ask(body) → Lunta's answer (a promise); progress(i, n)
   * before each; stopped() true ends early. → [{site, answer | null, error | null}].
   */
  function runClaims(sites, ask, progress, stopped, store, judge, links) {
    var out = [], i = 0;
    function next() {
      if (i >= sites.length || (stopped && stopped())) return Promise.resolve(out);
      var s = sites[i];
      if (progress) progress(i, sites.length);
      i++;
      return Promise.resolve().then(function () { return ask(claimBody(s, store, judge, links)); }).then(function (a) {
        out.push({ site: s, answer: a, error: null });
      }, function (e) {
        if (e && e.kind === 'offline') throw e;
        out.push({ site: s, answer: null, error: (e && e.message) || String(e) });
      }).then(next);
    }
    return next();
  }

  /** Forgets every decision and the key (Disconnect). */
  function forgetClaims() {
    var s = storage();
    claimSecretInMemory = null;
    if (!s) return;
    ['luntaClaims', 'luntaClaims2', 'luntaClaimsKey'].forEach(function (k) {
      try { if (s.removeItem) s.removeItem(k); else s.setItem(k, ''); } catch (e) {}
    });
  }

  // ---- approvals that survive revisions (luntaClaims2) ----
  // A decision is kept under a keyed digest of the citation's papers (in any order) and its
  // sentence as Lunta places it (`placed`: this citation's place in it, the other citations taken
  // out, case and symbols as written; core/src/claims/stamps.rs). So a coauthor's comma or an
  // unrelated citation added keeps an approval, while a swapped citation, a changed sign, unit or
  // genotype is a new sentence to decide on. With "Looks right" is kept, per paper, what it rested
  // on (Lunta's stamp): the paper's identity and notices (as keyed digests too), which text was
  // checked, its fingerprint and the evidence sentences' hashes. When the manuscript is checked
  // again, an approval whose paper was switched, got a notice, or whose approved sentences are no
  // longer in its text needs review again. Its own storage key: older versions never read or
  // change it (their migration drops what they don't know in luntaClaims). Forgotten at Disconnect.

  var CLAIMS2 = 'luntaClaims2', MAX_CLAIMS = 2000;
  function keyed(what) { return hmacSha256Hex(claimSecret(), what); }
  /** Where a decision is kept now: the sorted papers and the placed sentence (else, from an older Lunta, the claim). */
  function claimKey2(ids, answer) {
    answer = answer || {};
    var sorted = unique(ids).slice().sort().join(',');
    var placed = String(answer.placed || '').replace(/\s+/g, ' ').trim();
    var what = placed ? 'p|' + sorted + '|' + placed : 'c|' + sorted + '|' + String(answer.claim || '').replace(/\s+/g, ' ').trim();
    return 'h2:' + keyed(what).slice(0, 32);
  }
  function checkValue() { return keyed('luntaClaims2').slice(0, 8); }
  /** The decisions kept now: {key: {d: "right" | "dismissed", at, o: "review" | "baseline", p: {paper digest: stamp}}}. */
  function claimDecisions2() {
    var raw, s = storage();
    try { raw = JSON.parse((s && s.getItem(CLAIMS2)) || '{}') || {}; } catch (e) { return {}; }
    // made with another key (Disconnect in an older version took the key): unreadable, so none
    if (!raw || raw.k !== checkValue() || typeof raw.d !== 'object' || !raw.d) return {};
    return raw.d;
  }
  function saveClaims2(all) {
    var keys = Object.keys(all);
    if (keys.length > MAX_CLAIMS) {
      keys.sort(function (a, b) { return (all[a].at || 0) - (all[b].at || 0); });
      keys.slice(0, keys.length - MAX_CLAIMS).forEach(function (k) { delete all[k]; });
    }
    try { storage().setItem(CLAIMS2, JSON.stringify({ v: 2, k: checkValue(), d: all })); } catch (e) {}
  }
  function identityOf(st) { return String(st.doi || '').toLowerCase() + '|' + (st.switchedAt || 0); }
  function noticesOf(st) { return (st.notices || []).map(function (n) { return n.kind + ':' + String(n.doi || '').toLowerCase(); }).sort().join(';'); }
  /** A result's stamp as kept: the identity and notices as keyed digests, the rest as Lunta gave it. */
  function keptStamp(st) {
    return { s: st.source || '', i: keyed('i|' + identityOf(st)).slice(0, 16), n: keyed('n|' + noticesOf(st)).slice(0, 16),
      t: st.text || '', e: (st.evidence || []).slice(0, 12) };
  }
  function paperKey(id) { return keyed('paper|' + id).slice(0, 16); }
  /** What a decision keeps for an answer: per paper the stamp, for those Lunta gave one. */
  function stampsOf(answer) {
    var p = {};
    ((answer && answer.results) || []).forEach(function (r) { if (r.stamp) p[paperKey(r.id)] = keptStamp(r.stamp); });
    return p;
  }
  /**
   * Remembers a decision about a checked citation (an item: {site, answer}): "right" with what it
   * rested on, "dismissed", or nothing (null; the earlier version's decision goes too). `origin`
   * "baseline": Track Current Evidence for an approval made before evidence was kept.
   */
  function decideClaim(it, state, origin) {
    var all = claimDecisions2(), key = claimKey2(it.site.ids, it.answer);
    if (state) all[key] = { d: state, at: Date.now(), o: origin || 'review', p: state === 'right' ? stampsOf(it.answer) : {} };
    else {
      delete all[key];
      var old = claimKey(it.site.ids, it.answer.claim);
      if (claimDecisions()[old]) rememberClaim(old, null);
    }
    saveClaims2(all);
    return all;
  }

  function longDay(d) {
    var m = /^(\d{4})-(\d{2})(?:-(\d{2}))?/.exec(String(d || ''));
    if (!m) return String(d || '');
    var months = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
    return (m[3] ? Number(m[3]) + ' ' : '') + months[Number(m[2]) - 1] + ' ' + m[1];
  }
  function noticeWords(st) {
    return (st.notices || []).map(function (n) { return (n.label || n.kind) + (n.date ? ' (' + longDay(n.date) + ')' : ''); }).join(', ');
  }

  /** What changed for one paper since it was approved: [reason] ([] nothing). `recheck`: Lunta's answer for its approved sentences. */
  function stampChanges(kept, st, label, recheck) {
    var out = [], who = label ? label + ': ' : '';
    if (!kept) return [who + 'not tracked when it was approved'];
    if (kept.s !== st.source) {
      if (st.source === 'missing') out.push(who + 'no longer in your Lunta library');
      else if (st.source === 'fullText') out.push(who + 'the full text is in Lunta now (only the abstract was checked)');
      else if (kept.s === 'fullText') out.push(who + 'the full text that was checked is no longer in Lunta');
      else out.push(who + 'Lunta has no text of it now');
    }
    if (kept.i !== keyed('i|' + identityOf(st)).slice(0, 16)) {
      out.push(who + ((st.switchedAt || 0) > 0 ? 'switched to its published version since it was approved' : 'its DOI changed since it was approved'));
    }
    if (kept.n !== keyed('n|' + noticesOf(st)).slice(0, 16)) {
      out.push(who + ((st.notices || []).length ? 'new notice: ' + noticeWords(st) : 'its notices changed'));
    }
    if (!out.length && kept.t !== (st.text || '')) {
      var e = (kept.e || []).join(',');
      if (!e) out.push(who + 'its text changed since it was approved');
      else if (!recheck || recheck.e !== e) out.push(who + 'its text changed, and the approved passages couldn’t be checked again');
      else if (!recheck.ok) out.push(who + 'a passage it was approved on is no longer in its text');
    }
    return out;
  }

  /**
   * Where a checked citation stands: {state: "new" | "right" | "changed" | "untracked" |
   * "dismissed", why: [reason], origin}. "right": approved, and its evidence is unchanged;
   * "changed": approved before, but its evidence changed (needs review); "untracked": approved by
   * an earlier version, which kept no evidence. `legacy`: the earlier version's decisions (else
   * this storage's).
   */
  function claimState(it, decisions2, legacy) {
    var a = it && it.answer;
    if (!a) return { state: 'none', why: [] };
    decisions2 = decisions2 || claimDecisions2();
    var d = decisions2[claimKey2(it.site.ids, a)];
    var results = a.results || [];
    if (d && d.d === 'dismissed') return { state: 'dismissed', why: [] };
    if (d && d.d === 'right') {
      var why = [];
      var untracked = !results.some(function (r) { return r.stamp; }) || !Object.keys(d.p || {}).length;
      if (untracked && results.length) return { state: 'untracked', why: [], origin: d.o };
      results.forEach(function (r) {
        if (!r.stamp) return;
        why = why.concat(stampChanges((d.p || {})[paperKey(r.id)], r.stamp, results.length > 1 ? (r.label || 'A paper') : '', (it.recheck || {})[r.id]));
      });
      return { state: why.length ? 'changed' : 'right', why: why, origin: d.o, at: d.at };
    }
    // decided in an earlier version (no evidence kept): reopened when the paper was switched or has a notice
    var old = (legacy || claimDecisions())[claimKey(it.site.ids, a.claim)];
    if (old === 'dismissed') return { state: 'dismissed', why: [], origin: 'legacy' };
    if (old === 'right') {
      var since = [];
      results.forEach(function (r) {
        var st = r.stamp;
        if (!st) return;
        var who = results.length > 1 ? (r.label || 'A paper') + ': ' : '';
        if ((st.switchedAt || 0) > 0) since.push(who + 'switched to its published version');
        if ((st.notices || []).length) since.push(who + 'has a notice: ' + noticeWords(st));
      });
      if (since.length) return { state: 'changed', why: since, origin: 'legacy' };
      return { state: 'untracked', why: [], origin: 'legacy' };
    }
    return { state: 'new', why: [] };
  }
  function needsReview(s) { return s === 'new' || s === 'changed'; }

  /**
   * Check Citations, for a manuscript that may have been checked before: every citation first
   * without the model (quick; Lunta's stamps), then, in one request, whether the approved
   * passages are still in the papers whose text changed, then the on-device model only for the
   * citations that need review (new ones and those whose evidence changed), unless opts.judge is
   * false or Lunta turns out to have no model. progress(i, n, phase): "check" | "recheck" | "model".
   * opts.recheckAll: the model for every citation. → the items, as runClaims, each with `prior`
   * (where it stood before this check) and, after the model, `judgedAgain`.
   */
  function checkClaims(sites, ask, progress, stopped, store, opts) {
    opts = opts || {};
    var phase = function (p) { return function (i, n) { if (progress) progress(i, n, p); }; };
    // nothing decided on this computer yet: one pass, as before
    if (opts.judge !== false && !Object.keys(claimDecisions2()).length && !Object.keys(claimDecisions()).length) {
      return runClaims(sites, ask, phase('check'), stopped, store, true, opts.links).then(function (items) {
        items.forEach(function (it) { if (it.answer) { it.prior = 'new'; it.judgedAgain = true; } });
        return items;
      });
    }
    return runClaims(sites, ask, phase('check'), stopped, store, false, opts.links).then(function (items) {
      var d2 = claimDecisions2(), list = [], seen = {}, papers = {};
      items.forEach(function (it) {
        var a = it.answer;
        if (!a) return;
        var d = d2[claimKey2(it.site.ids, a)];
        if (!d || d.d !== 'right') return;
        (a.results || []).forEach(function (r) {
          var kept = (d.p || {})[paperKey(r.id)], st = r.stamp;
          if (!kept || !st || kept.t === (st.text || '') || kept.s !== st.source || !(kept.e || []).length) return;
          var e = kept.e.join(','), k = r.id + '|' + e;
          if (!seen[k]) { seen[k] = []; list.push({ id: r.id, evidence: kept.e }); }
          seen[k].push(it);
          if (store && store[r.id] && store[r.id].m) papers[r.id] = store[r.id].m;
        });
      });
      var rechecked = Promise.resolve();
      if (list.length && !(stopped && stopped())) {
        phase('recheck')(0, list.length);
        rechecked = Promise.resolve().then(function () { return ask({ revalidate: list, papers: papers }); }).then(function (r) {
          ((r && r.papers) || []).forEach(function (p, i) {
            var q = list[i];
            if (!q || p.id !== q.id) return;
            var e = q.evidence.join(','), ok = (p.present || []).length === q.evidence.length && p.present.every(Boolean);
            seen[q.id + '|' + e].forEach(function (it) { (it.recheck = it.recheck || {})[q.id] = { e: e, ok: ok }; });
          });
        }, function (e) { if (e && e.kind === 'offline') throw e; });
      }
      return rechecked.then(function () {
        var legacy = claimDecisions();
        items.forEach(function (it) { if (it.answer) it.prior = claimState(it, d2, legacy).state; });
        if (opts.judge === false) return items;
        var todo = items.filter(function (it) {
          var a = it.answer;
          if (!a || !(opts.recheckAll || needsReview(it.prior))) return false;
          return (a.results || []).some(function (r) { return (r.source === 'fullText' || r.source === 'abstract') && (r.passages || []).length; });
        });
        var i = 0, misses = 0;
        function next() {
          if (i >= todo.length || (stopped && stopped())) return Promise.resolve(items);
          var it = todo[i];
          phase('model')(i, todo.length);
          i++;
          return Promise.resolve().then(function () { return ask(claimBody(it.site, store, true, opts.links)); }).then(function (a) {
            if (!a) return;
            it.answer = a; it.judgedAgain = true;
            misses = a.judged ? 0 : misses + 1;
          }, function (e) {
            if (e && e.kind === 'offline') throw e;   // else the answer without the model stays
          }).then(function () { return misses >= 2 ? items : next(); });   // no model in Lunta after all: the rest as they are
        }
        return next();
      });
    });
  }

  /** What the panels say while checking (checkClaims' progress). */
  function claimProgress(i, n, phase) {
    if (phase === 'recheck') return 'Checking whether the approved passages are still in ' + n + ' paper' + (n === 1 ? '' : 's') + '…';
    if (phase === 'model') return 'Asking the on-device model about citation ' + (i + 1) + ' of ' + n + '…';
    return 'Checking citation ' + (i + 1) + ' of ' + n + '…';
  }

  /**
   * Track Current Evidence: approvals from an earlier version (no evidence kept) kept as approved,
   * with what they rest on now. Only those shown as untracked. → how many.
   */
  function trackCurrentEvidence(items) {
    var d2 = claimDecisions2(), legacy = claimDecisions(), n = 0;
    items.forEach(function (it) {
      if (!it.answer || claimState(it, d2, legacy).state !== 'untracked') return;
      if (!(it.answer.results || []).some(function (r) { return r.stamp; })) return;
      d2[claimKey2(it.site.ids, it.answer)] = { d: 'right', at: Date.now(), o: 'baseline', p: stampsOf(it.answer) };
      n++;
    });
    if (n) saveClaims2(d2);
    return n;
  }

  /** The verdict's class and name: "Not found in this paper" is the model's; without one, "No matching passage". */
  function claimVerdict(r) {
    var v = r && r.verdict;
    if (v === 'notFound' && !r.byModel) return { cls: 'none', name: 'No matching passage', key: 'noMatch' };
    var names = { supported: 'Supported', partly: 'Partly supported', contradicted: 'Contradicted', notFound: 'Not found in this paper',
      possible: 'Possible support', noText: 'No text to check', versionChanged: 'Version may have changed', unresolved: 'Which paper? Not checked' };
    var cls = { supported: 'ok', partly: 'part', contradicted: 'bad', notFound: 'none', possible: 'maybe', noText: 'none', versionChanged: 'maybe', unresolved: 'none' };
    return { cls: cls[v] || 'none', name: r.verdictLabel || names[v] || 'Checked', key: v || 'noText' };
  }

  /**
   * How the citations came out: {citations, checked, papers, byVerdict: {key: n}, judged, right,
   * dismissed, failed, open (need review), untracked, prior: {state: n} (before this check),
   * revisited (any decided before)}. `decisions`: the earlier version's (else this storage's).
   */
  function claimCounts(items, decisions) {
    var d2 = claimDecisions2(), legacy = decisions || claimDecisions();
    var c = { citations: items.length, checked: 0, papers: 0, byVerdict: {}, judged: false, right: 0, dismissed: 0, failed: 0,
      open: 0, untracked: 0, prior: { right: 0, changed: 0, 'new': 0, untracked: 0, dismissed: 0 }, revisited: false };
    items.forEach(function (it) {
      if (!it.answer) { c.failed++; return; }
      c.checked++;
      if (it.answer.judged) c.judged = true;
      var st = claimState(it, d2, legacy).state;
      if (st === 'right' || st === 'untracked') c.right++;
      if (st === 'untracked') c.untracked++;
      if (st === 'dismissed') c.dismissed++;
      if (needsReview(st)) c.open++;
      if (it.prior && it.prior in c.prior) {
        c.prior[it.prior]++;
        if (it.prior !== 'new') c.revisited = true;
      }
      (it.answer.results || []).forEach(function (r) {
        c.papers++;
        var k = claimVerdict(r).key;
        c.byVerdict[k] = (c.byVerdict[k] || 0) + 1;
      });
    });
    return c;
  }

  /** A manuscript checked again: "61 unchanged · 3 evidence changes · 8 new · 12 untracked" ("" the first time). */
  function revisionSummary(c) {
    if (!c.revisited) return '';
    var p = c.prior, parts = [];
    if (p.right) parts.push(p.right + ' unchanged');
    if (p.changed) parts.push(p.changed + ' evidence change' + (p.changed === 1 ? '' : 's'));
    if (p['new']) parts.push(p['new'] + ' new');
    if (p.untracked) parts.push(p.untracked + ' untracked');
    if (p.dismissed) parts.push(p.dismissed + ' dismissed before');
    return parts.join(' · ');
  }

  /** "12 citations checked (14 papers): 7 supported, 2 partly supported, … · 3 marked Looks right", after revisionSummary when there is one. */
  function claimSummary(c) {
    var s = c.checked + ' citation' + (c.checked === 1 ? '' : 's') + ' checked';
    if (c.papers !== c.checked) s += ' (' + c.papers + ' paper' + (c.papers === 1 ? '' : 's') + ')';
    var parts = [];
    ['supported', 'partly', 'contradicted', 'notFound', 'noMatch', 'possible', 'noText', 'versionChanged', 'unresolved'].forEach(function (k) {
      if (c.byVerdict[k]) parts.push(c.byVerdict[k] + ' ' + CLAIM_NAMES[k]);
    });
    if (parts.length) s += ': ' + parts.join(', ');
    var tail = [];
    if (c.right) tail.push(c.right + ' marked Looks right');
    if (c.dismissed) tail.push(c.dismissed + ' dismissed');
    if (c.failed) tail.push(c.failed + ' couldn’t be checked');
    s += tail.length ? ' · ' + tail.join(', ') : '';
    var rev = c.prior ? revisionSummary(c) : '';
    return rev ? rev + '. ' + s : s;
  }

  /** The lunta:// link's paper, words and highlight: {id, find, highlight}. */
  function parseOpenLink(link) {
    var m = /^lunta:\/\/open\?(.*)$/.exec(String(link || ''));
    if (!m) return null;
    var out = { id: '', find: '', highlight: '' };
    m[1].split('&').forEach(function (kv) {
      var i = kv.indexOf('='), k = i < 0 ? kv : kv.slice(0, i), v = i < 0 ? '' : kv.slice(i + 1);
      try { v = decodeURIComponent(v.replace(/\+/g, ' ')); } catch (e) {}
      if (k === 'id') out.id = v; else if (k === 'find') out.find = v; else if (k === 'highlight') out.highlight = v;
    });
    return out.id ? out : null;
  }

  /** Most in need of a look first: contradicted, not found, partly, possible; supported last. */
  function claimRank(it) {
    if (!it.answer) return 1;
    var rs = it.answer.results || [];
    if (!rs.length) return 4;
    return Math.min.apply(null, rs.map(function (r) { var i = CLAIM_VERDICTS.indexOf(r.verdict); return i < 0 ? 4 : i; }));
  }

  /**
   * The results in `box`: the summary, Needs Review (only the citations to look at: new ones and
   * approvals whose evidence changed) and Track Current Evidence (approvals from an earlier
   * version), what to know (privacy, model or not), and per citation the sentence, what changed
   * since it was approved, each paper's verdict badge, the model's reason, the quotes and passages
   * (click: the paper at that passage in Lunta, opts.open(link)), "Looks right" / "Dismiss".
   * opts: {open(link), onlyOpen, sort ('rank' | 'document'), changed()}. Returns {rows, counts}.
   */
  function claimsReview(doc, box, items, opts) {
    opts = opts || {};
    var d2 = claimDecisions2(), legacy = claimDecisions();
    var el = function (tag, cls, text) { var e = doc.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
    var redraw = function () { claimsReview(doc, box, items, opts); if (opts.changed) opts.changed(); };
    box.innerHTML = '';
    var counts = claimCounts(items, legacy);
    box.appendChild(el('p', 'cl-sum', claimSummary(counts) + '.'));
    if (counts.checked) {
      var tools = el('div', 'cl-tools');
      var only = el('button', 'btn cl-only' + (opts.onlyOpen ? ' on' : ''), opts.onlyOpen ? 'Show All' : 'Needs Review (' + (counts.open + counts.failed) + ')');
      only.title = opts.onlyOpen ? 'Show every citation checked' : 'Show only the citations to look at: new ones, and those marked Looks right whose evidence changed since';
      only.onclick = function () { opts.onlyOpen = !opts.onlyOpen; claimsReview(doc, box, items, opts); };
      tools.appendChild(only);
      var trackable = items.filter(function (it) {
        return it.answer && claimState(it, d2, legacy).state === 'untracked' && (it.answer.results || []).some(function (r) { return r.stamp; });
      }).length;
      if (trackable) {
        var track = el('button', 'btn cl-track', 'Track Current Evidence (' + trackable + ')');
        track.title = 'These citations were marked Looks right before Lunta kept what an approval rests on. Keep them approved and remember their papers and passages as they are now, so a later correction, switch or changed passage brings them back for review.';
        track.onclick = function () { trackCurrentEvidence(items); redraw(); };
        tools.appendChild(track);
      }
      box.appendChild(tools);
    }
    box.appendChild(el('p', 'cl-note', CLAIM_PRINCIPLE));
    if (counts.checked && !counts.judged) {
      box.appendChild(el('p', 'cl-note', 'No on-device model in Lunta here, so the passages that share the most words with each sentence are shown, with their word overlap, for you to judge.'));
    }
    box.appendChild(el('p', 'cl-note', CLAIM_PRIVACY));
    var list = items.map(function (it, i) { return { it: it, i: i }; });
    if (opts.sort !== 'document') list.sort(function (a, b) { return claimRank(a.it) - claimRank(b.it) || a.i - b.i; });
    var rows = [];
    var CLS = { right: ' cl-right', untracked: ' cl-right cl-untracked', dismissed: ' cl-dismissed', changed: ' cl-changed' };
    list.forEach(function (x) {
      var it = x.it, a = it.answer;
      var where = a ? claimState(it, d2, legacy) : { state: 'none', why: [] };
      var state = where.state;
      if (opts.onlyOpen && !needsReview(state) && state !== 'none') return;
      var row = el('div', 'cl-item' + (CLS[state] || ''));
      row.appendChild(el('div', 'cl-cite', it.site.cite));
      row.appendChild(el('div', 'cl-s', a ? (a.claim || a.sentence) : it.site.text.slice(Math.max(0, it.site.start - 160), it.site.end)));
      if (state === 'changed') row.appendChild(el('div', 'cl-why', 'Marked Looks right before. Since then: ' + where.why.join('; ') + '.'));
      if (state === 'right' && it.prior === 'right' && !it.judgedAgain) row.appendChild(el('div', 'cl-rnote', 'Marked Looks right before, and its evidence is unchanged, so it wasn’t checked again.'));
      if (!a) {
        row.appendChild(el('div', 'cl-err', it.error || 'Couldn’t be checked.'));
      } else if (!(a.results || []).length) {
        row.appendChild(el('div', 'cl-rnote', a.note || 'Nothing to check.'));
      } else if (state !== 'dismissed') {
        (a.results || []).forEach(function (r) {
          var v = claimVerdict(r), res = el('div', 'cl-r');
          var head = el('div', 'cl-rh');
          head.appendChild(el('span', 'cl-badge cl-' + v.cls, v.name));
          head.appendChild(el('span', 'cl-paper', (r.label || 'Paper') + (r.title ? ' · ' + r.title : '')));
          res.appendChild(head);
          if (r.byModel) res.appendChild(el('div', 'cl-by', 'Suggested by the on-device model' + (r.reason ? ': ' + r.reason : '.')));
          (r.evidence || []).forEach(function (e) {
            var q = el('a', 'cl-q', '“' + e.quote + '”' + (e.section ? ' — ' + e.section : ''));
            q.href = e.link; q.title = 'Open the paper at this passage in Lunta';
            q.onclick = function (ev) { if (ev && ev.preventDefault) ev.preventDefault(); if (opts.open) opts.open(e.link); };
            res.appendChild(q);
          });
          if (r.note) res.appendChild(el('div', 'cl-rnote', r.note));
          // a source Lunta isn't sure of (another version, a title only): the papers it may be, not a verdict
          (r.candidates || []).forEach(function (c) {
            res.appendChild(el('div', 'cl-rnote cl-cand', 'In your library: ' + [c.label, c.title].filter(Boolean).join(' · ')));
          });
          var ps = r.passages || [];
          if (ps.length) {
            var det = el('details', 'cl-ps');
            if (!r.byModel) det.open = true;
            det.appendChild(el('summary', null, ps.length === 1 ? 'The best-matching passage' : 'The ' + ps.length + ' best-matching passages'));
            ps.forEach(function (p) {
              var pe = el('a', 'cl-p');
              pe.href = p.link; pe.title = 'Open the paper at this passage in Lunta';
              pe.appendChild(el('span', 'cl-pm', (p.section || 'Passage') + ' · ' + Math.round((p.score || 0) * 100) + ' % word overlap'));
              pe.appendChild(el('span', 'cl-pt', p.text));
              pe.onclick = function (ev) { if (ev && ev.preventDefault) ev.preventDefault(); if (opts.open) opts.open(p.link); };
              det.appendChild(pe);
            });
            res.appendChild(det);
          }
          row.appendChild(res);
        });
      }
      if (a) {
        var b = el('div', 'cl-btns');
        if (state === 'right' || state === 'untracked' || state === 'dismissed') {
          var shown = el('span', 'cl-state', state === 'dismissed' ? 'Dismissed' : state === 'untracked' ? '✓ Looks right · evidence not tracked' : '✓ Looks right');
          if (state === 'untracked') shown.title = 'Marked Looks right before Lunta kept what an approval rests on: a later change to its papers can’t bring it back for review. Track Current Evidence starts now.';
          b.appendChild(shown);
          var undo = el('button', 'btn cl-undo', 'Undo');
          undo.onclick = function () { decideClaim(it, null); redraw(); };
          b.appendChild(undo);
        } else {
          var ok = el('button', 'btn cl-ok', 'Looks right'), no = el('button', 'btn cl-no', 'Dismiss');
          ok.onclick = function () { decideClaim(it, 'right'); redraw(); };
          no.onclick = function () { decideClaim(it, 'dismissed'); redraw(); };
          b.appendChild(ok); b.appendChild(no);
        }
        row.appendChild(b);
      }
      box.appendChild(row);
      rows.push({ el: row, item: it, key: a ? claimKey2(it.site.ids, a) : '', state: state, why: where.why });
    });
    return { rows: rows, counts: counts };
  }

  // ---- talking to Lunta ----

  var OFFLINE = {
    word: 'Can’t reach Lunta. Open Lunta on this computer (Mac, Windows or Linux). If it is open: in Lunta, open Citations in Word & Google Docs… and trust the certificate (needed once, and again if Lunta made a new certificate). Don’t have Lunta yet? It’s free: getlunta.app',
    gdocs: 'Can’t reach Lunta. Open Lunta on this computer (Mac, Windows or Linux). If it is open: in Lunta, open Citations in Word & Google Docs… and trust the certificate, and allow this page to reach this device if Chrome asks (the lock icon › Site settings › Local network access).'
  };

  /**
   * fetch() with a time limit and errors that say what to do: err.kind is "offline" (no answer:
   * Lunta closed or its certificate not trusted), "timeout", or "http" (err.status, Lunta's message).
   */
  function request(url, opts) {
    opts = opts || {};
    var init = { method: opts.body ? 'POST' : 'GET', headers: Object.assign({}, opts.headers || {}) };
    if (opts.body) { init.headers['Content-Type'] = 'application/json'; init.body = JSON.stringify(opts.body); }
    var ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    if (ctrl) init.signal = ctrl.signal;
    var timedOut = false;
    var timer = ctrl ? setTimeout(function () { timedOut = true; ctrl.abort(); }, opts.timeout || 20000) : null;
    var f = opts.fetch || fetch;
    return f(url, init).then(function (r) {
      return r.text().then(function (t) {
        var j = null;
        try { j = t ? JSON.parse(t) : null; } catch (e) {}
        if (!r.ok) {
          var err = new Error((j && j.error) || ('Lunta answered ' + r.status + '.'));
          err.kind = 'http'; err.status = r.status;
          throw err;
        }
        if (j === null) { var bad = new Error('Lunta’s answer couldn’t be read.'); bad.kind = 'http'; bad.status = r.status; throw bad; }
        return j;
      });
    }, function (e) {
      var err = new Error(timedOut ? 'Lunta didn’t answer in time. It may be busy (importing, or downloading a journal style): try again in a moment.' : 'offline');
      err.kind = timedOut ? 'timeout' : 'offline';
      err.cause = e;
      throw err;
    }).then(function (j) { if (timer) clearTimeout(timer); return j; }, function (e) { if (timer) clearTimeout(timer); throw e; });
  }

  /** The message for an error from `request` (or anything else). */
  function describe(e, where) {
    if (e && e.kind === 'offline') return OFFLINE[where] || OFFLINE.word;
    return (e && e.message) || String(e);
  }

  // ---- journal styles (the CSL catalogue, formatted by Lunta): a style "csl:<id>" ----

  function isJournal(s) { return String(s).indexOf('csl:') === 0; }
  function isStyle(s) { return !!STYLES[s] || (isJournal(s) && /^csl:[a-z0-9._-]+$/i.test(s)); }

  var customStorage = null;
  function storage() { if (customStorage) return customStorage; try { return window.localStorage; } catch (e) { return null; } }
  /** Where journal styles used before are remembered, {getItem, setItem} (the browser extension's own storage); default the page's localStorage. */
  function useStorage(s) { customStorage = s || null; claimSecretInMemory = null; }

  /** Journal styles used before on this computer, most recent first: [{id, title}]. */
  function recentJournals() {
    try { return JSON.parse(storage().getItem('luntaJournals') || '[]'); } catch (e) { return []; }
  }
  function rememberJournal(id, title) {
    var list = recentJournals().filter(function (j) { return j.id !== id; });
    list.unshift({ id: id, title: title });
    try { storage().setItem('luntaJournals', JSON.stringify(list.slice(0, 8))); } catch (e) {}
  }

  /** A style's display name: built-in, or the journal's title (`title` as the document has it). */
  function styleName(s, title) {
    if (!isJournal(s)) return (STYLES[s] || STYLES.apa).name;
    var id = s.slice(4), j = recentJournals().filter(function (x) { return x.id === id; })[0];
    return j ? j.title : (title || id);
  }

  /** Fills a <select>: the built-in styles, journal styles used before, and "Find journal style…" (value "__find"). */
  function fillStyles(sel, current, title) {
    sel.innerHTML = '';
    var common = document.createElement('optgroup'); common.label = 'Styles';
    Object.keys(STYLES).forEach(function (k) {
      var o = document.createElement('option'); o.value = k; o.textContent = STYLES[k].name; common.appendChild(o);
    });
    sel.appendChild(common);
    var recent = recentJournals();
    if (isJournal(current) && !recent.some(function (j) { return 'csl:' + j.id === current; })) recent.unshift({ id: current.slice(4), title: title || current.slice(4) });
    var journals = document.createElement('optgroup'); journals.label = 'Journal styles';
    recent.forEach(function (j) {
      var o = document.createElement('option'); o.value = 'csl:' + j.id; o.textContent = j.title; journals.appendChild(o);
    });
    var find = document.createElement('option'); find.value = '__find'; find.textContent = 'Find journal style…';
    journals.appendChild(find);
    sel.appendChild(journals);
    sel.value = current;
  }

  /** Lists journal-style search hits in `box`; `pick(style, title)` gets "csl:<id>" (remembered). */
  function showJournals(box, hits, pick) {
    box.innerHTML = '';
    if (!hits.length) { box.innerHTML = '<p class="status">No journal styles match.</p>'; return; }
    hits.forEach(function (h) {
      var el = document.createElement('div');
      el.className = 'hit';
      el.innerHTML = '<div class="t"></div><div class="m"></div>';
      el.querySelector('.t').textContent = h.title;
      el.querySelector('.m').textContent = h.format === 'numeric' ? 'numbered' : h.format;
      el.onclick = function () { rememberJournal(h.id, h.title); pick('csl:' + h.id, h.title); };
      box.appendChild(el);
    });
  }

  /** A search hit's line under the title: "Smith, Lee, Wu et al. · 2020 · Nature". */
  function hitMeta(h) {
    var a = h.authors || [];
    return [h.retracted ? 'Retracted' : h.concern ? 'Expression of concern' : '',
      a.slice(0, 3).join(', ') + (a.length > 3 ? ' et al.' : ''), h.year, h.journal].filter(Boolean).join(' · ');
  }

  /** What a writer should know before citing a search hit: Lunta's /search marks the papers its checks
   *  found retracted (`retracted`) or with an expression of concern (`concern`). '' for any other paper. */
  function citeWarning(h) {
    if (!h || !(h.retracted || h.concern)) return '';
    var where = [h.journal, h.year].filter(Boolean).join(', ');
    return 'This paper ' + (h.retracted ? 'was retracted' : 'has an expression of concern') + (where ? ' (' + where + ')' : '') + '. Cite it anyway?';
  }

  /** A search hit clicked: picked, or unpicked if it was. A paper with a citeWarning is picked only after
   *  the writer says so: the warning shows under the hit, with Cite Anyway and Cancel. `picked`: the list,
   *  or a function giving it (a panel that starts a new list after inserting). `done` after a change. */
  function togglePick(doc, hitEl, h, picked, done) {
    var list = function () { return typeof picked === 'function' ? picked() : picked; };
    var i = list().findIndex(function (p) { return p.id === h.id; });
    if (i >= 0) { list().splice(i, 1); done(); return; }
    var warning = citeWarning(h);
    if (!warning) { list().push(h); done(); return; }
    if (hitEl.querySelector('.cite-warn')) return;   // already asking
    var el = function (tag, cls, text) { var e = doc.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
    var box = el('div', 'cite-warn');
    box.appendChild(el('div', 'cite-warn-t', warning));
    // when it happened, as the checks found it ("This paper was retracted on 6 February 2010.")
    if (h.notice) box.appendChild(el('div', 'cite-warn-n', h.notice));
    var b = el('div', 'buttons');
    var go = el('button', 'btn cite-warn-go', 'Cite Anyway'), no = el('button', 'btn cite-warn-no', 'Cancel');
    go.type = 'button'; no.type = 'button';
    go.onclick = function (e) {
      if (e && e.stopPropagation) e.stopPropagation();
      box.remove();
      if (!list().some(function (p) { return p.id === h.id; })) list().push(h);
      done();
    };
    no.onclick = function (e) { if (e && e.stopPropagation) e.stopPropagation(); box.remove(); };
    b.appendChild(go); b.appendChild(no);
    box.appendChild(b);
    hitEl.appendChild(box);
  }

  /** Cite from a Finding: a search hit's `findings` (the reader's highlights and notes that match, from
   *  Lunta's /search) under the hit in `hitEl`, each with Open at Highlight (opts.open(finding, open):
   *  the paper in Lunta at it, open as /open's body) and Cite Paper (opts.cite(h): the paper cited).
   *  An agent's note is labelled as one. Only shown: nothing of a finding (passage, note, id) goes into the document. Returns the list's
   *  element, or null for a hit without findings. */
  function showFindings(doc, hitEl, h, opts) {
    var fs = (h && Array.isArray(h.findings)) ? h.findings : [];
    if (!fs.length) return null;
    var el = function (tag, cls, text) { var e = doc.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
    var box = el('div', 'findings');
    fs.forEach(function (f) {
      var row = el('div', 'finding finding-' + (/^[a-z]+$/.test(f.color || '') ? f.color : 'yellow'));
      if (f.quote) row.appendChild(el('div', 'fq', '“' + f.quote + '”'));
      // an agent's note says so (its colour is "agent")
      var byAgent = f.color === 'agent';
      if (f.note) row.appendChild(el('div', 'fn', (byAgent ? 'Agent’s note: ' : f.quote ? 'Note: ' : '') + f.note));
      var b = el('div', 'buttons');
      var open = el('button', 'btn finding-open', 'Open at Highlight'), cite = el('button', 'btn finding-cite', 'Cite Paper');
      open.type = 'button'; cite.type = 'button';
      open.onclick = function (e) { if (e && e.stopPropagation) e.stopPropagation(); if (opts && opts.open) opts.open(f, findingOpen(h, f)); };
      cite.onclick = function (e) { if (e && e.stopPropagation) e.stopPropagation(); if (opts && opts.cite) opts.cite(h); };
      b.appendChild(open); b.appendChild(cite);
      row.appendChild(b);
      box.appendChild(row);
    });
    hitEl.appendChild(box);
    return box;
  }

  /** /open's body for a finding: the highlight, and its passage's words for a Lunta that opens by words only
   *  (Windows and Linux, and Macs from before). */
  function findingOpen(h, f) {
    var l = parseOpenLink(f && f.link) || { id: h && h.id, find: '', highlight: '' };
    var words = String((f && f.quote) || '').replace(/…$/, '').split(/\s+/).slice(0, 30).join(' ').slice(0, 200).trim();
    return { id: l.id || (h && h.id) || '', highlight: l.highlight || (f && f.id) || '', find: words };
  }

  /** Cite Paper on a finding: the paper picked (asking first for a retracted one, as togglePick does),
   *  then `insert()`; a paper already picked is inserted with the others. */
  function citeFinding(doc, hitEl, h, picked, done, insert) {
    var list = function () { return typeof picked === 'function' ? picked() : picked; };
    var has = function () { return list().some(function (p) { return p.id === h.id; }); };
    if (has()) { done(); insert(); return; }
    togglePick(doc, hitEl, h, picked, function () { done(); if (has()) insert(); });
  }

  /** "Smith 2020; Lee 2021" for the papers picked for a citation. */
  function pickedLabel(list) {
    return list.map(function (p) {
      var f = (p.families && p.families[0]) || ((p.authors || [])[0] && familyOf(p.authors[0])) || shortTitle(p.title || 'Untitled');
      return f + (p.year ? ' ' + p.year : '');
    }).join('; ');
  }

  return {
    STYLES: STYLES, TAG: TAG, BIB_TAG: BIB_TAG, CITE_URL: CITE_URL, BIB_URL: BIB_URL,
    parseTag: parseTag, makeTag: makeTag, parseLink: parseLink, makeLink: makeLink, citedIds: citedIds, unique: unique,
    compress: compress, numbering: numbering, familyOf: familyOf, names: names, addSuffix: addSuffix,
    runs: runs, toHTML: toHTML, plain: plain, escapeHTML: escapeHTML,
    detailsFor: detailsFor, format: format, record: record, keepUnknown: keepUnknown, carryStore: carryStore, STORE_KEYS: STORE_KEYS,
    applyDecisions: applyDecisions, decisionsFor: decisionsFor, confirmedIn: confirmedIn, sourcesOf: sourcesOf, sourcesLine: sourcesLine,
    sourcesReview: sourcesReview, versionNoteOnce: versionNoteOnce, VERSION_NOTE: VERSION_NOTE,
    LOCATORS: LOCATORS, cleanOption: cleanOption, cleanOptions: cleanOptions, encodeOptions: encodeOptions, decodeOptions: decodeOptions,
    optionsTitle: optionsTitle, optionsOfTitle: optionsOfTitle, optionRangeNames: optionRangeNames, optionRangePart: optionRangePart,
    optionsCodeOf: optionsCodeOf, locatorText: locatorText, optionsLabel: optionsLabel, renderOptions: renderOptions, optionsForm: optionsForm,
    jsonAt: jsonAt, stripTags: stripTags, cslMeta: cslMeta, cslOptions: cslOptions, cslCitation: cslCitation, cslDate: cslDate,
    zoteroDocsCode: zoteroDocsCode, zoteroDocsJoin: zoteroDocsJoin, ZOTERO_DOCS_URL: ZOTERO_DOCS_URL, workKey: workKey,
    convertPlan: convertPlan, convertSummary: convertSummary, convertResolve: convertResolve, convertReview: convertReview, convertDone: convertDone, formatJournal: formatJournal, unknownMessage: unknownMessage, summary: summary,
    request: request, describe: describe,
    isJournal: isJournal, isStyle: isStyle, styleName: styleName, fillStyles: fillStyles, showJournals: showJournals,
    rememberJournal: rememberJournal, hitMeta: hitMeta, pickedLabel: pickedLabel, citeWarning: citeWarning, togglePick: togglePick, useStorage: useStorage,
    showFindings: showFindings, findingOpen: findingOpen, citeFinding: citeFinding,
    claimSites: claimSites, claimBody: claimBody, claimKey: claimKey, claimDecisions: claimDecisions, rememberClaim: rememberClaim, forgetClaims: forgetClaims, hmacSha256Hex: hmacSha256Hex, runClaims: runClaims,
    claimKey2: claimKey2, claimDecisions2: claimDecisions2, decideClaim: decideClaim, claimState: claimState, checkClaims: checkClaims, claimProgress: claimProgress,
    trackCurrentEvidence: trackCurrentEvidence, revisionSummary: revisionSummary,
    claimVerdict: claimVerdict, claimCounts: claimCounts, claimSummary: claimSummary, claimsReview: claimsReview, parseOpenLink: parseOpenLink,
    CLAIM_PRIVACY: CLAIM_PRIVACY, strayText: strayText, strayNote: strayNote, PLAIN_WARNING: PLAIN_WARNING, plainDone: plainDone,
    cleanLimits: cleanLimits, countText: countText, countParagraphs: countParagraphs, measure: measure, thousands: thousands,
    limitsReport: limitsReport, limitsHow: limitsHow, showLimits: showLimits, limitsForm: limitsForm
  };
})();
if (typeof module !== 'undefined') module.exports = LuntaCite;
