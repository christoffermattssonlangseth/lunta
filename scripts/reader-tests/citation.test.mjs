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

test('a reference list the PDF broke in two (a box between its entries): citations past the first part still open their card', () => {
  const p = page(`
    <p>Muscle mass<sup id="s">3</sup> and strength.</p>
    <section><h1>References</h1><ol class="refs" style="list-style-type: none">
      <li>1. Argilés, J. M. et al. Skeletal muscle regulates metabolism. J. Am. Med. Dir. Assoc. 17, 789–796 (2016).</li>
    </ol><h3>Structure</h3><ul><li>Can robust biomarkers of muscle force production be developed?</li></ul>
    <ol class="refs" style="list-style-type: none">
      <li>2. Doe, A. Second reference about muscle. Nature 1, 1–2 (2020).</li>
      <li>3. Roe, B. Third reference about strength. Cell 2, 3–4 (2021).</li>
    </ol></section>`);
  withGlobals(p, () => {
    assert.equal(click(p, p.doc.getElementById('s')), true, 'the citation past the first part opens nothing');
    assert.match(card(p).text.trim(), /^Roe, B\. Third reference/);
  });
});

test('a reference list cut one line late (the first entry only "1.", each other ending with the next number): the card shows the entry', () => {
  // bioRxiv 10.64898/2026.09.06.749692 read from its Word PDF before the converter joined "1.<tab>Valletta M, …"
  const p = page(`
    <p>The use of soluble biomarkers is still limited in clinical practice<sup id="s1">1</sup>, such as NfL<sup id="s2">2</sup> and GFAP<sup id="s3">3</sup>.</p>
    <section><h1>REFERENCES</h1><ol class="refs" style="list-style-type: none; padding-left: 0"><li>1.</li><li>Valletta M, Briel N, Yuksekel I, et al. Fluid biomarkers for neurodegenerative diseases: a comprehensive update. <em>Alzheimers Res Ther</em>. Dec 20 2025;18(1):12. doi:10.1186/s13195-025-01919-z 2.</li><li>Khalil M, Teunissen CE, Lehmann S, et al. Neurofilaments as biomarkers in neurological disorders. <em>Nat Rev Neurol</em>. May 2024;20(5):269-287. doi:10.1038/s41582-024-00955-x 3.</li><li>Abdelhak A, Foschi M, Abu-Rumeileh S, et al. Blood GFAP as an emerging biomarker in brain and spinal cord disorders. <em>Nat Rev Neurol</em>. Mar 2022;18(3):158-172. doi:10.1038/s41582-021-00616-3</li></ol></section>`);
  withGlobals(p, () => {
    const texts = ['s1', 's2', 's3'].map((id) => {
      const sup = p.doc.getElementById(id);
      const target = sup.querySelector('.m-cite-num') || sup;
      assert.equal(click(p, target), true, id);
      return card(p).text.trim();
    });
    assert.match(texts[0], /^Valletta M, Briel N.*01919-z$/);
    assert.match(texts[1], /^Khalil M, Teunissen CE.*00955-x$/);
    assert.match(texts[2], /^Abdelhak A, Foschi M.*00616-3$/);
  });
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
  const p = page(html);
  const ay = (id) => p.doc.getElementById(id).querySelectorAll('span').filter((s) => s.classList.contains('m-cite-ay'));
  assert.deepEqual(ay('t1').map((s) => s.textContent), ['Jaume et al.', '2024']);
  assert.deepEqual(ay('t3').map((s) => s.textContent), ['Jaume et al.', '2024']);
  // "2023a" isn't the list's "2023": not marked (a tap still finds it, below)
  assert.deepEqual(ay('t2').map((s) => s.textContent), ['Chen et al.', '2024']);
  const refs = () => p.doc.documentElement.children.find((e) => e.className === 'm-cite').querySelectorAll('div').filter((d) => d.className === 'm-cite-ref').map((d) => d.textContent.trim().slice(0, 16));
  withGlobals(p, () => {
    assert.equal(click(p, ay('t1')[0]), true);
    assert.deepEqual(refs(), ['Guillaume Jaume,']);
    assert.equal(click(p, ay('t2')[1]), true);
    assert.deepEqual(refs(), ['Richard J Chen, ']);
  });
  // a citation not marked: the text under the click, as before
  const open = (id, at) => {
    const q = page(html);
    const el = q.doc.getElementById(id), text = el.childNodes.filter((n) => n.nodeType === 3).find((n) => n.data.includes(at));
    q.doc.caretRangeFromPoint = () => ({ startContainer: text, startOffset: text.data.indexOf(at) + 1 });
    q.doc.createRange = () => ({ setStart() {}, setEnd() {}, getBoundingClientRect: () => ({ left: 10, top: 10, right: 30, bottom: 25, width: 20, height: 15 }) });
    let out = null;
    withGlobals(q, () => {
      globalThis.document = q.doc;
      try {
        if (click(q, el)) out = q.doc.documentElement.children.find((e) => e.className === 'm-cite').querySelectorAll('div').filter((d) => d.className === 'm-cite-ref').map((d) => d.textContent.trim().slice(0, 16));
      } finally { delete globalThis.document; }
    });
    return out;
  };
  assert.deepEqual(open('t2', 'Ogut'), ['Richard J Chen, ', 'Sevda Ogut and K']);   // the whole bracket, as before
  // a parenthesis that isn't a citation opens nothing
  assert.equal(open('t1', 'HEST'), null);
});

