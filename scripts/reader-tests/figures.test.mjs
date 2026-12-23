// The figure script's page side (apple/Shared/FigureViewer.swift): labels, captions and mentions,
// for papers ("Figure 2", "Fig. 2B", "Figures 3A and 3C") and books, which number figures by
// chapter ("Figure 1.2", "Figs. 3.4–3.6", "Figure A.1", "Figure 3-4").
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
globalThis.Element ??= Element;   // the script wraps Element.prototype.scrollIntoView (later, in a timeout)

function figures(html) {
  const doc = parse(html);
  const sent = [];
  const win = run(script, doc, { webkit: { messageHandlers: { fig: { postMessage: (x) => sent.push(x) } } } });
  const list = sent.find((x) => x.list)?.list ?? [];
  // the mentions made tappable: their text and the label of the figure each opens
  const refs = doc.querySelectorAll('span.m-figref').map((s) => [s.textContent, list[+s.getAttribute('data-fig-ref')].label, s.getAttribute('data-panel') ?? '']);
  return { list, refs, win };
}

const fig = (n, cap) => `<figure><img src="../images/f${n}.png" alt="Figure"/><figcaption>${cap}</figcaption></figure>`;

test('a book: chapter-numbered labels and their captions', () => {
  const { list } = figures(`
    <p>Figure 1.2 depicts several regression and classification problems.</p>
    ${fig(1, '<strong>Figure 1.1</strong> Machine learning is an area of artificial intelligence.')}
    ${fig(2, '<strong>Figure 1.2</strong> Regression and classification problems. a) This regression model.')}
    ${fig(3, 'Figure 10.14. Many layers.')}
    ${fig(4, 'Figure A.1 Appendix figure.')}
    ${fig(5, 'Figure S1.2: A supplementary one.')}
    ${fig(6, 'Figure 3-4 Hyphenated.')}
    ${fig(7, 'Figure 1. Overview of a paper.')}`);
  assert.deepEqual(list.map((f) => f.label), ['Figure 1.1', 'Figure 1.2', 'Figure 10.14', 'Figure A.1', 'Figure S1.2', 'Figure 3-4', 'Figure 1']);
  assert.equal(list[0].caption, 'Machine learning is an area of artificial intelligence.');
  assert.equal(list[1].caption, 'Regression and classification problems. a) This regression model.');
  assert.equal(list[2].caption, 'Many layers.');
  assert.equal(list[3].caption, 'Appendix figure.');
  assert.equal(list[6].caption, 'Overview of a paper.');
});

test('a book: mentions open the right figure, ranges and lists of dotted numbers', () => {
  const { refs } = figures(`
    ${fig(1, 'Figure 1.1 One.')}${fig(2, 'Figure 1.2 Two.')}${fig(3, 'Figure 3.4 Three.')}
    ${fig(4, 'Figure 3.5 Four.')}${fig(5, 'Figure 3.6 Five.')}${fig(6, 'Figure A.1 Six.')}${fig(7, 'Figure 2-3 Seven.')}
    <p>Figure 1.2 depicts problems; the model in figure 1.2a predicts a price (Figs. 3.4–3.6), see also
    Figures 1.1 and 3.5, Fig. A.1, Figure 2-3 and figure 1.10, which does not exist. Fig. 1.</p>`);
  assert.deepEqual(refs, [
    ['Figure 1.2', 'Figure 1.2', ''], ['figure 1.2a', 'Figure 1.2', 'a'], ['Figs. 3.4', 'Figure 3.4', ''], ['3.6', 'Figure 3.6', ''],
    ['Figures 1.1', 'Figure 1.1', ''], ['3.5', 'Figure 3.5', ''], ['Fig. A.1', 'Figure A.1', ''], ['Figure 2-3', 'Figure 2-3', ''],
  ]);
});

test('a paper: labels, panels, ranges and lists as before', () => {
  const { list, refs } = figures(`
    ${fig(1, '<strong>Figure 1.</strong> Overview of the study.')}${fig(2, 'Fig. 2 | Results')}${fig(3, 'Figure 3 Maps')}
    ${fig(4, 'Figure S1. Supplementary.')}
    <p>As in Figure 1, Fig. 2B and Figures 1A and 3C (Figs. 2–3; Figure S1). Figure 1.5 is not one of them.</p>`);
  assert.deepEqual(list.map((f) => f.label), ['Figure 1', 'Fig. 2', 'Figure 3', 'Figure S1']);
  assert.equal(list[0].caption, 'Overview of the study.');
  assert.deepEqual(refs, [
    ['Figure 1', 'Figure 1', ''], ['Fig. 2B', 'Fig. 2', 'B'], ['Figures 1A', 'Figure 1', 'A'], ['3C', 'Figure 3', 'C'],
    ['Figs. 2', 'Fig. 2', ''], ['3', 'Figure 3', ''], ['Figure S1', 'Figure S1', ''],
  ]);
});

