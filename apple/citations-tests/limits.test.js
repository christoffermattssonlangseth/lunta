// Reference and length limits (common.js cleanLimits, countText, measure, limitsReport, limitsForm) and
// the Google Docs extension keeping them in the document's store (flow.js setLimits, docs-model.js
// textParagraphs). The Word panel's: word.test.js. Run: node --test apple/citations-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const C = require('../citations/common.js');
const D = require('../../extension/gdocs/docs-model.js');
const makeLuntaGDocs = require('../../extension/gdocs/flow.js');
const { FakeDocsAPI, P, PS, link } = require('./fake-docs-api.js');
const Apps = require('./fake-docs.js');

const CITE = (ids) => C.makeLink(ids);
const BIB = 'https://margins.local/bib';
const LIB = {
  a: { title: 'Alpha cells', authors: ['Ada Lee'], year: '2020', journal: 'Cell' },
  b: { title: 'Beta waves', authors: ['Per Wu'], year: '2021', journal: 'Neuron' }
};
function lunta() {
  return {
    bibliography: async (body) => ({ entries: body.ids.map((id) => {
      const p = LIB[id];
      return { id, title: p.title, authors: p.authors, families: p.authors.map(C.familyOf), year: p.year, journal: p.journal,
        meta: { title: p.title, authors: p.authors, date: p.year }, entry: `${C.familyOf(p.authors[0])} (${p.year}). ${p.title}.` };
    }) })
  };
}
const flow = (api) => makeLuntaGDocs({ cite: C, model: D, docs: api, lunta: lunta(), sleep: async () => {} });

test('limits cleaned: numbers as written ("4,000"), nothing set is no limits', () => {
  assert.deepEqual(C.cleanLimits({ references: '30', length: '4,000' }), { references: 30, length: 4000, unit: 'characters', spaces: true, excludeBibliography: true });
  assert.deepEqual(C.cleanLimits({ length: '4 000', unit: 'words', spaces: false, excludeBibliography: false }),
    { references: null, length: 4000, unit: 'words', spaces: false, excludeBibliography: false });
  assert.equal(C.cleanLimits({ references: '', length: '0' }), null);
  assert.equal(C.cleanLimits({ references: 'many' }), null);
  assert.equal(C.cleanLimits(null), null);
  assert.equal(C.cleanLimits({ references: 5, unit: 'pages' }).unit, 'characters');
});

test('only whole limits are accepted, and one bad value leaves the other limit alone', () => {
  for (const length of ['1.5', '4k', '2,5', '4,,000', '-5', '1e3', 1.234, Infinity, [], '100000001']) {
    assert.equal(C.cleanLimits({ length }), null);
    assert.equal(C.cleanLimits({ references: '30', length }).length, null);
  }
  assert.equal(C.cleanLimits({ length: ' 1\u202f234\u202f567 ' }).length, 1234567);
  assert.equal(C.cleanLimits({ length: '4.000' }).length, 4000);
});

test('manual breaks separate words, including in the reference list, without adding characters', () => {
  const m = C.measure([['a', 'b', 'a'], ['b'], [], ['a']], ['One\vtwo three', 'Lee\rWu'], ['Lee\rWu']);
  assert.equal(m.references, 2);
  assert.equal(C.limitsReport({ length: 12 }, m).text, '12/12 characters');
  assert.equal(C.limitsReport({ length: 3, unit: 'words' }, m).over, false);
  assert.equal(C.limitsReport({ length: 3, unit: 'words', excludeBibliography: false }, m).text, '5/3 words');
  assert.equal(C.limitsReport({ length: 20, excludeBibliography: false }, m).text, '17/20 characters');
});

test('counting: characters with and without spaces, words; zero-width characters and paragraph marks don’t count', () => {
  assert.deepEqual(C.countText('Two words.'), { characters: 10, noSpaces: 9, words: 2 });
  assert.deepEqual(C.countText('a\u200B b\n'), { characters: 3, noSpaces: 2, words: 2 });
  // a pair (an emoji) is one character; a dash alone isn't a word
  assert.deepEqual(C.countText('ok \uD83D\uDE00 - fine'), { characters: 11, noSpaces: 8, words: 3 });
  assert.deepEqual(C.countText('Ödegaard – 2020'), { characters: 15, noSpaces: 13, words: 3 });
  assert.deepEqual(C.countParagraphs(['One two', 'three']), { characters: 12, noSpaces: 11, words: 3 });
});