// author–year citations marked (luntaMarkCitations): the names and each year, strictly by the list
const ayList = `<section><h2>References</h2><ol class="refs" style="list-style-type: none">
    <li id="smith20">Smith J, Brown K, Lee M. 2020. Cells in culture. <em>Cell</em> 1:1–10.</li>
    <li id="smith19">Smith J. 2019. Alone at last. <em>Nature</em> 2:3.</li>
    <li id="sj19">Smith, J. A., &amp; Jones, B. (2019). Two of us. <em>Science</em>, 3, 4.</li>
    <li id="lee21a">Lee H, Park S, Kim D, Choi Y. 2021a. First. <em>eLife</em> 10:e1.</li>
    <li id="lee21b">Lee H, Park S, Kim D. 2021b. Second. <em>eLife</em> 10:e2.</li>
    <li id="boer">de Boer A, Visser R, Bakker T. 2018. Dutch cells. <em>PLOS Biol</em> 16:e5.</li>
    <li id="maaten">van der Maaten L, Hinton G. 2008. Visualizing data using t-SNE. <em>JMLR</em> 9:2579–2605.</li>
    <li id="gp">Jorge Garcia Pombo, Christoffer Mattsson Langseth. Reading papers. Lunta Notes, 2025.</li>
    <li id="diez">Díez-Del-Molino D, Sánchez-Barreiro F, Barnes I. 2018. Quantifying genetic erosion. <em>TREE</em> 33:176.</li>
    <li id="obrien">O'Brien SJ, Johnson WE. 2007. The evolution of cats. <em>Sci Am</em> 297:68.</li>
    <li id="may">May RM. 2020. Stability and complexity. <em>Princeton</em>.</li>
    <li id="wang1">Wang X, Li Y, Zhou Z. 2022. One. <em>Cell Rep</em> 1:1.</li>
    <li id="wang2">Wang X, Chen Q, Zhou Z. 2022. Other. <em>Cell Rep</em> 1:2.</li>
  </ol></section>`;
const ayMarks = (el) => el.querySelectorAll('span').filter((s) => s.classList.contains('m-cite-ay'));
const ayTexts = (el) => ayMarks(el).map((s) => s.textContent);
// the ids of the references in the card a click on `span` opens
function ayCard(p, span) {
  let ids = null;
  withGlobals(p, () => {
    if (click(p, span)) {
      const lis = p.doc.querySelector('ol.refs').querySelectorAll('li');
      ids = p.doc.documentElement.children.find((e) => e.className === 'm-cite').querySelectorAll('div')
        .filter((d) => d.className === 'm-cite-ref')
        .map((d) => lis.find((li) => li.textContent.trim().startsWith(d.textContent.trim().slice(0, 24)))?.id ?? d.textContent);
    }
    click(p, p.doc.body ?? p.doc.documentElement);
  });
  return ids;
}