// Text put into the page after it loaded — the paper's summary card (PaperSummary.swift) — gets the
// same links: "Figure 7" in the summary opens figure 7 of the paper.
test('text added later is linked too (the summary card)', () => {
  const p = figures(`
    ${fig(1, '<strong>Figure 1.</strong> Overview.')}${fig(2, 'Figure 2. The spinal cord.')}
    <p>The paper's own text mentions nothing.</p>`);
  const card = p.win.document.createElement('div');
  card.innerHTML = '<p>The point of Figure 2 is the regional loss.</p>';
  p.win.document.body.appendChild(card);
  p.win.luntaFigures.link(card);
  const refs = card.querySelectorAll('span.m-figref');
  assert.equal(refs.length, 1);
  assert.equal(refs[0].textContent, 'Figure 2');
  assert.equal(p.list[+refs[0].getAttribute('data-fig-ref')].label, 'Figure 2');
});

test('a legend written just after its figure (an older PDF conversion) is that figure\'s', () => {
  const { list, refs } = figures(`
    <figure><img src="../images/p7-figure1.jpg" alt="Figure"/><figcaption><strong>Fig. 1 | A framework.</strong> Overview.</figcaption></figure>
    <p>Correlation r = 0.87 (Fig. 2b). Quantification (Fig. 1a).</p>
    <figure><img src="../images/p10-figure1.jpg" alt="Figure"/></figure><p class="caption"><strong>Fig. 2 | Benchmarking. a,</strong> Retrieval.</p>
    <figure><img src="../images/p12-figure1.jpg" alt="Figure"/></figure><p class="caption">Table 3 is not a figure's legend.</p>
  `);
  assert.deepEqual(list.map((f) => f.label), ['Fig. 1', 'Fig. 2', 'Figure']);
  assert.deepEqual(refs, [['Fig. 2b', 'Fig. 2', 'b'], ['Fig. 1a', 'Fig. 1', 'a']]);
});

test('figure cards are buttons with spoken names; the collapsed figure is left out for a screen reader', () => {
  const { win } = figures(`
    ${fig(1, '<strong>Figure 1.</strong> Cell types in the cortex. Each dot is a cell.')}
    ${fig(2, 'Figure 2')}`);
  const doc = win.document;
  const cards = doc.querySelectorAll('.m-figcard');
  assert.equal(cards.length, 2);
  assert.deepEqual(cards.map((c) => [c.getAttribute('role'), c.getAttribute('tabindex')]), [['button', '0'], ['button', '0']]);
  assert.equal(cards[0].getAttribute('aria-label'), 'Figure 1: Cell types in the cortex.');
  assert.equal(cards[1].getAttribute('aria-label'), 'Figure 2');
  // cards on (the default): the image and caption they stand for are hidden from VoiceOver
  const fig1 = cards[0].parentElement;
  assert.deepEqual(fig1.children.map((c) => c.getAttribute('aria-hidden')), [null, 'true', 'true']);
  // figures in full: the other way round
  win.luntaFigureCards(false);
  assert.deepEqual(fig1.children.map((c) => c.getAttribute('aria-hidden')), ['true', null, null]);
  win.luntaFigureCards(true);
  assert.deepEqual(fig1.children.map((c) => c.getAttribute('aria-hidden')), [null, 'true', 'true']);
  // the regions marked on a figure are in its name
  win.luntaFigures.setRegions(JSON.stringify({ 0: ['green', 'green'] }));
  assert.equal(cards[0].getAttribute('aria-label'), 'Figure 1: Cell types in the cortex., 2 marks');
  win.luntaFigures.setRegions('{}');
  assert.equal(cards[0].getAttribute('aria-label'), 'Figure 1: Cell types in the cortex.');
});

test('a figure card opens with Return or the space bar', () => {
  const doc = parse(`${fig(1, 'Figure 1. One.')}${fig(2, 'Figure 2. Two.')}`);
  const sent = [];
  run(script, doc, { webkit: { messageHandlers: { fig: { postMessage: (x) => sent.push(x) } } } });
  const cards = doc.querySelectorAll('.m-figcard');
  const key = (target, k) => doc.dispatch({ type: 'keydown', key: k, target });
  assert.equal(key(cards[1], 'Enter').defaultPrevented, true);
  assert.equal(sent.at(-1).index, 1);
  key(cards[0], ' ');
  assert.equal(sent.at(-1).index, 0);
  // other keys, and keys elsewhere, are the page's
  const n = sent.length;
  assert.notEqual(key(cards[0], 'a').defaultPrevented, true);
  assert.notEqual(key(doc.querySelector('figcaption'), 'Enter').defaultPrevented, true);
  assert.equal(sent.length, n);
});
