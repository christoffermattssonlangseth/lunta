// The reading view's title page with the library's current details (apple/Shared/TitlePage.swift,
// titlePageJS: luntaTitlePage). The details shown change; the page's text never does, so every
// highlight and reading place (anchored by quote, prefix, suffix and a character offset into the
// page's text nodes) is where it was, and the page goes back to what was written when asked.
// Run: node --test scripts/reader-tests/titlepage.test.mjs

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
function literal(file, name) {
  const src = readFileSync(join(repo, file), 'utf8').replace(/\r\n/g, '\n');
  const m = src.match(new RegExp(`static let ${name} = #"""\\n([\\s\\S]*?)\\n([ \\t]*)"""#`));
  assert.ok(m, `${name} literal`);
  return m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n');
}
const script = literal('apple/Shared/TitlePage.swift', 'titlePageJS');
// (Swift fills in the CSS; the tests don't need it)
const annotationScript = literal('apple/Shared/Highlights.swift', 'annotationJS').split('CSS').join('');

// as core/src/convert/epub.rs title_page writes it
const TITLE = `<section class="titlepage" epub:type="titlepage"><h1 class="title">An old title</h1>`
  + `<p class="authors">A. Author, B. Author</p><p class="journal"><em>J Things</em> · 2024</p>`
  + `<p class="doi"><a href="https://doi.org/10.1/old">doi:10.1/old</a></p>`
  + `<div class="frontmatter"><p class="affiliations">Some University</p></div></section>`;
const BODY = `<section><h1 id="abstract">Abstract</h1><p id="p1">We measured many things in many mice and found that things grow.</p>`
  + `<p id="p2">A second paragraph, with the words a highlight is made of.</p></section>`;

function page(html = TITLE + BODY, extra = {}) {
  const doc = parse(html);
  const sent = [];
  const win = run(script, doc, extra.ann ? { webkit: { messageHandlers: { ann: { postMessage: (x) => sent.push(x) } } } } : {});
  // the page's text as the highlight and position scripts count it: every text node, in order
  const text = () => {
    let s = '';
    const walk = (n) => n.childNodes.forEach((c) => (c.nodeType === 3 ? (s += c.data) : walk(c)));
    walk(doc.body);
    return s;
  };
  // what a reader sees on a line: the written words not hidden, and the drawn ones (data-t)
  const shown = (el) => {
    let s = '';
    const walk = (n) => n.childNodes.forEach((c) => {
      if (c.nodeType === 3) s += c.data;
      else if (c.nodeType === 1 && !c.classList.contains('m-tp-was')) {
        if (c.classList.contains('m-tp')) s += c.getAttribute('data-t');
        walk(c);
      }
    });
    if (el) walk(el);
    return s.replace(/\s+/g, ' ').trim();
  };
  const tp = () => doc.querySelector('section.titlepage');
  const line = (cls) => tp().children.find((c) => c.classList.contains(cls)) ?? null;
  return { doc, win, sent, text, shown, tp, line, show: (d) => win.luntaTitlePage(typeof d === 'string' ? d : JSON.stringify(d)) };
}

const NOW = { title: 'The corrected title', authors: ['Ann Author', 'Ben Author', 'Cid Author'], journal: 'Journal of Things', date: '2024-03-12', doi: 'https://doi.org/10.1/NEW' };

test('the current details are shown on the title page', () => {
  const p = page();
  assert.equal(p.show(NOW), true);
  assert.equal(p.shown(p.line('title')), 'The corrected title');
  assert.equal(p.shown(p.line('authors')), 'Ann Author, Ben Author, Cid Author');
  assert.equal(p.shown(p.line('journal')), 'Journal of Things · 2024-03-12');
  assert.equal(p.shown(p.line('doi')), 'doi:10.1/NEW');
  assert.equal(p.line('doi').querySelector('a.m-tp').getAttribute('href'), 'https://doi.org/10.1/NEW');
  // the journal in italics, as written
  assert.equal(p.line('journal').querySelector('em.m-tp').getAttribute('data-t'), 'Journal of Things');
  // the affiliations are not the library's: left as written
  assert.equal(p.shown(p.doc.querySelector('p.affiliations')), 'Some University');
  // what Listen reads for each line
  assert.equal(p.line('title').getAttribute('data-lunta-say'), 'The corrected title');
  assert.equal(p.line('authors').getAttribute('data-lunta-say'), 'Ann Author, Ben Author, Cid Author');
});