test('author–year citations look and work alike: parenthetical, narrative, several in one, letters, et al., "&"', () => {
  const body = `<p id="a">Cells grow (Smith et al., 2020) and divide (Smith and Jones, 2019; Lee et al., 2021a, 2021b).</p>
    <p id="b">As Smith et al. (2020) and Smith &amp; Jones (2019) showed, and Smith (2019) before them (e.g., Smith et al. 2020; see Smith 2019, p. 12).</p>
    <p id="c">Lee et al. (2021a,b) and Lee et al., 2021b agree (Smith, et al., 2020).</p>`;
  const p = page(body + ayList);
  const el = (id) => p.doc.getElementById(id);
  const texts = Object.fromEntries(['a', 'b', 'c'].map((id) => [id, el(id).textContent]));
  assert.deepEqual(ayTexts(el('a')), ['Smith et al.', '2020', 'Smith and Jones', '2019', 'Lee et al.', '2021a', '2021b']);
  assert.deepEqual(ayTexts(el('b')), ['Smith et al.', '2020', 'Smith & Jones', '2019', 'Smith', '2019', 'Smith et al.', '2020', 'Smith', '2019']);
  assert.deepEqual(ayTexts(el('c')), ['Lee et al.', '2021a', 'b', 'Lee et al.', '2021b', 'Smith, et al.', '2020']);
  // only names and years: brackets, commas, semicolons and "e.g." stay plain text
  for (const id of ['a', 'b', 'c']) assert.equal(el(id).textContent, texts[id], id);
  assert.ok(ayMarks(el('a')).every((s) => s.classList.contains('m-cite-mark') && s.classList.contains('m-cite-num')));
  // each year its reference; the names every year's
  const a = ayMarks(el('a')), b = ayMarks(el('b')), c = ayMarks(el('c'));
  assert.deepEqual(ayCard(p, a[0]), ['smith20']);
  assert.deepEqual(ayCard(p, a[1]), ['smith20']);
  assert.deepEqual(ayCard(p, a[3]), ['sj19']);
  assert.deepEqual(ayCard(p, a[5]), ['lee21a']);
  assert.deepEqual(ayCard(p, a[6]), ['lee21b']);
  assert.deepEqual(ayCard(p, a[4]), ['lee21a', 'lee21b']);           // "Lee et al." of "2021a, 2021b": both
  assert.deepEqual(ayCard(p, b[5]), ['smith19']);                     // "Smith (2019)": the one by Smith alone
  assert.deepEqual(ayCard(p, b[3]), ['sj19']);
  assert.deepEqual(ayCard(p, c[2]), ['lee21b']);                      // "2021a,b": the b
});

test('author–year citations: "et al" without its period, "et al.," and "et al,"; an entry with "et al (2020)"', () => {
  const list = `<section><h2>References</h2><ol class="refs" style="list-style-type: none">
    <li id="yuste">Yuste R, Hawrylycz M, Aalling N, Aguilar-Valles A, Arendt D, et al (2020) A community-based transcriptomics classification and nomenclature of neocortical cell types. Nat Neurosci: 1–13</li>
    <li id="smith20">Smith J, Brown K, Lee M. 2020. Cells in culture. <em>Cell</em> 1:1–10.</li>
  </ol></section>`;
  const p = page(`<p id="a">Cell types (Yuste et al, 2020), as before (Smith et al., 2020; Smith et al, 2020) and Yuste et al (2020) said (Smith, et al, 2020).</p>` + list);
  const a = p.doc.getElementById('a'), text = a.textContent;
  assert.deepEqual(ayTexts(a), ['Yuste et al', '2020', 'Smith et al.', '2020', 'Smith et al', '2020', 'Yuste et al', '2020', 'Smith, et al', '2020']);
  assert.equal(a.textContent, text);
  assert.deepEqual(ayCard(p, ayMarks(a)[1]), ['yuste']);
  assert.deepEqual(ayCard(p, ayMarks(a)[5]), ['smith20']);
});

