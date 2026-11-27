// The citation card in the reading view (apple/Shared/CitationPopover.swift): clicking a citation
// shows its reference with "Add to Lunta" as a lunta://cite link the app handles: ?doi=, ?arxiv=,
// or ?ref=<the reference's text> when it has neither (the app looks the DOI up).
// Run: node --test scripts/reader-tests/

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const src = readFileSync(join(repo, 'apple/Shared/CitationPopover.swift'), 'utf8').replace(/\r\n/g, '\n');
const m = src.match(/static let citationJS = #"""\n([\s\S]*?)\n([ \t]*)"""#/);
assert.ok(m, 'citationJS literal');
const script = m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n');

/** The page, with what the card needs from a browser that mini-dom leaves out (events, layout, style). */
function page(html) {
  const doc = parse(html);
  const El = doc.createElement('x').constructor;
  const listeners = [];
  const on = function (type, fn) { listeners.push({ node: this, type, fn }); };
  El.prototype.addEventListener = on;
  doc.addEventListener = on;
  El.prototype.remove = function () { const p = this.parentNode; if (p) p.childNodes.splice(p.childNodes.indexOf(this), 1); this.parentNode = null; };
  El.prototype.getBoundingClientRect = () => ({ left: 10, top: 10, right: 30, bottom: 25, width: 20, height: 15 });
  El.prototype.contains = function (n) { for (; n; n = n.parentNode) if (n === this) return true; return false; };
  Object.defineProperty(El.prototype, 'style', { configurable: true, get() { return (this._style ??= {}); } });
  Object.defineProperty(El.prototype, 'offsetWidth', { configurable: true, get: () => 300 });
  Object.defineProperty(El.prototype, 'offsetHeight', { configurable: true, get: () => 100 });
  Object.defineProperty(El.prototype, 'className', { configurable: true, get() { return this.getAttribute('class') ?? ''; }, set(v) { this.setAttribute('class', v); } });
  Object.defineProperty(El.prototype, 'innerHTML', { configurable: true, get() { return this.textContent; }, set(t) { this.textContent = t; } });
  const win = run(script, doc, {
    innerWidth: 800, innerHeight: 600,
    getComputedStyle: () => ({ backgroundColor: '#fff', color: '#000' }),
    getSelection: () => ({ isCollapsed: true }),
    addEventListener: () => {},
  });
  // the script calls the globals; give it the window's
  return { doc, win, listeners };
}

function click(p, target) {
  let stopped = false;
  const ev = { target, preventDefault() {}, stopPropagation() { stopped = true; } };
  for (const l of p.listeners) if (l.node === p.doc && l.type === 'click') l.fn(ev);
  return stopped;
}

const html = `
  <p>As shown <a id="c1" href="#r1">1</a> and <a id="c2" href="#r2">2</a> and <a id="c3" href="#r3">3</a>.</p>
  <section><h2>References</h2><ol class="refs">
    <li id="r1">Smith J. A title. Nature 2019. <a href="https://doi.org/10.1038/s41586-019-1234-5">doi</a></li>
    <li id="r2">Doe A. Preprint. arXiv:2101.01234, 2021.</li>
    <li id="r3">Hanahan D, Weinberg RA. Hallmarks of cancer: the next generation. Cell. 2011;144:646–674.</li>
  </ol></section>`;

function card(p) {
  const c = p.doc.documentElement.children.find((e) => e.className === 'm-cite');
  if (!c) return null;
  const btns = c.querySelectorAll('a').filter((a) => a.classList.contains('m-cite-btn'));
  return { text: c.querySelector('.m-cite-ref').textContent, buttons: btns.map((b) => [b.textContent, b.getAttribute('href')]) };
}

// globalThis stands in for the page's window while the click handler runs
function withGlobals(p, fn) {
  const saved = {};
  for (const k of ['getComputedStyle', 'getSelection', 'innerWidth', 'innerHeight', 'location']) { saved[k] = globalThis[k]; }
  Object.assign(globalThis, { getComputedStyle: p.win.getComputedStyle, getSelection: p.win.getSelection, innerWidth: 800, innerHeight: 600 });
  try { return fn(); } finally { for (const k of Object.keys(saved)) { if (saved[k] === undefined) delete globalThis[k]; else globalThis[k] = saved[k]; } }
}

test('a citation with a DOI: Add to Lunta by DOI', () => {
  const p = page(html);
  withGlobals(p, () => {
    assert.equal(click(p, p.doc.getElementById('c1')), true);
    const c = card(p);
    assert.match(c.text, /^Smith J\. A title/);
    assert.deepEqual(c.buttons.find((b) => b[0] === 'Add to Lunta'), ['Add to Lunta', 'lunta://cite?doi=10.1038%2Fs41586-019-1234-5']);
  });
});

test('a citation with an arXiv number: Add to Lunta by arXiv', () => {
  const p = page(html);
  withGlobals(p, () => {
    click(p, p.doc.getElementById('c2'));
    assert.deepEqual(card(p).buttons.find((b) => b[0] === 'Add to Lunta'), ['Add to Lunta', 'lunta://cite?arxiv=2101.01234']);
  });
});

test('a citation without either: Add to Lunta by its text, and Search', () => {
  const p = page(html);
  withGlobals(p, () => {
    click(p, p.doc.getElementById('c3'));
    const c = card(p);
    const add = c.buttons.find((b) => b[0] === 'Add to Lunta');
    assert.ok(add, 'Add to Lunta');
    assert.ok(add[1].startsWith('lunta://cite?ref='));
    assert.equal(decodeURIComponent(add[1].slice('lunta://cite?ref='.length)),
      'Hanahan D, Weinberg RA. Hallmarks of cancer: the next generation. Cell. 2011;144:646–674.');
    assert.ok(c.buttons.some((b) => b[0] === 'Search' && b[1].startsWith('https://scholar.google.com/')));
    // the app reports back
    p.win.luntaCiteDone('Added to your library');
    const done = card(p).buttons.find((b) => b[0] === 'Added to your library');
    assert.deepEqual(done, ['Added to your library', null]);
  });
});

test("a bioRxiv page's reference: without its link buttons and label, and its DOI from the CrossRef button", () => {
  // as "Use this page's full text" keeps a HighWire reference (bioRxiv, medRxiv, many society journals)
  const p = page(`
    <p>Profiles <a id="c3" href="ch14.xhtml#ref-3">3</a>.</p>
    <section><h2>References</h2><ol class="refs">
      <li>[3].<span id="ref-3"></span><a href="ch02.xhtml#xref-ref-3-1">↵</a>Kuilman T, et al. Preserved genetic diversity in organoids. Proc Natl Acad Sci U S A. 2015;112(43):13308–13311. <a href="https://www.biorxiv.org/content/10.64898/%7Bopenurl%7D?query=x">OpenUrl</a><a href="https://www.biorxiv.org/lookup/ijlink/abc">Abstract/FREE Full Text</a><a href="https://www.biorxiv.org/lookup/external-ref?access_num=10.1073/pnas.1516689112&amp;link_type=DOI">CrossRef</a><a href="https://www.biorxiv.org/lookup/external-ref?access_num=26460009&amp;link_type=MED">PubMed</a></li>
    </ol></section>`);
  withGlobals(p, () => {
    assert.equal(click(p, p.doc.getElementById('c3')), true);
    const c = card(p);
    assert.equal(c.text.trim(), 'Kuilman T, et al. Preserved genetic diversity in organoids. Proc Natl Acad Sci U S A. 2015;112(43):13308–13311.');
    assert.deepEqual(c.buttons.find((b) => b[0] === 'Add to Lunta'), ['Add to Lunta', 'lunta://cite?doi=10.1073%2Fpnas.1516689112']);
  });
});

test('a citation that is not a link (a reading view made from a PDF): superscript numbers and [1-3] open the card', () => {
  const p = page(`
    <p>Protein structure.<sup id="s">1,2</sup> And organoids <span id="t">profiles</span>.</p>
    <section><h2>References</h2><ol class="refs" style="list-style-type: none">
      <li>1. Lam, R. et al. Learning skillful medium-range global weather forecasting. Science 382, 1416–1421 (2023).</li>
      <li>2. Jumper, J. et al. Highly accurate protein structure prediction with AlphaFold. Nature 596, 583–589 (2021).</li>
    </ol></section>`);
  withGlobals(p, () => {
    const sup = p.doc.getElementById('s');
    assert.equal(click(p, sup.childNodes[0].parentNode), true);
    const c = card(p);
    assert.match(c.text.trim(), /^Lam, R\. et al\. Learning skillful/);
  });
  // ordinary words open nothing
  const q = page(`<p>Some <span id="t">profiles</span>.</p><ol class="refs"><li>1. Lam, R. (2023).</li></ol>`);
  withGlobals(q, () => assert.equal(click(q, q.doc.getElementById('t')), false));
});

test('a citation range shows every reference in it: linked [1-3] (links on 1 and 3) and a superscript 1–3', () => {
  const refs = `<section><h2>References</h2><ol class="refs">
      <li id="r1">1. Alpha A. First. 2020.</li><li id="r2">2. Beta B. Second. 2021.</li><li id="r3">3. Gamma C. Third. 2022.</li></ol></section>`;
  const texts = (p) => p.doc.documentElement.children.find((e) => e.className === 'm-cite').querySelectorAll('div').filter((d) => d.className === 'm-cite-ref').map((d) => d.textContent.trim().slice(0, 5));
  const p = page(`<p>Profiles [<a id="c1" href="#r1">1</a>-<a id="c3" href="#r3">3</a>].</p>${refs}`);
  withGlobals(p, () => {
    assert.equal(click(p, p.doc.getElementById('c3')), true);
    assert.deepEqual(texts(p), ['Alpha', 'Beta ', 'Gamma']);
  });
  const q = page(`<p>Profiles.<sup id="s">1–3</sup></p>${refs}`);
  withGlobals(q, () => {
    assert.equal(click(q, q.doc.getElementById('s')), true);
    assert.deepEqual(texts(q), ['Alpha', 'Beta ', 'Gamma']);
  });
});

test('author–year citations: "(Jaume et al., 2024)", two in one, and "Jaume et al. (2024)" open the card with their references', () => {
  const html = `<p id="t1">Datasets such as HEST-1k (Jaume et al., 2024) offer a path.</p>
    <p id="t2">Models (Chen et al., 2024; Ogut and Lee, 2023a) do this.</p>
    <p id="t3">As Jaume et al. (2024) showed.</p>
    <section><h2>References</h2>
      <p>Richard J Chen, Tong Ding, Guillaume Jaume, et al. Towards a general-purpose foundation model. Nature Medicine, 30(3):850–862, 2024.</p>
      <p>Guillaume Jaume, Paul Doucet, Andrew H Song, et al. HEST-1k: A dataset for spatial transcriptomics and histology image analysis. NeurIPS, 2024.</p>
      <p>Sevda Ogut and Kim Lee. A study. Journal, 2023.</p>
    </section>`;
  const open = (id, at) => {
    const p = page(html);
    const text = p.doc.getElementById(id).childNodes[0];
    // what a browser gives: the text under the click and the offset in it
    p.doc.caretRangeFromPoint = () => ({ startContainer: text, startOffset: text.data.indexOf(at) + 1 });
    p.doc.createRange = () => ({ setStart() {}, setEnd() {}, getBoundingClientRect: () => ({ left: 10, top: 10, right: 30, bottom: 25, width: 20, height: 15 }) });
    let refs = null;
    withGlobals(p, () => {
      globalThis.document = p.doc;
      try {
        if (click(p, text.parentNode)) {
          refs = p.doc.documentElement.children.find((e) => e.className === 'm-cite').querySelectorAll('div').filter((d) => d.className === 'm-cite-ref').map((d) => d.textContent.trim().slice(0, 16));
        }
      } finally { delete globalThis.document; }
    });
    return refs;
  };
  assert.deepEqual(open('t1', 'Jaume'), ['Guillaume Jaume,']);
  assert.deepEqual(open('t2', 'Chen'), ['Richard J Chen, ', 'Sevda Ogut and K']);
  assert.deepEqual(open('t3', '2024'), ['Guillaume Jaume,']);
  // a parenthesis that isn't a citation opens nothing
  assert.equal(open('t1', 'HEST'), null);
});

test('the card remembers: a reference added stays "Added" when the card opens again, and one already in the library says "In library"', () => {
  const p = page(html);
  withGlobals(p, () => {
    const addBtn = () => card(p).buttons.find((b) => /Lunta|library|Added/.test(b[0]));
    assert.equal(click(p, p.doc.getElementById('c1')), true);
    assert.deepEqual(addBtn(), ['Add to Lunta', 'lunta://cite?doi=10.1038%2Fs41586-019-1234-5']);
    // the app answers that it was added
    p.win.luntaCiteDone('Added to your library');
    click(p, p.doc.body);                                  // closes the card
    assert.equal(click(p, p.doc.getElementById('c1')), true);
    assert.deepEqual(addBtn(), ['Added to your library', null]);
    // a paper the app says is in the library
    p.win.luntaSetLibrary(['10.1038/s41586-019-1234-5']);
    const q = page(html);
    q.win.luntaSetLibrary(['10.1038/S41586-019-1234-5']);
    withGlobals(q, () => {
      assert.equal(click(q, q.doc.getElementById('c1')), true);
      assert.equal(card(q).buttons.find((b) => /Lunta|library/.test(b[0]))[0], 'In library · Open');
    });
  });
});

// citations shown alike (luntaMarkCitations): a linked "¹" (a publisher page's) and the plain "2,3"
// beside it (the page's group citations had no link) — a paper on chronic active lesions in MS
const fiveRefs = `<section><h2>References</h2><ol class="refs">
    <li id="bib1">Dal-Bianco A. Chronic active lesions. 2024.</li><li id="bib2">Absinta M. Persistent rim. 2016.</li>
    <li id="bib3">Bagnato F. Imaging chronic active lesions. 2024.</li><li id="bib4">Absinta M. Disability in vivo. 2019.</li>
    <li id="bib5">Maggi P. Paramagnetic rim lesions. 2020.</li></ol></section>`;
const marks = (el) => el.querySelectorAll('span').filter((s) => s.className === 'm-cite-num').map((s) => s.textContent);
const cardRefs = (p) => p.doc.documentElement.children.find((e) => e.className === 'm-cite').querySelectorAll('div')
  .filter((d) => d.className === 'm-cite-ref').map((d) => d.textContent.trim().split(' ')[0]);

test('superscript citations look and work alike: "¹" linked, "2,3", "2,4,5", "3–5", "1,3–5" not; each number underlined, not the commas', () => {
  const body = `<p id="p">in multiple sclerosis (MS).<span id="body-ref-sref1"></span><a id="l1" href="#bib1"><sup>1</sup></a> Rims on MRI,<span id="body-ref-sref3-1"></span><sup id="s23">2,3</sup> at the lesion edge.<sup id="s245">2,4,5</sup> Ranges.<sup id="r">3–5</sup> Mixed.<sup id="m">1,3–5</sup> Also 10<sup id="u">3</sup> cells per cm<sup id="cm">2</sup>, x<sup id="x">2</sup>, and too many.<sup id="big">2,9</sup></p>
    <p>Richard M. Ransohoff <sup id="by">1,2</sup></p>`;
  const p = page(body + fiveRefs);
  const para = p.doc.getElementById('p'), text = para.textContent;
  const sup = (id) => p.doc.getElementById(id);
  for (const [id, nums] of [['s23', ['2', '3']], ['s245', ['2', '4', '5']], ['r', ['3', '5']], ['m', ['1', '3', '5']]]) {
    assert.ok(sup(id).classList.contains('m-cite-mark'), id);
    assert.deepEqual(marks(sup(id)), nums, id);
  }
  // the linked one: the same marks, the link's own underline off
  assert.ok(para.querySelector('sup').classList.contains('m-cite-mark'));
  assert.deepEqual(marks(para.querySelector('sup')), ['1']);
  assert.ok(sup('l1').classList.contains('m-cite-a'));
  // the separators stay plain text
  assert.equal(sup('s245').childNodes.filter((n) => n.nodeType === 3).map((n) => n.data).join(''), ',,');
  // not citations: a power of ten, a unit, a variable, a number past the list's end, a byline's marks
  for (const id of ['u', 'cm', 'x', 'big', 'by']) assert.ok(!sup(id).classList.contains('m-cite-mark'), id);
  // the text is the same (highlights are stored by its offsets)
  assert.equal(para.textContent, text);
  assert.equal(text.includes('MRI,2,3 at'), true);
  withGlobals(p, () => {
    assert.equal(click(p, marks(sup('s23')).length && sup('s23').querySelector('span')), true);
    assert.deepEqual(cardRefs(p), ['Absinta', 'Bagnato']);
    click(p, p.doc.body ?? p.doc.documentElement);
    assert.equal(click(p, sup('m').querySelectorAll('span')[1]), true);
    assert.deepEqual(cardRefs(p), ['Dal-Bianco', 'Bagnato', 'Absinta', 'Maggi']);
  });
});

test('superscript digits and bracketed numbers in the text: "x.¹", "MRI,²˒³", "edge.²˒⁴˒⁵", "[2,3]", "[2–5]"; not "10³ cells" or "[0,1]"', () => {
  const p = page(`<p id="q">Seen in x.¹ Rims on MRI,²˒³ at the edge.²˒⁴˒⁵ Then [2,3] and [2–5] and [3-5]; 10³ cells in [0,1] and 5 mm³.</p>` + fiveRefs);
  const q = p.doc.getElementById('q'), text = q.textContent;
  const groups = q.querySelectorAll('span').filter((s) => s.className === 'm-cite-mark').map((s) => s.textContent);
  assert.deepEqual(groups, ['¹', '²˒³', '²˒⁴˒⁵', '[2,3]', '[2–5]', '[3-5]']);
  assert.equal(q.textContent, text);
  withGlobals(p, () => {
    const g = q.querySelectorAll('span').filter((s) => s.className === 'm-cite-mark');
    assert.equal(click(p, g[2].querySelector('span')), true);
    assert.deepEqual(cardRefs(p), ['Absinta', 'Absinta', 'Maggi']);
    click(p, q);
    assert.equal(click(p, g[4]), true);
    assert.deepEqual(cardRefs(p), ['Absinta', 'Bagnato', 'Absinta', 'Maggi']);
  });
  // no numbered reference list: nothing is marked
  const r = page(`<p id="q">Rims on MRI,<sup>2,3</sup> and [2,3].</p>`);
  assert.equal(r.doc.getElementById('q').querySelectorAll('span').length, 0);
});
