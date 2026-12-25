// Highlights in the reading view (apple/Shared/Highlights.swift, annotationJS): a passage that runs
// over paragraphs and a figure (as one that runs over a page's end does) is read from the selection,
// found again and drawn as one highlight; Extend… and Highlight to… end a passage at the word
// tapped, forwards, backwards or inside it; and highlight mode waits while a handle is dragged.
// Run: node --test scripts/reader-tests/highlights.test.mjs

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const src = readFileSync(join(repo, 'apple/Shared/Highlights.swift'), 'utf8').replace(/\r\n/g, '\n');
const m = src.match(/static let annotationJS = #"""\n([\s\S]*?)\n([ \t]*)"""#/);
assert.ok(m, 'annotationJS literal');
// (Swift fills in the CSS; the tests don't need it)
const script = m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n').split('CSS').join('');

// a page in two columns would put "bottom of the page" at one page's end and "continues here" at
// the next one's start; for the text (and the highlight) that is just the next paragraph
const PAGE = `<section>
  <p id="p1">Some text before. A sentence at the bottom of the page</p>
  <figure><img src="x"/><figcaption>Figure 1. A figure in between.</figcaption></figure>
  <p id="p2">continues here, on the next page, and ends.</p>
  <p id="p3">Another paragraph further on, with more words in it.</p>
</section>`;

function page(html = PAGE, extra = {}) {
  const doc = parse(html);
  const sent = [];
  let selection = null;
  const sel = {
    get rangeCount() { return selection ? 1 : 0; },
    get isCollapsed() { return !selection; },
    getRangeAt: () => selection,
    toString: () => (selection ? 'selected text' : ''),   // (only its length is looked at)
    removeAllRanges: () => { selection = null; },
  };
  const listeners = [];
  const win = run(script, doc, {
    webkit: { messageHandlers: { ann: { postMessage: (x) => sent.push(x) } } },
    getSelection: () => sel,
    addEventListener: (type, fn, capture) => listeners.push({ type, fn, capture }),
    ...extra,
  });
  const text = () => {
    let s = '';
    const walk = (n) => n.childNodes.forEach((c) => (c.nodeType === 3 ? (s += c.data) : walk(c)));
    walk(doc.body);
    return s;
  };
  const textNode = (id, i = 0) => doc.getElementById(id).childNodes.filter((n) => n.nodeType === 3)[i];
  return {
    doc, win, sent, text, textNode, listeners,
    select: (sc, so, ec, eo) => { selection = { startContainer: sc, startOffset: so, endContainer: ec, endOffset: eo }; },
    hasSelection: () => !!selection,
    marks: (id) => doc.querySelectorAll('mark.m-hl').filter((x) => !id || x.getAttribute('data-ann') === id),
    apply: (list) => JSON.parse(win.luntaApplyAnnotations(JSON.stringify(list))),
    at: (needle) => text().indexOf(needle),
  };
}

test('a selection over two paragraphs and a figure: one quote with the text before and after', () => {
  const p = page();
  const a = p.textNode('p1'), b = p.textNode('p2');
  p.select(a, a.data.indexOf('bottom'), b, b.data.indexOf(', on'));
  const s = JSON.parse(p.win.luntaSelection());
  assert.match(s.quote, /^bottom of the page\s+Figure 1\. A figure in between\.\s+continues here$/);
  assert.equal(s.start, p.at('bottom'));
  assert.equal(s.prefix, p.text().slice(Math.max(0, s.start - 40), s.start));
  assert.equal(s.suffix, ', on the next page, and ends.\n  Another ');
});

test('a selection that ends between elements (a paragraph\'s edge) is still read', () => {
  const p = page();
  const a = p.textNode('p1');
  const p2 = p.doc.getElementById('p2');
  // WebKit can end a selection at (element, child index) rather than in a text node
  p.select(a, a.data.indexOf('bottom'), p2, 1);
  const s = JSON.parse(p.win.luntaSelection());
  assert.equal(s.start, p.at('bottom'));
  assert.ok(s.quote.endsWith('and ends.'), s.quote);
  // and one that ends after the last child of a paragraph: the text after it
  p.select(a, a.data.indexOf('bottom'), p.doc.getElementById('p1'), 1);
  assert.equal(JSON.parse(p.win.luntaSelection()).quote, 'bottom of the page');
  // starting at an element (before the figure's caption)
  const fig = p.doc.querySelector('figure');
  p.select(fig, 0, p.textNode('p2'), 9);
  assert.match(JSON.parse(p.win.luntaSelection()).quote, /^\s*Figure 1\.[\s\S]*continues$/);
});

test('a highlight over paragraphs and a figure: drawn in each, found again, the text unchanged', () => {
  const p = page();
  const before = p.text();
  const s = p.at('bottom'), e = p.at(', on the next');
  const t = before;
  const h = { id: 'h1', quote: t.slice(s, e), prefix: t.slice(Math.max(0, s - 40), s), suffix: t.slice(e, e + 40), start: s, color: 'green' };
  assert.deepEqual(p.apply([h]), []);
  const marks = p.marks('h1');
  // the end of p1, the caption, the start of p2 (the whitespace between them isn't coloured)
  assert.deepEqual(marks.map((x) => x.textContent), ['bottom of the page', 'Figure 1. A figure in between.', 'continues here']);
  assert.ok(marks.every((x) => x.className.includes('m-green')));
  assert.equal(p.text(), before);
  // drawn again (a sync, a text-size change, pages ↔ scrolling): the same marks, the same text
  assert.deepEqual(p.apply([h]), []);
  assert.equal(p.marks('h1').length, 3);
  assert.equal(p.text(), before);
});

test('a highlight over paragraphs is found in a rebuilt reading view with other spacing between them', () => {
  const p = page();
  const t = p.text(), s = p.at('bottom'), e = p.at(', on the next');
  const h = { id: 'h1', quote: t.slice(s, e), prefix: t.slice(Math.max(0, s - 40), s), suffix: t.slice(e, e + 40), start: s };
  const rebuilt = page(`<div><p>Some text before. A sentence at the bottom of the page</p><figure><figcaption>Figure 1. A figure in between.</figcaption></figure>
<p>continues here, on the next page, and ends.</p></div>`);
  assert.deepEqual(rebuilt.apply([h]), []);
  assert.deepEqual(rebuilt.marks('h1').map((x) => x.textContent), ['bottom of the page', 'Figure 1. A figure in between.', 'continues here']);
});

test('Extend…: to a word on a later page; backwards; back inside the passage', () => {
  const p = page();
  const t = p.text(), s = p.at('bottom'), e = s + 'bottom of the page'.length;
  p.apply([{ id: 'h1', quote: t.slice(s, e), prefix: t.slice(Math.max(0, s - 40), s), suffix: t.slice(e, e + 40), start: s }]);
  assert.equal(p.win.luntaExtendStart('h1', 'yellow'), true);
  assert.equal(p.win.luntaExtending(), true);
  // tapping in the middle of "further" (two paragraphs on): the passage ends after that word
  let o = JSON.parse(p.win.luntaExtendToOffset(p.at('further') + 3));
  assert.equal(o.id, 'h1');
  assert.equal(o.start, s);
  assert.match(o.quote, /^bottom of the page[\s\S]*and ends\.\s+Another paragraph further$/);
  assert.equal(o.prefix, t.slice(Math.max(0, s - 40), s));
  assert.equal(o.suffix, t.slice(s + o.quote.length, s + o.quote.length + 40));
  // tapping just after a word ends there too
  o = JSON.parse(p.win.luntaExtendToOffset(p.at('here,') + 4));
  assert.ok(o.quote.endsWith('continues here'), o.quote);
  // before the start: the start moves to that word, the end stays
  o = JSON.parse(p.win.luntaExtendToOffset(p.at('before.') + 2));
  assert.equal(o.start, p.at('before.'));
  assert.equal(o.quote, 'before. A sentence at the bottom of the page');
  // inside: the end comes back to that word
  o = JSON.parse(p.win.luntaExtendToOffset(p.at('of the page')));
  assert.equal(o.quote, 'bottom of');
  p.win.luntaExtendCancel();
  assert.equal(p.win.luntaExtending(), false);
  assert.equal(p.win.luntaExtendToOffset(p.at('further')), '');
  // a highlight that isn't in the page: nothing to extend
  assert.equal(p.win.luntaExtendStart('nope'), false);
});

test('Highlight to…: the selection is coloured meanwhile, the tap ends it, the click goes no further', () => {
  const p = page();
  const a = p.textNode('p1');
  p.select(a, a.data.indexOf('bottom'), a, a.data.length);
  assert.equal(p.win.luntaExtendStart('', 'pink'), true);
  assert.equal(p.hasSelection(), false);
  assert.deepEqual(p.marks('__pending').map((x) => x.textContent), ['bottom of the page']);
  assert.ok(p.doc.documentElement.className.includes('m-extending'));
  // the tap: WebKit's caret at the tapped point is in "next" (p2)
  const b = p.textNode('p2');
  p.doc.caretRangeFromPoint = () => ({ startContainer: b, startOffset: b.data.indexOf('next') + 2 });
  const click = p.listeners.find((l) => l.type === 'click' && l.capture);
  assert.ok(click, 'a capturing click listener on the window');
  const ev = { type: 'click', clientX: 10, clientY: 20, preventDefault() { this.prevented = true; }, stopImmediatePropagation() { this.stopped = true; } };
  click.fn(ev);
  assert.ok(ev.prevented && ev.stopped);
  const msg = p.sent.find((x) => x.startsWith('__extend__:'));
  assert.ok(msg, 'the passage is sent to the app');
  const o = JSON.parse(msg.slice(11));
  assert.equal(o.id, '');
  assert.equal(o.start, p.at('bottom'));
  assert.match(o.quote, /^bottom of the page[\s\S]*continues here, on the next$/);
  assert.equal(p.win.luntaExtending(), false);
  // the next click is an ordinary one again
  const ev2 = { type: 'click', clientX: 10, clientY: 20, preventDefault() { this.prevented = true; }, stopImmediatePropagation() {} };
  click.fn(ev2);
  assert.ok(!ev2.prevented);
});

test('a tapped highlight opens its editor, but not while extending', () => {
  const p = page();
  const t = p.text(), s = p.at('bottom'), e = s + 6;
  p.apply([{ id: 'h1', quote: t.slice(s, e), prefix: t.slice(Math.max(0, s - 40), s), suffix: t.slice(e, e + 40), start: s }]);
  const tap = (ev) => p.doc.dispatch({ type: 'click', target: p.marks('h1')[0], ...ev });
  tap({});
  assert.deepEqual(p.sent.filter((x) => x === 'h1'), ['h1']);
  p.win.luntaExtendStart('h1');
  tap({});
  assert.deepEqual(p.sent.filter((x) => x === 'h1'), ['h1']);
});

test('a citation or a link inside a highlight is tapped for itself, not for the highlight\'s menu', () => {
  const p = page(`<section><p id="p1">Neurons project to it<sup><a id="c" href="#r8">8</a></sup> and to <span id="m" class="m-cite-mark">(9)</span> the cord, as shown.</p></section>`);
  const t = p.text(), s = p.at('Neurons'), e = p.at(' the cord') + 9;
  p.apply([{ id: 'h1', quote: t.slice(s, e), prefix: '', suffix: t.slice(e, e + 20), start: s }]);
  assert.ok(p.marks('h1').length > 0, 'highlighted');
  const tap = (target) => p.doc.dispatch({ type: 'click', target });
  // the highlight wraps text, so the tap lands on the highlight's piece inside the citation
  const piece = (id) => p.marks('h1').find((m) => { for (let n = m; n; n = n.parentNode) if (n.getAttribute && n.getAttribute('id') === id) return true; return false; });
  const [link, plain] = [piece('c'), piece('m')];
  assert.ok(link && plain, 'both citations are highlighted');
  tap(link);
  tap(plain);
  assert.deepEqual(p.sent.filter((x) => x === 'h1'), [], 'no highlight menu for the citations');
  tap(p.marks('h1').find((m) => m !== link && m !== plain));
  assert.deepEqual(p.sent.filter((x) => x === 'h1'), ['h1'], 'the rest of the highlight still opens its menu');
});

test('merging: an extended highlight takes the new passage as it is; others it reaches join it', () => {
  const p = page();
  const t = p.text();
  const hl = (id, from, len) => { const s = p.at(from); return { id, quote: t.slice(s, s + len), prefix: t.slice(Math.max(0, s - 40), s), suffix: t.slice(s + len, s + len + 40), start: s }; };
  p.apply([hl('h1', 'bottom', 18), hl('h2', 'continues', 9)]);
  // the passage from "bottom" to "next": it covers h2
  const s = p.at('bottom'), e = p.at('next') + 4;
  let o = JSON.parse(p.win.luntaMergeRange(s, e, 'h1'));
  assert.deepEqual(o.ids, ['h2']);
  assert.equal(o.start, s);
  assert.equal(o.start + o.quote.length, e);
  // shorter than h1 was: h1 left out, so the passage stays short
  o = JSON.parse(p.win.luntaMergeRange(s, s + 6, 'h1'));
  assert.deepEqual(o.ids, []);   // (no other highlight: the app keeps the passage as tapped)
  assert.equal(o.quote, 'bottom');
  // without exclusion h1 is one of them, and the passage covers all of it
  o = JSON.parse(p.win.luntaMergeRange(s, s + 6));
  assert.deepEqual(o.ids, ['h1']);
  assert.equal(o.quote, 'bottom of the page');
});

test('highlight mode (iPhone) waits while a selection handle is still dragged', async () => {
  const p = page(PAGE, { ontouchstart: null });
  p.win.luntaHLMode = true;
  const a = p.textNode('p3');
  p.select(a, 0, a, 17);
  p.win.luntaDragging = true;
  p.doc.dispatch({ type: 'selectionchange' });
  await new Promise((r) => setTimeout(r, 700));
  assert.equal(p.sent.filter((x) => x.startsWith('__hl__:')).length, 0);
  p.win.luntaDragging = false;
  await new Promise((r) => setTimeout(r, 400));
  const hl = p.sent.filter((x) => x.startsWith('__hl__:'));
  assert.equal(hl.length, 1);
  assert.equal(JSON.parse(hl[0].slice(7)).quote, 'Another paragraph');
});

test('the title page\'s author names: each tappable, the page\'s text unchanged, a tap sends the name', () => {
  const p = page(`<section><h1>A title</h1><p class="authors">Anna Berg, Jonas Ödman, Mia van Dijk</p><p id="p1">Body text.</p></section>`);
  const names = p.doc.querySelectorAll('.lunta-author');
  assert.deepEqual(names.map((n) => n.textContent), ['Anna Berg', 'Jonas Ödman', 'Mia van Dijk']);
  assert.equal(p.doc.querySelector('p.authors').textContent, 'Anna Berg, Jonas Ödman, Mia van Dijk');
  const click = (p.doc.listeners ?? []).filter((l) => l.type === 'click' && l.capture);
  const ev = { type: 'click', target: names[1], preventDefault() { this.prevented = true; }, stopPropagation() { this.stopped = true; } };
  click.forEach((l) => l.fn(ev));
  assert.deepEqual(p.sent.filter((x) => x.startsWith('__au__:')), ['__au__:Jonas Ödman']);
  assert.ok(ev.prevented && ev.stopped);
  // tapping the body text sends nothing of the kind
  const ev2 = { type: 'click', target: p.doc.getElementById('p1'), preventDefault() {}, stopPropagation() {} };
  click.forEach((l) => l.fn(ev2));
  assert.equal(p.sent.filter((x) => x.startsWith('__au__:')).length, 1);
});

// The Apple Pencil (PencilReader.swift): a stroke is read against a laid-out page. Here a made-up
// layout: each block one line 20 px high, every character 10 px wide from the left edge, and
// WebKit's caretRangeFromPoint as WebKit answers it: the nearest line's caret wherever the point is
// (in a gap, lines away), and a caret between elements over the figure.
const PENCIL_PAGE = `<section>
  <h2 id="h">Results</h2>
  <p id="a">Alpha beta gamma delta.</p>
  <figure id="f"><img src="x"/></figure>
  <p id="b">Epsilon zeta eta theta iota.</p>
</section>`;
const TOPS = { h: 0, a: 40, b: 260 };   // the figure is from 80 to 180

function pencilPage(extra = {}) {
  const win = { scrollX: 0, scrollY: 0, innerWidth: 800, innerHeight: 1000, ...extra };
  const p = page(PENCIL_PAGE, win);
  const top = (n) => TOPS[n.parentNode.getAttribute('id')];
  for (const id of Object.keys(TOPS)) {
    p.doc.getElementById(id).getBoundingClientRect = () => ({ left: 0, right: 400, top: TOPS[id], bottom: TOPS[id] + 20 });
  }
  p.doc.caretRangeFromPoint = (x, y) => {
    if (y >= 80 && y <= 180) return { startContainer: p.doc.getElementById('f'), startOffset: 1 };
    const id = Object.keys(TOPS).sort((u, v) => Math.abs(y - TOPS[u] - 10) - Math.abs(y - TOPS[v] - 10))[0];
    const n = p.textNode(id);
    return { startContainer: n, startOffset: Math.max(0, Math.min(n.data.length, Math.round(x / 10))) };
  };
  p.doc.createRange = () => ({
    setStart(n, i) { this.n = n; this.i = i; }, setEnd() {},
    getClientRects() { const t = top(this.n); return [{ top: t, bottom: t + 20, left: this.i * 10, right: this.i * 10 + 10, height: 20, width: 10 }]; },
  });
  return p;
}
const quoteOf = (j) => (j ? JSON.parse(j).quote : '');

test('Pencil: a stroke along a line takes whole words from its start to its end', () => {
  const p = pencilPage();
  // from inside "beta" to inside "gamma"
  assert.equal(quoteOf(p.win.luntaSelectionBetween(80, 50, 130, 52)), 'beta gamma');
  // on past the line's last word (beside it, in the block): to the line's end
  assert.equal(quoteOf(p.win.luntaSelectionBetween(130, 50, 300, 50)), 'gamma delta.');
});

test('Pencil: an end off the text (a gap, the figure, far outside the block) is the stroke\'s nearest point on text', () => {
  const p = pencilPage();
  // begun in the wide gap under the figure (WebKit's caret would be in the line below, 40 px away):
  // nothing there, so the stroke starts at its first point on that line
  assert.equal(p.win.luntaSelectionBetween(30, 220, 170, 270), '');
  assert.equal(quoteOf(p.win.luntaSelectionBetween(30, 220, 170, 270, [40, 240, 85, 268])), 'zeta eta');
  // lifted over the figure (a caret between elements): it ends at its last point on the text
  assert.equal(quoteOf(p.win.luntaSelectionBetween(10, 50, 200, 120, [60, 50, 90, 60])), 'Alpha beta');
  // far right of the block
  assert.equal(p.win.luntaSelectionBetween(600, 50, 700, 50), '');
  // all of it off the text: nothing (not the nearest line)
  assert.equal(p.win.luntaSelectionBetween(10, 220, 200, 230, [100, 225]), '');
});

test('Pencil: a stroke from a paragraph\'s first word doesn\'t take in the heading above', () => {
  const p = pencilPage();
  assert.equal(quoteOf(p.win.luntaSelectionBetween(2, 50, 40, 50)), 'Alpha');
});

test('Pencil: the stroke\'s words are coloured as it is drawn, and the highlight takes their place', () => {
  const shown = new Map();
  class Highlight { constructor(r) { this.range = r; } }
  const p = pencilPage({ CSS: { highlights: shown }, Highlight });
  p.doc.createRange = () => ({
    setStart(n, i) { this.sn = n; this.si = i; }, setEnd(n, i) { this.en = n; this.ei = i; },
    getClientRects() { return [{ top: 40, bottom: 60, left: 0, right: 10, height: 20, width: 10 }]; },
  });
  const words = () => { const r = shown.get('lunta-pencil')?.range; return r ? r.sn.data.slice(r.si, r.ei) : ''; };
  // part way along: the words so far, nothing marked in the text yet
  assert.equal(p.win.luntaPencilPreview(80, 50, 100, 50, 'green', []), 'ok');
  assert.equal(words(), 'beta');
  assert.equal(p.marks().length, 0);
  // further on: more words, in the tool's colour
  p.win.luntaPencilPreview(80, 50, 130, 52, 'green', []);
  assert.equal(words(), 'beta gamma');
  assert.match(p.doc.getElementById('lunta-pencil-style').textContent, /lunta-pencil.*140,209,122/);
  // lifted: the highlight is drawn and the preview gone, in one step
  p.win.luntaPencilHighlight(80, 50, 130, 52, 'green', [], p.win.luntaLayoutToken());
  assert.equal(shown.has('lunta-pencil'), false);
  assert.deepEqual(p.marks('__pending').map((m) => m.textContent), ['beta gamma']);
  // off the text, or cleared (a stroke cancelled): nothing shown
  p.win.luntaPencilPreview(80, 50, 130, 52, 'green', []);
  p.win.luntaPencilPreview(null);
  assert.equal(shown.has('lunta-pencil'), false);
  assert.equal(p.win.luntaPencilPreview(600, 50, 700, 50, 'green', []), '');
  assert.equal(shown.has('lunta-pencil'), false);
});

test('Pencil: resting at the edge in pages turns the page, and the stroke carries what it covered', () => {
  const p = pencilPage();
  let went = null;
  p.win.luntaPageInfo = () => ({ page: 0, pages: 3, cols: 1 });
  p.win.luntaGoToPage = (n) => { went = n; };
  const carry = JSON.parse(p.win.luntaPencilTurn(1, 80, 50, 130, 52, [], null));
  assert.equal(went, 1);
  // lifted at the edge (off the text): the passage carried is the highlight
  assert.equal(quoteOf(p.win.luntaSelectionBetween(600, 50, 700, 50, [], carry)), 'beta gamma');
  // carried on over later text: one passage from the first page's words to the new ones
  const q = quoteOf(p.win.luntaSelectionBetween(30, 220, 170, 270, [40, 240, 85, 268], carry));
  assert.ok(q.startsWith('beta gamma') && q.endsWith('zeta eta'), q);
  // no page that way, or nothing covered yet: no turn
  p.win.luntaPageInfo = () => ({ page: 2, pages: 3, cols: 1 }); went = null;
  assert.equal(p.win.luntaPencilTurn(1, 80, 50, 130, 52, [], null), '');
  assert.equal(p.win.luntaPencilTurn(-1, 600, 50, 700, 50, [], null), '');
  assert.equal(went, null);
});

test('Pencil: without CSS highlights (an older WebKit) the stroke still highlights on release', () => {
  const p = pencilPage();
  assert.equal(p.win.luntaPencilPreview(80, 50, 130, 52, 'green', []), '');
  assert.equal(quoteOf(p.win.luntaPencilHighlight(80, 50, 130, 52, 'green', [], p.win.luntaLayoutToken())), 'beta gamma');
});

test('Pencil: nothing is marked when the page moved after the stroke began', () => {
  const p = pencilPage();
  const token = p.win.luntaLayoutToken();
  // the same page, not moved: marked at once
  const j = p.win.luntaPencilHighlight(80, 50, 130, 52, 'green', [], token);
  assert.equal(quoteOf(j), 'beta gamma');
  assert.deepEqual(p.marks('__pending').map((m) => m.textContent), ['beta gamma']);
  p.apply([]);   // (the app redraws without the pending mark)
  // scrolled meanwhile (a fling still running): the text under the stroke has moved
  p.win.scrollY = 300;
  assert.equal(p.win.luntaPencilHighlight(80, 50, 130, 52, 'green', [], token), '');
  assert.equal(p.marks('__pending').length, 0);
  // resized (Split View)
  p.win.scrollY = 0; p.win.innerWidth = 500;
  assert.equal(p.win.luntaPencilHighlight(80, 50, 130, 52, 'green', [], token), '');
  // another page loaded (a chapter): its token is another one
  const other = pencilPage();
  assert.equal(other.win.luntaPencilHighlight(80, 50, 130, 52, 'green', [], token), '');
  // without a token (asked before it came): read as it is
  assert.equal(quoteOf(other.win.luntaPencilHighlight(80, 50, 130, 52, 'green', [], '')), 'beta gamma');
});

test('Pencil eraser: the highlights under a stroke, not an explanation, each once', () => {
  const p = pencilPage();
  const text = p.text();
  const at = (s) => text.indexOf(s);
  p.apply([
    { id: 'h1', quote: 'beta', prefix: '', suffix: '', color: 'yellow', start: at('beta') },
    { id: 'x1', quote: 'zeta', prefix: '', suffix: '', color: 'yellow', start: at('zeta'), ex: true },
    { id: 'h2', quote: 'theta', prefix: '', suffix: '', color: 'pink', start: at('theta') },
  ]);
  const mark = (id) => p.marks(id)[0];
  const under = { '60,50': mark('h1'), '70,50': mark('h1'), '90,270': mark('x1'), '190,270': mark('h2'), '300,300': p.doc.getElementById('b') };
  p.doc.elementFromPoint = (x, y) => under[`${x},${y}`] ?? null;
  const token = p.win.luntaLayoutToken();
  assert.deepEqual(JSON.parse(p.win.luntaHighlightsUnder([60, 50, 70, 50, 90, 270, 190, 270, 300, 300], token)), ['h1', 'h2']);
  p.win.scrollY = 50;
  assert.deepEqual(JSON.parse(p.win.luntaHighlightsUnder([60, 50], token)), []);
});
