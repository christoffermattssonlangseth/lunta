// What doesn't fit the page (CloudLibrary.swift, ReaderAssets.overflowJS): a wide table scrolls in a
// box of its own, a wide picture is made to fit, and nothing else changes. It measures everything
// first and changes the page after, and in pages a paragraph that runs on onto the next page is not
// "too wide": a technical report (25 figures, 10 tables, 13,000 elements) opened in pages had the
// page laid out again 260 times as it loaded, one per change, and showed a black page for 8 s on
// an iPhone. Layout is modelled here: a change marks it stale, the next measurement lays it out.
// Run: node --test scripts/reader-tests/

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const src = readFileSync(join(repo, 'apple/Shared/CloudLibrary.swift'), 'utf8').replace(/\r\n/g, '\n');
const m = src.match(/static let overflowJS = """\n([\s\S]*?)\n([ \t]*)"""/);
assert.ok(m, 'overflowJS literal');
const script = m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n');

/**
 * The page in `html`, laid out as `data-w` (the width of each piece of the element: one per page
 * it is on, `data-pieces`), `data-sw` (its content's width); a page `W` wide (one column, in pages).
 */
function page(html, { paged, W = 335 }) {
  const doc = parse(html);
  const El = doc.createElement('x').constructor;
  const layout = { stale: true, count: 0, measured: [] };
  const measure = (el) => {
    layout.measured.push(el);
    if (layout.stale) { layout.count++; layout.stale = false; }
  };
  const change = () => { layout.stale = true; };
  const w = (el) => {
    const own = Number(el.getAttribute('data-w') ?? W);
    return el.styles?.maxWidth === '100%' ? Math.min(own, W) : own;
  };
  const pieces = (el) => Number(el.getAttribute('data-pieces') ?? 1);
  El.prototype.getElementsByTagName = function (t) { return [...this.descendants()].filter((e) => t === '*' || e.localName === t); };
  El.prototype.getBoundingClientRect = function () {
    measure(this);
    // in pages, an element on two pages is as wide as both together (and the gap between them)
    const width = paged ? w(this) * pieces(this) + 40 * (pieces(this) - 1) : w(this);
    return { left: 20, right: 20 + width, width, top: 0, bottom: 10, height: 10 };
  };
  El.prototype.getClientRects = function () {
    measure(this);
    return Array.from({ length: pieces(this) }, () => ({ width: w(this) }));
  };
  Object.defineProperty(El.prototype, 'clientWidth', { configurable: true, get() { measure(this); return w(this); } });
  Object.defineProperty(El.prototype, 'scrollWidth', { configurable: true, get() { measure(this); return Math.max(w(this), Number(this.getAttribute('data-sw') ?? 0)); } });
  // a change to an element's style, or to the page's elements, has it laid out again
  Object.defineProperty(El.prototype, 'style', {
    configurable: true,
    get() { const s = (this.styles ??= {}); return new Proxy(s, { set(o, k, v) { o[k] = v; change(); return true; } }); },
  });
  const insert = El.prototype.insertBefore, append = El.prototype.appendChild;
  El.prototype.insertBefore = function (...a) { change(); return insert.apply(this, a); };
  El.prototype.appendChild = function (...a) { change(); return append.apply(this, a); };
  Object.defineProperty(doc.documentElement, 'clientWidth', { configurable: true, get: () => W + 40 });
  const listeners = {};
  // (the script's globals: the window's)
  const win = run('var getComputedStyle = window.getComputedStyle, setTimeout = window.setTimeout;\n' + script, doc, {
    luntaPaged: () => paged,
    getComputedStyle: () => ({ columnWidth: paged ? `${W}px` : 'auto' }),
    addEventListener: (t, fn) => { listeners[t] = fn; },
    setTimeout: () => 0,
  });
  return { doc, win, layout, fix: () => { layout.count = 0; layout.stale = true; layout.measured = []; win.luntaFixOverflow(); } };
}

const paragraphs = (n) => Array.from({ length: n }, (_, i) =>
  `<p data-pieces="2">Paragraph ${i} runs on <em>onto</em> the next page<sub>2</sub>, with H<sub>2</sub>O and <strong>words</strong>.</p>`).join('');

const book = `
  <section data-pieces="20"><h1>Results</h1>${paragraphs(40)}
    <table data-w="600" data-sw="600"><tr><td>a wide table</td></tr></table>
    <figure><img data-w="520" src="fig.png"/><figcaption data-pieces="2">Figure 1. A caption on two pages.</figcaption></figure>
    <div class="box" data-w="400" data-sw="700">a box with a long line of code in it</div>
    <pre data-pieces="2">code on two pages that fits</pre>
  </section>`;

test('in pages: an element on two pages is not too wide; what is, is fixed, the page laid out twice', () => {
  const p = page(book, { paged: true });
  p.fix();
  assert.ok(p.layout.count <= 2, `laid out ${p.layout.count} times (once to measure, once after the changes)`);
  const styled = [...p.doc.body.descendants()].filter((e) => e.styles?.maxWidth);
  assert.deepEqual(styled.map((e) => e.localName).sort(), ['div', 'img']);
  assert.equal(p.doc.querySelector('table').parentNode.className, 'm-scroll');
  assert.equal(p.doc.querySelector('pre').parentNode.localName, 'section', 'a block of code that fits stays as it is');
  assert.equal(p.doc.querySelectorAll('.m-scroll').length, 1);
  // the box still doesn't fit its line of code: it scrolls sideways; the picture fits
  assert.equal(p.doc.querySelector('div.box').styles.overflowX, 'auto');
  assert.equal(p.doc.querySelector('img').styles.overflowX, undefined);
  // italics, sub- and superscripts are never measured (their paragraph is)
  assert.equal(p.layout.measured.filter((e) => /^(em|sub|sup|strong)$/.test(e.localName)).length, 0);
});

test('again (as images load): nothing changes twice, and the page is laid out once', () => {
  const p = page(book, { paged: true });
  p.fix();
  p.fix();
  assert.equal(p.layout.count, 1);
  assert.equal(p.doc.querySelectorAll('.m-scroll').length, 1, 'the table is boxed once');
});

test('scrolling: the same, against the page width', () => {
  const p = page(book.replace(/data-pieces="\d+"/g, ''), { paged: false });
  p.fix();
  assert.ok(p.layout.count <= 2, `laid out ${p.layout.count} times`);
  assert.equal(p.doc.querySelector('table').parentNode.className, 'm-scroll');
  assert.deepEqual([...p.doc.body.descendants()].filter((e) => e.styles?.maxWidth).map((e) => e.localName).sort(), ['div', 'img']);
});

test('a paper of many paragraphs on many pages: still two layouts, not one per paragraph', () => {
  const p = page(`<section data-pieces="300">${paragraphs(2000)}<table data-w="700"><tr><td>x</td></tr></table></section>`, { paged: true });
  p.fix();
  assert.ok(p.layout.count <= 2, `laid out ${p.layout.count} times`);
  assert.equal([...p.doc.body.descendants()].filter((e) => e.styles?.maxWidth).length, 0);
});