test('the line: "32/30 references · 4,218/4,000 characters", over the limit marked', () => {
  const refs = Array.from({ length: 32 }, (_, i) => 'p' + i);
  const m = C.measure([refs.slice(0, 20), refs.slice(10), ['p0']], ['x'.repeat(4000), 'y'.repeat(218)], []);
  assert.equal(m.references, 32, 'distinct papers');
  const r = C.limitsReport({ references: 30, length: 4000 }, m);
  assert.equal(r.text, '32/30 references · 4,218/4,000 characters');
  assert.equal(r.over, true);
  assert.deepEqual(r.parts.map((p) => p.over), [true, true]);
  // the reference list left out, or counted
  const withBib = C.measure([['a']], ['Body text here.', 'Lee (2020). Alpha.'], ['Lee (2020). Alpha.']);
  assert.equal(C.limitsReport({ length: 20 }, withBib).text, '15/20 characters');
  assert.equal(C.limitsReport({ length: 20, excludeBibliography: false }, withBib).text, '33/20 characters');
  assert.equal(C.limitsReport({ length: 20, spaces: false }, withBib).text, '13/20 characters');
  assert.equal(C.limitsReport({ length: 5, unit: 'words' }, withBib).text, '3/5 words');
  assert.equal(C.limitsReport({ references: 1 }, withBib).text, '1/1 references');
  assert.equal(C.limitsReport({ references: 1 }, withBib).over, false);
  assert.equal(C.limitsReport(null, withBib), null);
  assert.equal(C.limitsHow({ length: 3, spaces: false }), 'Characters without spaces, the reference list left out');
  assert.equal(C.limitsHow({ references: 3 }), '');
});

// enough of a page for the form
function page() {
  const make = (tag) => {
    const e = { tagName: tag.toUpperCase(), children: [], className: '', textContent: '', value: '', checked: false, hidden: false, attrs: {},
      setAttribute(k, v) { e.attrs[k] = v; if (k === 'type') e.type = v; }, appendChild(c) { e.children.push(c); return c; },
      addEventListener(t, fn) { e['on' + t] = fn; }, focus() {} };
    Object.defineProperty(e, 'innerHTML', { set() { e.children = []; }, get() { return ''; } });
    return e;
  };
  return { createElement: make };
}
function find(el, cls) {
  if ((' ' + el.className + ' ').includes(' ' + cls + ' ')) return el;
  for (const c of el.children) { const f = find(c, cls); if (f) return f; }
  return null;
}

test('the form: Save gives the limits, Remove Limits null; Count spaces only for characters', () => {
  const doc = page(), saved = [];
  const form = C.limitsForm(doc, { references: 30, length: 4000 }, (l) => saved.push(l), () => saved.push('cancel'));
  assert.equal(find(form, 'lrefs').value, 30);
  find(form, 'llen').value = '2.5';
  find(form, 'lsave').onclick();
  assert.equal(find(form, 'err').hidden, false);
  assert.deepEqual(saved, [], 'malformed input does not save or remove limits');
  find(form, 'llen').value = '250';
  find(form, 'lunit').value = 'words';
  find(form, 'lunit').onchange();
  const spacesLabel = form.children.find((row) => row.children.some((c) => c.className === 'ocheck' && find(c, 'lspaces'))).children[0];
  assert.equal(spacesLabel.hidden, true);
  find(form, 'lbib').checked = false;
  find(form, 'lsave').onclick();
  find(form, 'lclear').onclick();
  find(form, 'lcancel').onclick();
  assert.deepEqual(saved, [{ references: 30, length: 250, unit: 'words', spaces: true, excludeBibliography: false }, null, 'cancel']);
});