test('the page text, and so every offset, is exactly what was written', () => {
  const p = page();
  const before = p.text();
  p.show(NOW);
  assert.equal(p.text(), before, 'no text added, none taken away, none moved');
  // the written words are still there, hidden
  const was = p.doc.querySelectorAll('span.m-tp-was');
  assert.equal(was.length, 4);
  assert.equal(was[0].textContent, 'An old title');
  // the drawn elements hold no text at all
  for (const e of p.doc.querySelectorAll('.m-tp')) assert.equal(e.childNodes.length, 0);
});

test('highlights are found and drawn where they were, in the title page and after it', () => {
  const doc = parse(TITLE + BODY);
  const win = run(annotationScript, doc, { getSelection: () => null, addEventListener: () => {} });
  const tw = run(script, doc, win);   // (a window like the annotation script's: its webkit too)
  const text = () => { let s = ''; const w = (n) => n.childNodes.forEach((c) => (c.nodeType === 3 ? (s += c.data) : w(c))); w(doc.body); return s; };
  const t = text();
  const at = (q) => t.indexOf(q);
  const list = [
    { id: 'body', quote: 'the words a highlight', prefix: t.slice(at('the words a highlight') - 40, at('the words a highlight')), suffix: ' is made of.', start: at('the words a highlight') },
    { id: 'title', quote: 'old title', prefix: 'An ', suffix: '', start: at('old title') },
  ];
  const draw = () => JSON.parse(win.luntaApplyAnnotations(JSON.stringify(list)));
  const placed = () => Object.fromEntries(['body', 'title'].map((id) => [id, doc.querySelectorAll('mark.m-hl').filter((m) => m.getAttribute('data-ann') === id).map((m) => m.textContent).join('')]));
  assert.deepEqual(draw(), []);
  const was = placed();
  tw.luntaTitlePage(JSON.stringify(NOW));
  assert.deepEqual(draw(), [], 'none missing');
  assert.deepEqual(placed(), was);
  assert.equal(text(), t);
  // the body's highlight is still in its paragraph; the title's is in the hidden written title
  assert.ok(doc.querySelector('mark.m-hl[data-ann="body"]').closest('p').id === 'p2');
  assert.ok(doc.querySelector('mark.m-hl[data-ann="title"]').closest('.m-tp-was'));
  // and back again, with the highlights drawn into the page as written
  tw.luntaTitlePage('');
  assert.deepEqual(draw(), []);
  assert.equal(text(), t);
  assert.equal(doc.querySelectorAll('.m-tp-was').length, 0);
});

test('details that match what is written change nothing', () => {
  const p = page();
  const html = p.doc.body.innerHTML;
  p.show({ title: ' An old  title ', authors: ['A. Author', 'B. Author'], journal: 'J Things', date: '2024', doi: 'doi:10.1/OLD' });
  assert.equal(p.doc.body.innerHTML, html, 'whitespace and the DOI\'s case and prefix aside, they are the same');
});

test('an empty field keeps what is written; only the changed lines are drawn', () => {
  const p = page();
  p.show({ title: '', authors: [], journal: '', date: '2025', doi: '' });
  assert.equal(p.line('title').getAttribute('data-lunta-tp'), null, 'title as written');
  assert.equal(p.line('authors').getAttribute('data-lunta-tp'), null, 'authors as written');
  assert.equal(p.line('doi').getAttribute('data-lunta-tp'), null, 'DOI as written');
  // a new date: the journal as written beside it
  assert.equal(p.shown(p.line('journal')), 'J Things · 2025');
  p.show({ title: '', authors: [], journal: 'New Journal', date: '', doi: '' });
  assert.equal(p.shown(p.line('journal')), 'New Journal · 2024');
});

