// The figure panel's page side (apple/Shared/FigureViewer.swift, figureJS: luntaFigures.follow):
// which figure the text on screen is about, as the reader scrolls (mentions in the paragraphs on
// screen, weighted towards the middle; figures placed on screen; the one shown kept while it still
// counts nearly as much), the panel the text names and its part of the legend, and pinning a figure
// by tapping its mention. The page has no layout here: each test gives the boxes on screen.
// Run: node --test scripts/reader-tests/

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run, Element } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const src = readFileSync(join(repo, 'apple/Shared/FigureViewer.swift'), 'utf8').replace(/\r\n/g, '\n');
const m = src.match(/static let figureJS = #"""\n([\s\S]*?)\n([ \t]*)"""#/);
assert.ok(m, 'figureJS literal');
const script = m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n');
globalThis.Element ??= Element;

// off screen unless a test places it
const NONE = { top: -1000, bottom: -990, left: 0, right: 0, width: 0, height: 0 };
Element.prototype.getBoundingClientRect ??= function () { return this.__box ?? NONE; };

const W = 800, H = 1000;
/** A box across the screen from `top` to `bottom`. */
const at = (top, bottom) => ({ top, bottom, left: 40, right: W - 40, width: W - 80, height: bottom - top });

const PAPER = `<html><head></head><body>
  <p id="p1">Neurons were imaged in slices (Figure 1).</p>
  <p id="p2">Their firing rose with age (Fig. 2B) and fell after weaning (Figs. 2C and 3).</p>
  <figure id="F1"><img src="f1.png"/><figcaption><strong>Figure 1.</strong> <strong>Imaging set-up.</strong> (A) The microscope. (B) A slice.</figcaption></figure>
  <p id="p3">Spines grew too (Figure 3), as in Figure 3A.</p>
  <figure id="F2"><img src="f2.png"/><figcaption><strong>Figure 2.</strong> Firing by age. (A) Recordings. (B, C) Rates at P14 and P28; (D–F) after weaning.</figcaption></figure>
  <figure id="F3"><img src="f3.png"/><figcaption>Figure 3. Spines. A, Dendrites. B, Counts.</figcaption></figure>
  <p id="p4">Nothing about figures here.</p>
</body></html>`;

function page(paged = false) {
  const doc = parse(PAPER);
  const sent = [];
  const win = run(script, doc, {
    innerWidth: W, innerHeight: H,
    luntaPaged: () => paged,
    getSelection: () => ({ isCollapsed: true }),
    webkit: { messageHandlers: { fig: { postMessage: (x) => sent.push(x) } } },
  });
  const all = [];
  const walk = (n) => n.childNodes.forEach((c) => { if (c.nodeType === 1) { all.push(c); walk(c); } });
  walk(doc);
  const byId = (id) => all.find((e) => e.getAttribute('id') === id);
  /** Puts the elements with these ids on screen at these boxes, everything else off it. */
  const screen = (boxes) => {
    all.forEach((e) => { delete e.__box; });
    for (const [id, box] of Object.entries(boxes)) byId(id).__box = box;
  };
  const refs = () => doc.querySelectorAll('.m-figref');
  const follows = () => sent.filter((x) => x.follow).map((x) => x.follow);
  const tap = (el) => doc.dispatch({ type: 'click', target: el });
  return { doc, win, sent, screen, refs, follows, tap, F: win.luntaFigures };
}

test('the figure the paragraphs on screen mention, weighted towards the middle', () => {
  const p = page();
  p.screen({ p1: at(450, 520) });
  assert.deepEqual(p.F.follow(true), { fig: 0, panel: '', pinned: false });
  // a paragraph in the middle about figure 2 outweighs one at the top about figure 1
  p.screen({ p1: at(0, 60), p2: at(480, 560) });
  assert.deepEqual(p.F.followNow(), { fig: 1, panel: 'B', pinned: false });
  // figure 3 alone in the middle
  p.screen({ p3: at(470, 530) });
  assert.equal(p.F.followNow().fig, 2);
});

test('the figure shown stays while it still counts nearly as much (no flicker)', () => {
  const p = page();
  p.screen({ p1: at(480, 540) });
  p.F.follow(true);
  assert.equal(p.F.followNow().fig, 0);
  // figure 2's paragraph a little nearer the middle than figure 1's: figure 1 stays
  p.screen({ p1: at(380, 440), p2: at(470, 530) });
  assert.equal(p.F.followNow().fig, 0);
  // figure 1's paragraph near the top now: figure 2
  p.screen({ p1: at(20, 80), p2: at(470, 530) });
  assert.equal(p.F.followNow().fig, 1);
  // sent only when it changed
  const n = p.follows().length;
  p.F.followNow();
  assert.equal(p.follows().length, n);
});

test('a figure placed in the text on screen counts too', () => {
  const p = page();
  p.F.follow(true);
  p.screen({ F3: at(300, 700) });
  assert.equal(p.F.followNow().fig, 2);
  // but a mention in the middle counts more than a figure at the edge
  p.screen({ F3: at(900, 1100), p1: at(480, 540) });
  assert.equal(p.F.followNow().fig, 0);
});

test('nothing on screen: the figure shown stays; at the start, the first figure', () => {
  const p = page();
  p.screen({ p4: at(400, 500) });
  assert.deepEqual(p.F.follow(true), { fig: 0, panel: '', pinned: false });
  p.screen({ p3: at(400, 500) });
  assert.equal(p.F.followNow().fig, 2);
  p.screen({ p4: at(400, 500) });
  assert.equal(p.F.followNow().fig, 2);
});

test('the panel the text names, and its part of the legend', () => {
  const p = page();
  p.screen({ p2: at(450, 550) });
  p.F.follow(true);
  const f = p.follows().at(-1);
  assert.equal(f.index, 1);
  assert.equal(f.label, 'Figure 2');
  assert.equal(f.panel, 'B');
  assert.equal(f.pinned, false);
  assert.equal(f.count, 3);
  const shown = f.title ? `${f.title} ${f.caption}` : f.caption;
  assert.deepEqual(f.ranges.map(([s, e]) => shown.slice(s, e)), ['(B, C) Rates at P14 and P28;']);
  // a paragraph naming no panel: none
  p.screen({ p1: at(480, 520) });
  assert.deepEqual(p.F.followNow(), { fig: 0, panel: '', pinned: false });
  // "Figure 3 … Figure 3A" in one paragraph: its panel A
  p.screen({ p3: at(480, 520) });
  assert.deepEqual(p.F.followNow(), { fig: 2, panel: 'A', pinned: false });
});

test('legend parts: parenthesised, listed, ranges and bare markers', () => {
  const { F } = page();
  const parts = (text, l) => F.legendParts(text, l).map(([s, e]) => text.slice(s, e));
  const cap = 'Firing by age. (A) Recordings. (B, C) Rates at P14 and P28; (D–F) after weaning.';
  assert.deepEqual(parts(cap, 'a'), ['(A) Recordings.']);
  assert.deepEqual(parts(cap, 'C'), ['(B, C) Rates at P14 and P28;']);
  assert.deepEqual(parts(cap, 'E'), ['(D–F) after weaning.']);
  assert.deepEqual(parts(cap, 'G'), []);
  assert.deepEqual(parts('Spines. A, Dendrites at P14. B, Counts per 10 µm.', 'B'), ['B, Counts per 10 µm.']);
  assert.deepEqual(parts('Overview. (a) Sections. (b) Layers. (c) Agreement.', 'B'), ['(b) Layers.']);
  assert.deepEqual(parts('Overview. a) Sections. b) Layers.', 'A'), ['a) Sections.']);
  assert.deepEqual(parts('No panels here, at all.', 'A'), []);
  assert.deepEqual(parts(cap, ''), []);
});

test('tapping a mention pins its figure; tapping it again follows the text again', () => {
  const p = page();
  p.screen({ p1: at(450, 550) });
  p.F.follow(true);
  const fig3 = p.refs().find((r) => r.textContent === 'Figure 3A');
  const ev = p.tap(fig3);
  assert.equal(ev.defaultPrevented, true, 'no viewer, no page turn');
  assert.equal(p.sent.filter((x) => x.all).length, 0, 'the viewer is not opened');
  let f = p.follows().at(-1);
  assert.deepEqual([f.index, f.panel, f.pinned], [2, 'A', true]);
  assert.deepEqual(f.ranges.map(([s, e]) => (f.title ? `${f.title} ${f.caption}` : f.caption).slice(s, e)), ['A, Dendrites.']);
  // scrolling elsewhere: the pinned figure stays
  p.screen({ p2: at(450, 550) });
  assert.deepEqual(p.F.followNow(), { fig: 2, panel: 'A', pinned: true });
  // the same mention again: following, the figure the text is about now
  p.tap(fig3);
  f = p.follows().at(-1);
  assert.deepEqual([f.index, f.panel, f.pinned], [1, 'B', false]);
  // pinned from the panel's button, and unpinned there
  assert.deepEqual(p.F.pin(0, ''), { fig: 0, panel: '', pinned: true });
  assert.deepEqual(p.F.unpin(), { fig: 1, panel: 'B', pinned: false });
});

test('not following (no panel): a mention opens the figure viewer as before', () => {
  const p = page();
  const ref = p.refs().find((r) => r.textContent === 'Fig. 2B');
  p.tap(ref);
  const open = p.sent.find((x) => x.all);
  assert.ok(open, 'the viewer opened');
  assert.deepEqual([open.index, open.panel], [1, 'B']);
  assert.equal(p.follows().length, 0);
  // following turned off unpins
  p.F.follow(true);
  p.F.pin(2, '');
  p.F.follow(false);
  assert.equal(p.F.followNow(), null);
  p.screen({ p1: at(450, 550) });
  assert.deepEqual(p.F.follow(true), { fig: 0, panel: '', pinned: false });
});

test('in pages, a mention counts by its own box', () => {
  const p = page(true);
  // the paragraph about figure 2 is on screen, its mention of figure 3 on the next page
  p.screen({ p2: at(400, 600) });
  const [b2, c2, f3] = p.refs().filter((r) => ['Figs. 2C', 'Fig. 2B', '3'].includes(r.textContent));
  b2.__box = at(420, 440); c2.__box = at(560, 580);
  f3.__box = { top: 560, bottom: 580, left: W + 40, right: W + 60, width: 20, height: 20 };
  p.F.follow(true);
  assert.equal(p.F.followNow().fig, 1);
});