test('showLimits: one span per part, the over ones with the class "over"; hidden without limits', () => {
  const doc = page(), el = doc.createElement('p');
  const counts = doc.createElement('span'), how = doc.createElement('span');
  el.querySelector = (s) => s === '.counts' ? counts : how;
  C.showLimits(doc, el, { references: 2, length: 10 }, C.measure([['a', 'b', 'c']], ['short'], []));
  assert.equal(el.hidden, false);
  assert.deepEqual(counts.children.filter((c) => c.tagName === 'SPAN').map((c) => [c.textContent, c.className]),
    [['3/2 references', 'over'], [' · ', ''], ['5/10 characters', '']]);
  assert.equal(how.textContent, 'With spaces · Reference list excluded');
  C.showLimits(doc, el, { length: 5, unit: 'words', excludeBibliography: false }, C.measure([], ['short'], []));
  assert.equal(how.textContent, 'Reference list included');
  C.showLimits(doc, el, { references: 3 }, { references: 1 });
  assert.equal(how.textContent, '');
  C.showLimits(doc, el, null, null);
  assert.equal(el.hidden, true);
  assert.equal(counts.children.length, 0);
});

test('Google Docs: the text counted is every tab’s body, tables included, the bibliography’s paragraphs apart', () => {
  const doc = { tabs: [
    { tabProperties: { tabId: 't.1' }, documentTab: { body: { content: [
      { startIndex: 1, endIndex: 12, paragraph: { elements: [{ startIndex: 1, endIndex: 12, textRun: { content: 'Hello world\n' } }] } },
      { startIndex: 12, endIndex: 30, table: { tableRows: [{ tableCells: [{ content: [
        { startIndex: 14, endIndex: 20, paragraph: { elements: [{ startIndex: 14, endIndex: 20, textRun: { content: 'cell!\n' } }] } }] }] }] } }
    ] } } },
    { tabProperties: { tabId: 't.2' }, documentTab: { body: { content: [
      { startIndex: 1, endIndex: 20, paragraph: { elements: [{ startIndex: 1, endIndex: 20, textRun: { content: 'Lee (2020). Alpha.\n', textStyle: { link: { url: BIB } } } }] } }
    ] } } }
  ] };
  assert.deepEqual(D.textParagraphs(doc), { paragraphs: ['Hello world', 'cell!', 'Lee (2020). Alpha.'], bibliography: ['Lee (2020). Alpha.'] });
});

test('Google Docs: limits saved in the store, kept by Update All, read by state; removed again', async () => {
  const api = new FakeDocsAPI({ paragraphs: [
    P('One ', link('(…)', CITE(['b'])), '.'),
    P('Two ', link('(…)', CITE(['a', 'b'])), '.'),
    PS({ namedStyleType: 'HEADING_1' }, 'References'),
    P(link('References will appear here.', BIB))
  ] });
  const g = flow(api);
  const first = await g.update('doc', { style: 'vancouver' });
  assert.equal(first.limits, null, 'none yet');
  // as the panel asks (the stand-in has one document, whatever the id)
  const r = await g.op({ op: 'setLimits', docId: 'd'.repeat(25), limits: { references: '1', length: '20' } });
  assert.deepEqual(r.limits, { references: 1, length: 20, unit: 'characters', spaces: true, excludeBibliography: true });
  // "One [1].", "Two [1,2].", "References" without the bibliography
  assert.deepEqual(r.usage.references, 2);
  assert.equal(C.limitsReport(r.limits, r.usage).text, '2/1 references · 28/20 characters');
  const store = await g.decodeStore(api.storeNames());
  assert.deepEqual(store.limits, r.limits);
  assert.equal(store.style, 'vancouver', 'the rest of the store kept');
  assert.ok(store.papers.a && store.papers.b);
  // Update All in another style keeps them, and answers what they count now
  const u = await g.update('doc', { style: 'apa' });
  assert.deepEqual(u.limits, r.limits);
  assert.equal(C.limitsReport(u.limits, u.usage).parts[0].text, '2/1 references');
  assert.deepEqual((await g.decodeStore(api.storeNames())).limits, r.limits);
  const st = await g.state('doc');
  assert.deepEqual(u.usage, st.usage, 'the rendered citations and list match a fresh count');
  assert.deepEqual(st.limits, r.limits);
  assert.deepEqual((await g.op({ op: 'limits', docId: 'd'.repeat(25) })).limits, r.limits);
  assert.equal(st.usage.references, 2);
  // the same limits again: nothing written
  const writes = api.calls.batchUpdate;
  await g.setLimits('doc', r.limits);
  assert.equal(api.calls.batchUpdate, writes);
  // removed
  const off = await g.setLimits('doc', null);
  assert.equal(off.limits, null);
  assert.equal((await g.decodeStore(api.storeNames())).limits, undefined);
  assert.equal((await g.state('doc')).limits, null);
});