test('author–year citations: particles, compound, hyphenated and accented names, and two by the same authors in a year', () => {
  const p = page(`<p id="a">Shown by de Boer et al. (2018), with t-SNE (van der Maaten and Hinton, 2008; Van der Maaten &amp; Hinton 2008), in Lunta (Garcia Pombo and Mattsson Langseth, 2025), lost diversity (Díez-Del-Molino et al., 2018) and cats (O’Brien and Johnson, 2007). Two (Wang et al., 2022).</p>
    <figure><img src="x.png"/><figcaption id="cap">Data from Smith et al. (2020).</figcaption></figure>` + ayList);
  const a = p.doc.getElementById('a'), text = a.textContent;
  assert.deepEqual(ayTexts(a), ['de Boer et al.', '2018', 'van der Maaten and Hinton', '2008', 'Van der Maaten & Hinton', '2008',
    'Garcia Pombo and Mattsson Langseth', '2025', 'Díez-Del-Molino et al.', '2018', 'O’Brien and Johnson', '2007', 'Wang et al.', '2022']);
  assert.equal(a.textContent, text);
  // "Wang et al., 2022" is two references: the card shows both
  assert.deepEqual(ayCard(p, ayMarks(a)[13]), ['wang1', 'wang2']);
  assert.deepEqual(ayCard(p, ayMarks(a)[7]), ['gp']);
  assert.deepEqual(ayCard(p, ayMarks(a)[2]), ['maaten']);
  // captions too
  assert.deepEqual(ayTexts(p.doc.getElementById('cap')), ['Smith et al.', '2020']);
});