test('a line the page does not have is added in its place, and taken away again', () => {
  const p = page(`<section class="titlepage" epub:type="titlepage"><h1 class="title">A title</h1></section>` + BODY);
  const before = p.text();
  p.show(NOW);
  const kids = p.tp().children.map((c) => c.className.split(' ')[0]);
  assert.deepEqual(kids, ['title', 'authors', 'journal', 'doi']);
  assert.equal(p.line('authors').getAttribute('data-lunta-tp'), 'added');
  assert.equal(p.text(), before);
  p.show('');
  assert.deepEqual(p.tp().children.map((c) => c.className), ['title']);
  assert.equal(p.doc.body.innerHTML.includes('m-tp'), false);
});

test('a date with no journal, and a journal line with no date', () => {
  const p = page(`<section class="titlepage"><h1 class="title">T</h1><p class="journal">2019</p></section>` + BODY);
  p.show({ title: '', authors: [], journal: '', date: '2020-01', doi: '' });
  assert.equal(p.shown(p.line('journal')), '2020-01');
  assert.equal(p.line('journal').querySelector('em'), null);
  p.show({ title: '', authors: [], journal: 'J', date: '', doi: '' });
  assert.equal(p.shown(p.line('journal')), 'J · 2019');
});

test('shown again with other details: one set drawn, the written words hidden once', () => {
  const p = page();
  const before = p.text();
  p.show(NOW);
  p.show({ ...NOW, title: 'Corrected again' });
  assert.equal(p.shown(p.line('title')), 'Corrected again');
  assert.equal(p.line('title').querySelectorAll('span.m-tp-was').length, 1);
  assert.equal(p.line('title').querySelectorAll('.m-tp').length, 1);
  assert.equal(p.text(), before);
  // the same details twice: nothing done the second time
  const html = p.doc.body.innerHTML;
  p.show({ ...NOW, title: 'Corrected again' });
  assert.equal(p.doc.body.innerHTML, html);
});

test('author names are tappable where the app answers, with the shown name', () => {
  const doc = parse(TITLE + BODY);
  const sent = [];
  const win = run(annotationScript, doc, {
    webkit: { messageHandlers: { ann: { postMessage: (x) => sent.push(x) } } },
    getSelection: () => ({ isCollapsed: true, rangeCount: 0 }),
    addEventListener: () => {},
  });
  run(script, doc, win).luntaTitlePage(JSON.stringify(NOW));
  const names = doc.querySelectorAll('span.lunta-author.m-tp');
  assert.deepEqual(names.map((n) => n.getAttribute('data-t')), ['Ann Author', 'Ben Author', 'Cid Author']);
  doc.dispatch({ type: 'click', target: names[1] });
  assert.ok(sent.includes('__au__:Ben Author'), JSON.stringify(sent));
});

test('no title page of the converters: the page is left as it is', () => {
  for (const html of [
    BODY,                                                                    // no title page
    `<p class="titlepage">A book's title page line</p>` + BODY,             // a book's lines (PDFAnalyzer)
    `<section class="titlepage"><p>Front matter</p><h1 class="title">X</h1></section>` + BODY,   // not the converters'
  ]) {
    const p = page(html);
    const before = p.doc.body.innerHTML;
    assert.equal(p.show(NOW), false);
    assert.equal(p.doc.body.innerHTML, before);
  }
});

test('bad input changes nothing', () => {
  const p = page();
  const before = p.doc.body.innerHTML;
  assert.equal(p.win.luntaTitlePage('{not json'), false);
  assert.equal(p.doc.body.innerHTML, before);
});