test('Google Docs counts the inserted text and bibliography without another document read', async () => {
  const api = new FakeDocsAPI({ tabs: [
    { tabId: 't.1', paragraphs: [P('See ', link('(', CITE(['a'])), link('a)', CITE(['a']), { bold: true }), '.'),
      P('References'), P('Appendix')] },
    { tabId: 't.2', paragraphs: [P('See ', link('again', CITE(['a'])), { footnote: [P('Note ', link('x', CITE(['b'])))] })] }
  ] });
  const g = flow(api);
  await g.setLimits('doc', { references: 2, length: 100, excludeBibliography: false });
  const before = api.calls.get;
  const r = await g.update('doc', { style: 'vancouver' });
  assert.equal(api.calls.get - before, 1);
  assert.equal(r.usage.references, 2, 'the footnote cites a second paper');
  assert.deepEqual(r.usage.text, C.countParagraphs(['See [1].', 'References', 'Appendix', 'See [1]']));
  for (const [at, ids] of [[api.indexOf('.'), ['a', 'b']], [null, null]]) {
    const tok = D.newToken();
    api.paste(at ?? api.indexOf('References') + 10, D.placeholderHTML(tok, ids));
    const gets = api.calls.get;
    const inserted = await g.finishInsert('doc', tok);
    assert.equal(api.calls.get - gets, 2, 'locate the paste, then update');
    assert.deepEqual(inserted.usage, (await g.limitsNow('doc')).usage);
    assert.equal(inserted.usage.references, 2);
    if (!ids) assert.ok(inserted.usage.bibliography.characters > 0);
  }
});

test('Google Docs: limits in a document without citations yet; an empty one says to write first', async () => {
  const api = new FakeDocsAPI({ paragraphs: [P('A grant about cells.')] });
  const g = flow(api);
  const r = await g.setLimits('doc', { length: '1000', unit: 'words' });
  assert.equal(C.limitsReport(r.limits, r.usage).text, '4/1,000 words');
  const st = await g.state('doc');
  assert.equal(st.style, '', 'no style saved by the limits');
  assert.equal(st.limits.length, 1000);
  const empty = flow(new FakeDocsAPI({ paragraphs: [P('')] }));
  await assert.rejects(empty.setLimits('doc', { references: 3 }), /Write something in the document first/);
});

test('the Apps Script keeps the limits the extension saved when it writes the store', async () => {
  const api = new FakeDocsAPI({ paragraphs: [P('x ', link('(…)', CITE(['a'])))] });
  const g = flow(api);
  await g.update('doc', { style: 'apa' });
  await g.setLimits('doc', { references: 40 });
  const t = new Apps.Text('(A)');
  t.setLinkUrl(0, 2, CITE(['b']));
  const doc = Apps.makeDocument({ body: Apps.Body(Apps.P('x ', t)) });
  api.storeNames().forEach((n) => doc.addNamedRange(n, doc.newRange().build()));
  const gs = Apps.load(doc);
  const papers = { b: { m: { title: 'Beta waves', authors: ['Per Wu'] }, f: ['Wu'], y: '2021', t: 'Beta waves', e: { harvard: 'Wu (2021) Beta.' } } };
  gs.call('applyPlan', { keys: ['b'], texts: ['(Wu, 2021)'], superscripts: [false], bibliography: null, style: 'harvard', papers });
  const store = await g.decodeStore(doc.named.map((n) => n.getName()));
  assert.equal(store.style, 'harvard');
  assert.equal(store.limits.references, 40);
});