test('not author–year citations: plain years, names without a reference, wrong years or letters, links, the list itself, tables', () => {
  const p = page(`<p id="a">In 2020 we began. In May 2020 it rained (May, 2020). Figure 2020 is odd. Jones et al. (2020) and Smith et al. (2017) and Lee et al. (2021c) and Smith and Brown (2019) are not in the list.</p>
    <p id="b">See <a href="https://example.org">Smith et al., 2020</a> and the year 2019 alone; Smith 2019 outside brackets.</p>
    <table><tr><td id="td">Smith et al., 2020</td></tr></table>
    <h2 id="h">Smith et al. (2020) revisited</h2>` + ayList);
  // "(May, 2020)" is May RM's book; "May 2020" (a month) is not
  assert.deepEqual(ayTexts(p.doc.getElementById('a')), ['May', '2020']);
  assert.deepEqual(ayTexts(p.doc.getElementById('b')), []);
  assert.deepEqual(ayTexts(p.doc.getElementById('td')), []);
  assert.deepEqual(ayTexts(p.doc.getElementById('h')), []);
  // the reference list's own entries stay as they are
  assert.equal(p.doc.querySelector('ol.refs').querySelectorAll('span').length, 0);
  // no reference list: nothing
  const q = page(`<p id="a">Cells grow (Smith et al., 2020).</p>`);
  assert.equal(q.doc.getElementById('a').querySelectorAll('span').length, 0);
  // marking twice (the shelf arrives) marks nothing again
  p.win.luntaMarkCitations();
  assert.deepEqual(ayTexts(p.doc.getElementById('a')), ['May', '2020']);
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

test('after a short word: "it<sup>4,5</sup>", "in<sup>2</sup>", "it⁴˒⁵" are citations; "cm<sup>2</sup>", "x<sup>2</sup>", "R<sup>2</sup>" are not', () => {
  const p = page(`<p id="q">that project to it<sup id="a">4,5</sup>, seen in<sup id="b">2</sup> mice, and to it⁴˒⁵ again; 3 cm<sup id="c">2</sup>, x<sup id="d">2</sup>, R<sup id="e">2</sup> = 0.9.</p>` + fiveRefs);
  const q = p.doc.getElementById('q'), text = q.textContent;
  const sup = (id) => p.doc.getElementById(id);
  for (const id of ['a', 'b']) assert.ok(sup(id).classList.contains('m-cite-mark'), id);
  for (const id of ['c', 'd', 'e']) assert.ok(!sup(id).classList.contains('m-cite-mark'), id);
  const groups = q.querySelectorAll('span').filter((s) => s.className === 'm-cite-mark').map((s) => s.textContent);
  assert.deepEqual(groups, ['⁴˒⁵']);
  assert.equal(q.textContent, text);
});

test('superscripts after gene and model names, "H&E", "et al" and a space: citations; units, powers, variables and bylines not', () => {
  const refs = `<section><h2>References</h2><ol class="refs">` + Array.from({ length: 50 }, (_, i) => `<li id="bib${i + 1}">Author${i + 1} A. Title. J. 2020;1:2.</li>`).join('') + `</ol></section>`;
  const cites = ['PAX8<sup id="a">35</sup>', 'SLC6A3<sup id="b">45,46</sup>', 'IL-17<sup id="c">9</sup>', 'UNI2-h<sup id="d">42</sup>',
    'HEST-1k<sup id="e">5</sup>', 'E-MTAB-1980<sup id="f">41</sup>', 'H&amp;E<sup id="g">6</sup>', 'Akbarnejad et al<sup id="h">6</sup>',
    'in the liver <sup id="i">16–18</sup>', 'loss of VHL <sup id="j">26,27</sup>', '(Fig. 3h; Methods) <sup id="k">31</sup>'];
  const not = ['10<sup id="n1">3</sup>', '1 cm3<sup id="n2">2</sup>', 'mm2<sup id="n3">4</sup>', 'x<sup id="n4">2</sup>', 'R<sup id="n5">2</sup>',
    'CD4<sup id="n6">+</sup>', 'Jane Smith <sup id="n7">1,2</sup>', 'F1<sup id="n8">8</sup>'];
  const p = page(`<p id="q">${cites.join(' and ')}.</p><p>${not.join(' and ')}.</p>` + refs);
  const sup = (id) => p.doc.getElementById(id);
  for (const id of 'abcdefghijk') assert.ok(sup(id).classList.contains('m-cite-mark'), id);
  for (let i = 1; i <= 8; i++) assert.ok(!sup('n' + i).classList.contains('m-cite-mark'), 'n' + i);
});

// Vancouver style without a space, as in a Word PDF's reading view: the list's entries start "1. "
const twelveRefs = `<section><h1>References</h1><ol class="refs" style="list-style-type: none; padding-left: 0">` +
  Array.from({ length: 12 }, (_, i) => `<li>${i + 1}. Author${i + 1} A. Title ${i + 1}. J. 2020;1(2):3–4.</li>`).join('') + `</ol></section>`;
test('numbers in parentheses glued to a word, ")" or "+": "communications(1,2)", "scRNA-seq)(3)", "seqFISH+(9)", "(10–12)", "(1, 3-5)"', () => {
  const p = page(`<p id="q">Tissue arrangement and intercellular communications(1,2), preserving information lost in single-cell RNA sequencing (scRNA-seq)(3). ` +
    `Useful in cancer(4), between genes(5), and drugs(6). Sequencing-based technologies(SST)(7). Imaging methods, such as MERFISH(8), seqFISH+(9), ` +
    `platforms(10–12) and tools(1, 3-5); cellular functions.(12) Then <strong>Normalization</strong>(11): scaling.</p>` + twelveRefs);
  const q = p.doc.getElementById('q'), text = q.textContent;
  const groups = q.querySelectorAll('span').filter((s) => s.className === 'm-cite-mark').map((s) => s.textContent);
  assert.deepEqual(groups, ['(1,2)', '(3)', '(4)', '(5)', '(6)', '(7)', '(8)', '(9)', '(10–12)', '(1, 3-5)', '(12)', '(11)']);
  assert.equal(q.textContent, text);
  withGlobals(p, () => {
    const g = q.querySelectorAll('span').filter((s) => s.className === 'm-cite-mark');
    assert.equal(click(p, g[0].querySelector('span')), true);
    assert.deepEqual(cardRefs(p), ['Author1', 'Author2']);
    click(p, q);
    assert.equal(click(p, g[8]), true);
    assert.deepEqual(cardRefs(p), ['Author10', 'Author11', 'Author12']);
  });
});

test('not citations in parentheses: a space before, figures, tables, equations, steps, functions, symbols, units, years, n = 3, p-values, numbers not in the list', () => {
  const p = page(`<p id="q">We did two things: (1) we measured, and (2) we counted. See Figure(2), Fig.(3), Table(1), Eq.(2), Equation(4), step(2), ` +
    `Supplementary Table(3), f(2), Cu(2), log(2), exp(1), 10kDa(2), layer 2(3), mice (n=3), (n = 3), (p&lt;0.05), (P = 0.01), in 2019 (2019), ` +
    `cells(2019), cells(13), cells(0), cells(2)a, cells(3)H, e.g.,(4) and a sum over (1,2).</p>` + twelveRefs);
  const q = p.doc.getElementById('q');
  assert.deepEqual(q.querySelectorAll('span').filter((s) => s.className === 'm-cite-mark').map((s) => s.textContent), []);
  // and nothing without a numbered reference list
  const r = page(`<p id="q">Seen in cancer(4) and genes(5).</p>`);
  assert.equal(r.doc.getElementById('q').querySelectorAll('span').length, 0);
});

test('in pages the card keeps out of the bars: below or above the citation, never under the toolbar or the home bar', () => {
  const p = page(html);
  const El = p.doc.createElement('x').constructor;
  const at = (top, h) => {
    El.prototype.getBoundingClientRect = () => ({ left: 100, top, right: 120, bottom: top + 15, width: 20, height: 15 });
    Object.defineProperty(El.prototype, 'offsetHeight', { configurable: true, get: () => h });
    click(p, p.doc.getElementById('c1'));
    return p.doc.documentElement.children.find((e) => e.className === 'm-cite').style.top;
  };
  withGlobals(p, () => {
    // scrolling: as before
    assert.equal(at(460, 100), '483px');
    // pages: the text between 130 and 600 - 56 (toolbar and banner above, the page number and home bar below)
    p.win.luntaPagedInsets = () => [130, 56];
    assert.equal(at(460, 100), '352px', 'above a citation low on the page');
    assert.equal(at(330, 300), '266px', 'a tall card: as low as fits, not up under the toolbar');
    assert.equal(at(140, 100), '163px');
    p.win.luntaPagedInsets = () => null;
    assert.equal(at(330, 300), '22px');
  });
});

test('Add to Lunta goes on in the app: the card can be closed and another reference added meanwhile; each answer goes to its own reference', async () => {
  const p = page(html);
  const addBtn = () => card(p)?.buttons.find((b) => /Lunta|library|Added|Adding|Looking|Couldn/.test(b[0]));
  // pressing the card's Add (its own listener; the link itself goes to the app)
  const press = () => {
    const c = p.doc.documentElement.children.find((e) => e.className === 'm-cite');
    const b = c.querySelectorAll('a').find((a) => a.classList.contains('m-cite-lunta'));
    for (const l of p.listeners) if (l.node === b && l.type === 'click') l.fn({ target: b });
    return b.getAttribute('href');
  };
  const tick = () => new Promise((r) => setTimeout(r, 5));
  const link1 = withGlobals(p, () => { click(p, p.doc.getElementById('c1')); return press(); });
  await tick();
  assert.deepEqual(addBtn(), ['Adding…', link1]);
  // closed, another opened and added too (no DOI: looked up first)
  const link3 = withGlobals(p, () => { click(p, p.doc.body); click(p, p.doc.getElementById('c3')); return press(); });
  await tick();
  assert.deepEqual(addBtn(), ['Looking it up…', link3]);
  // the first one's answer, while the third's card is open: the third's button is left alone
  p.win.luntaCiteDone('Added to your library', link1);
  assert.deepEqual(addBtn(), ['Looking it up…', link3]);
  // the first one's card again: added
  withGlobals(p, () => { click(p, p.doc.body); click(p, p.doc.getElementById('c1')); });
  assert.deepEqual(addBtn(), ['Added to your library', null]);
  // the third's card while it is still being looked up: says so; then its answer, with the card closed
  withGlobals(p, () => { click(p, p.doc.body); click(p, p.doc.getElementById('c3')); });
  assert.deepEqual(addBtn(), ['Looking it up…', link3]);
  withGlobals(p, () => click(p, p.doc.body));
  assert.equal(card(p), null);
  p.win.luntaCiteDone('Added to your library', link3);
  withGlobals(p, () => click(p, p.doc.getElementById('c3')));
  assert.deepEqual(addBtn(), ['Added to your library', null]);
  // not added: the button says why and tries again when tapped (the link stays)
  const link2 = withGlobals(p, () => { click(p, p.doc.body); click(p, p.doc.getElementById('c2')); return press(); });
  p.win.luntaCiteDone('Couldn’t add it', link2);
  assert.deepEqual(addBtn(), ['Couldn’t add it · Try again', link2]);
  withGlobals(p, () => { click(p, p.doc.body); click(p, p.doc.getElementById('c2')); });
  assert.deepEqual(addBtn(), ['Add to Lunta', link2]);
});

test('the card numbers each reference as the list does: its own label, or its place in a numbered list; not in an unnumbered one', () => {
  const nums = (p) => p.doc.documentElement.children.find((e) => e.className === 'm-cite').querySelectorAll('div').filter((d) => d.className === 'm-cite-ref' && d.getAttribute('data-num')).map((d) => d.getAttribute('data-num'));
  // labels in the text (a reading view made from a PDF)
  const p = page(`<p>Profiles.<sup id="s">1–3</sup></p><section><h2>References</h2><ol class="refs" style="list-style-type: none">
      <li>1. Alpha A. First. 2020.</li><li>2. Beta B. Second. 2021.</li><li>3. Gamma C. Third. 2022.</li></ol></section>`);
  withGlobals(p, () => { assert.equal(click(p, p.doc.getElementById('s')), true); assert.deepEqual(nums(p), ['1.', '2.', '3.']); });
  // no labels: the list's numbers (from the publisher's XML)
  const q = page(`<p>Profiles [<a id="c" href="#r2">2</a>].</p><section><h2>References</h2><ol class="refs">
      <li id="r1">Alpha A. First. 2020.</li><li id="r2">Beta B. Second. 2021.</li></ol></section>`);
  withGlobals(q, () => { assert.equal(click(q, q.doc.getElementById('c')), true); assert.deepEqual(nums(q), ['2.']); });
  // an author–year list shown without numbers: none
  const r = page(`<p>Profiles (<a id="c" href="#r2">Beta, 2021</a>).</p><section><h2>References</h2><ol class="refs" style="list-style-type: none">
      <li id="r1">Alpha A. First. 2020.</li><li id="r2">Beta B. Second. 2021.</li></ol></section>`);
  withGlobals(r, () => { assert.equal(click(r, r.doc.getElementById('c')), true); assert.deepEqual(nums(r), []); });
  // cited by author and year, though the list is numbered (a bioRxiv page): none
  const s = page(`<p>Profiles (<a id="c" href="#r2">Beta, 2021</a>).</p><section><h2>References</h2><ol class="refs">
      <li id="r1">Alpha A. First. 2020.</li><li id="r2">Beta B. Second. 2021.</li></ol></section>`);
  withGlobals(s, () => { assert.equal(click(s, s.doc.getElementById('c')), true); assert.deepEqual(nums(s), []); });
});
