// A cited paper's version (common.js "a cited paper's version", Lunta's core/src/docsource.rs):
// documents keep citing their own copy when the library's paper became another version, until the
// writer chooses; every writer keeps the store's fields it doesn't know; the choices travel with the
// document (the store's links) and reach Lunta with each request, Check Citations' included.
// Run: node --test apple/citations-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const C = require('../citations/common.js');
const D = require('../../extension/gdocs/docs-model.js');
const makeLuntaGDocs = require('../../extension/gdocs/flow.js');
const { FakeDocsAPI, P, link } = require('./fake-docs-api.js');
const Apps = require('./fake-docs.js');

const CITE = (ids) => C.makeLink(ids);

const PRE = { title: 'Iron rims in chronic lesions', authors: ['Ada Lee'], date: '2023', journal: 'bioRxiv', doi: '10.1101/2023.02.01.123456', work_type: 'posted-content' };
const PUB = { title: 'Iron rims in chronic multiple sclerosis lesions', authors: ['Ada Lee', 'Kim Ng'], date: '2024', journal: 'Nature', doi: '10.1038/s41586-024-00001-1' };
const itemOf = (id, m) => ({ id, title: m.title, authors: m.authors, families: m.authors.map(C.familyOf), year: m.date.slice(0, 4), journal: m.journal, doi: m.doi, meta: m });
const entryOf = (m) => `${C.familyOf(m.authors[0])} (${m.date.slice(0, 4)}). ${m.title}. *${m.journal}*.`;

/**
 * Lunta, as core/src/docsource.rs answers (tested there): paper "a" was a preprint and is now the
 * published version (`switched`); the document's snapshot decides what is formatted.
 */
function fakeLunta(opts) {
  opts = opts || {};
  const calls = [];
  const lib = { a: opts.switched ? PUB : PRE };
  const answer = (id, snap, decision) => {
    const cur = lib[id];
    if (!cur) return { id, missing: true, entry: '' };
    const preprintCited = snap && snap.doi === PRE.doi && cur.doi !== PRE.doi;
    if (preprintCited && decision !== 'update') {
      const kept = decision === 'keep';
      return Object.assign(itemOf(id, snap), { entry: entryOf(snap), fromDocument: true,
        source: { state: kept ? 'from_document' : 'version_changed', how: kept ? 'kept' : 'switched', changed: ['title', 'authors', 'year', 'journal', 'doi'],
          switchedAt: 1700000000000, evidenceVersion: 'unknown', current: itemOf(id, cur), candidates: [itemOf(id, cur)] } });
    }
    const e = Object.assign(itemOf(id, cur), { entry: entryOf(cur) });
    if (opts.switched && snap && snap.doi === cur.doi) e.source = { state: 'resolved', how: 'switched', changed: [], switchedAt: 1700000000000, evidenceVersion: 'unknown', candidates: [] };
    return e;
  };
  return {
    calls, lib,
    bibliography: async (body) => {
      calls.push(['bibliography', body]);
      return { entries: body.ids.map((id) => answer(id, (body.papers || {})[id], (body.decisions || {})[id])) };
    },
    render: async (body) => { throw new Error('not used'); }
  };
}
function flow(api, lunta) {
  return makeLuntaGDocs({ cite: C, model: D, docs: api, lunta, sleep: async () => {} });
}
/** The document's store replaced (as another writer leaves it). */
function putStore(api, names) {
  const t = api.tab(), like = t.named.find((n) => n.name.startsWith('lunta:'));
  t.named = t.named.filter((n) => !n.name.startsWith('lunta:'));
  names.forEach((name, i) => t.named.push({ id: 'nrx' + i, name, range: Object.assign({}, like.range) }));
}
function memory() { const m = {}; return { getItem: (k) => (k in m ? m[k] : null), setItem: (k, v) => { m[k] = String(v); }, removeItem: (k) => { delete m[k]; } }; }

// ---- a page, as small as sourcesReview needs ----
function makeDoc() {
  function el(tag) {
    const e = { tag, className: '', textContent: '', children: [], onclick: null, type: '',
      appendChild(c) { e.children.push(c); return c; },
      set innerHTML(v) { if (v === '') e.children = []; }, get innerHTML() { return ''; } };
    return e;
  }
  return { createElement: el };
}
function all(e, out = []) { out.push(e); e.children.forEach((c) => all(c, out)); return out; }
const buttons = (root) => all(root).filter((e) => e.tag === 'button');

test('a document keeps the preprint it cites after the library switched it; the writer chooses', async () => {
  const api = new FakeDocsAPI({ paragraphs: [P('Rims ', link('(…)', CITE(['a'])), '.')] });
  const lunta = fakeLunta();
  const g = flow(api, lunta);
  let r = await g.update('doc', { style: 'apa' });
  assert.equal(api.text().includes('(Lee, 2023)'), true);
  assert.deepEqual(r.sources, []);
  // the library switches "a" to its published version
  lunta.lib.a = PUB;
  r = await g.update('doc');
  assert.equal(api.text().includes('(Lee, 2023)'), true, 'still the preprint, as cited');
  assert.equal(r.sources.length, 1);
  const s = r.sources[0];
  assert.deepEqual([s.id, s.state, s.choose, s.cited.doi, s.current.meta.doi], ['a', 'version_changed', true, PRE.doi, PUB.doi]);
  assert.match(r.summary, /1 cited paper may have changed version: it is cited as before until you choose\./);
  let st = await g.decodeStore(api.storeNames());
  assert.equal(st.papers.a.m.doi, PRE.doi, 'the document’s snapshot stays the preprint');
  assert.equal(st.links, undefined);

  // Keep Cited Preprint: remembered in the document, sent with every request after
  r = await g.update('doc', { decide: { a: 'keep' } });
  st = await g.decodeStore(api.storeNames());
  assert.equal(st.links.a.decision, 'keep');
  assert.deepEqual(lunta.calls.at(-1)[1].decisions, { a: 'keep' });
  assert.deepEqual([r.sources[0].state, r.sources[0].kept, r.sources[0].choose], ['from_document', true, false]);
  r = await g.update('doc');
  assert.deepEqual(lunta.calls.at(-1)[1].decisions, { a: 'keep' });
  // Cite Published Version: sent once, the link gone, the snapshot the published paper, nothing to show
  r = await g.update('doc', { decide: { a: 'update' } });
  assert.deepEqual(lunta.calls.at(-1)[1].decisions, { a: 'update' });
  assert.equal(api.text().includes('(Lee & Ng, 2024)'), true, api.text());
  st = await g.decodeStore(api.storeNames());
  assert.equal(st.links, undefined);
  assert.equal(st.papers.a.m.doi, PUB.doi);
  assert.ok(st.papers.a.c > 0, 'confirmed by the writer');
  r = await g.update('doc');
  assert.equal(lunta.calls.at(-1)[1].decisions, undefined);
  assert.deepEqual(r.sources, [], 'confirmed after the switch: no notice');
});

test('a document an older add-in already rewrote after the switch: a soft notice until Looks Right', async () => {
  const api = new FakeDocsAPI({ paragraphs: [P('Rims ', link('(…)', CITE(['a'])), '.')] });
  const lunta = fakeLunta({ switched: true });
  const g = flow(api, lunta);
  await g.update('doc', { style: 'apa' });
  // as an older add-in wrote it: the published details, no confirmation
  let st = await g.decodeStore(api.storeNames());
  delete st.papers.a.c;
  const names = await g.encodeStore(st);
  putStore(api, names);
  let r = await g.update('doc');
  assert.deepEqual([r.sources.length, r.sources[0].soft, r.sources[0].choose], [1, true, false]);
  assert.match(r.summary, /may have changed version earlier/);
  r = await g.update('doc', { decide: { a: 'ok' } });
  assert.deepEqual(r.sources, []);
  r = await g.update('doc');
  assert.deepEqual(r.sources, [], 'remembered in the document');
});

test('every writer keeps the store’s fields it doesn’t know (a later Lunta’s)', async () => {
  // common.js: a record's fields and the store's
  const rec = C.record({ id: 'a', title: 'T', authors: ['Ada Lee'], year: '2020', meta: { title: 'T' }, entry: 'E' }, 'apa', { m: {}, e: {}, zz: { later: 1 }, c: 5 });
  assert.deepEqual([rec.zz, rec.c, rec.e.apa], [{ later: 1 }, 5, 'E']);
  assert.deepEqual(C.carryStore({ v: 1, papers: {} }, { v: 0, future: [1], limits: { references: 3 } }), { v: 1, papers: {}, future: [1], limits: { references: 3 } });

  // the extension
  const api = new FakeDocsAPI({ paragraphs: [P('Rims ', link('(…)', CITE(['a'])), '.')] });
  const g = flow(api, fakeLunta());
  await g.update('doc', { style: 'apa' });
  let st = await g.decodeStore(api.storeNames());
  st.future = { kept: true };
  st.papers.a.zz = 'later';
  putStore(api, await g.encodeStore(st));
  await g.update('doc', { style: 'harvard' });
  await g.setLimits('doc', { references: 10 });
  st = await g.decodeStore(api.storeNames());
  assert.deepEqual([st.style, st.future, st.papers.a.zz, st.limits.references], ['harvard', { kept: true }, 'later', 10]);

  // the Apps Script, on the same document
  const t = new Apps.Text('(A)');
  t.setLinkUrl(0, 2, CITE(['a']));
  const doc = Apps.makeDocument({ body: Apps.Body(Apps.P('x ', t)) });
  api.storeNames().forEach((n) => doc.addNamedRange(n, doc.newRange().build()));
  const gs = Apps.load(doc);
  const state = gs.call('getState');
  assert.deepEqual(state.links, {});
  const papers = { a: Object.assign({}, state.papers.a, { e: { apa: 'Lee (2023).' } }) };
  gs.call('applyPlan', { keys: ['a'], texts: ['(Lee, 2023)'], superscripts: [false], bibliography: null, style: 'apa', papers, links: { a: { decision: 'keep', at: 1 } } });
  st = await g.decodeStore(doc.named.map((n) => n.getName()));
  assert.deepEqual([st.style, st.future, st.papers.a.zz, st.limits.references, st.links.a.decision], ['apa', { kept: true }, 'later', 10, 'keep']);
  // an older sidebar (no links in its plan): the document's kept
  gs.call('applyPlan', { keys: ['a'], texts: ['(Lee, 2023)'], superscripts: [false], bibliography: null, style: 'harvard', papers });
  st = await g.decodeStore(doc.named.map((n) => n.getName()));
  assert.deepEqual([st.style, st.links.a.decision, st.future], ['harvard', 'keep', { kept: true }]);
  assert.deepEqual(gs.call('getState').links.a.decision, 'keep');
});

test('decisions: lasting ones in the links, "update" once, "ok" only confirms', () => {
  const links = C.applyDecisions({ b: { decision: 'keep', at: 1 } }, { a: 'keep', c: 'use:x9', b: 'update' });
  assert.deepEqual(Object.keys(links).sort(), ['a', 'c']);
  assert.equal(links.c.decision, 'use:x9');
  assert.deepEqual(C.applyDecisions(links, { a: 'ok', c: 'nonsense' }), {});
  assert.deepEqual(C.decisionsFor(links, ['a', 'b', 'c']), { a: 'keep', c: 'use:x9' });
  assert.deepEqual(C.decisionsFor({}, ['a'], { a: 'update' }), { a: 'update' });
  assert.equal(C.decisionsFor({}, ['a'], { a: 'ok' }), null);
  assert.deepEqual(C.confirmedIn({ a: 'update', b: 'keep', c: 'ok' }), ['a', 'c']);
});

test('format: the sources to show, from Lunta’s answer; the snapshot kept; numbering not merged', () => {
  const store = { a: { m: PRE, f: ['Lee'], y: '2023', t: PRE.title, e: {} } };
  const entries = [
    Object.assign(itemOf('a', PRE), { entry: entryOf(PRE), fromDocument: true, source: { state: 'version_changed', how: 'switched', changed: ['doi'], current: itemOf('a', PUB), candidates: [] } }),
    Object.assign(itemOf('b', PUB), { entry: 'B.', source: { state: 'ambiguous', how: 'title', candidates: [itemOf('p1', PUB), itemOf('p2', PUB)] }, fromDocument: true })
  ];
  const f = C.format('vancouver', [['a'], ['b']], entries, store);
  assert.deepEqual(f.texts, ['[1]', '[2]']);
  assert.deepEqual(f.sources.map((s) => [s.id, s.state, s.choose]), [['a', 'version_changed', true], ['b', 'ambiguous', true]]);
  assert.equal(f.store.a.m.doi, PRE.doi);
  assert.equal(f.store.a.c, undefined, 'not confirmed: another version');
  // a journal style: from the items
  const j = C.formatJournal({ citations: [{ text: '1' }], bibliography: [{ id: 'a', text: 'x' }], items: [entries[0]], missing: [] }, [['a']], store);
  assert.deepEqual(j.sources.map((s) => s.state), ['version_changed']);
});

test('the review: what is cited, what the library has, what differs, and the choices', () => {
  const doc = makeDoc(), box = doc.createElement('div'), chosen = [];
  const f = C.format('apa', [['a'], ['b']], [
    Object.assign(itemOf('a', PRE), { entry: entryOf(PRE), fromDocument: true, source: { state: 'version_changed', how: 'switched', changed: ['title', 'doi'], current: itemOf('a', PUB), candidates: [] } }),
    Object.assign(itemOf('b', PUB), { entry: 'B.', fromDocument: true, source: { state: 'ambiguous', how: 'title', candidates: [itemOf('p1', PUB), itemOf('p2', PUB)] } })
  ], {});
  C.sourcesReview(doc, box, f.sources, (id, d) => chosen.push([id, d]), 'One line.');
  const words = all(box).map((e) => e.textContent).join(' | ');
  assert.match(words, /One line\./);
  assert.match(words, /Version may have changed/);
  assert.match(words, /This document cites: Iron rims in chronic lesions · Lee · 2023 · bioRxiv · DOI 10\.1101/);
  assert.match(words, /Your library has: Iron rims in chronic multiple sclerosis lesions/);
  assert.match(words, /Different: title, DOI/);
  assert.match(words, /Which paper\?/);
  const b = buttons(box);
  assert.deepEqual(b.map((x) => x.textContent), ['Keep Cited Preprint', 'Cite Published Version', 'Cite This One', 'Cite This One', 'Keep as Cited']);
  b.forEach((x) => x.onclick());
  assert.deepEqual(chosen, [['a', 'keep'], ['a', 'update'], ['b', 'use:p1'], ['b', 'use:p2'], ['b', 'keep']]);
});

test('the one-line explanation shows once on a computer', () => {
  C.useStorage(memory());
  assert.equal(C.versionNoteOnce(), C.VERSION_NOTE);
  assert.equal(C.versionNoteOnce(), '');
  C.useStorage(null);
});

test('Check Citations sends the writer’s choices; a version change and an unsure paper get their own marks', () => {
  const body = C.claimBody({ text: 'Rims (A).', start: 5, end: 8, ids: ['a', 'b'] }, { a: { m: PRE } }, true, { a: { decision: 'keep' } });
  assert.deepEqual([body.decisions, body.papers.a.doi], [{ a: 'keep' }, PRE.doi]);
  assert.equal(C.claimBody({ text: 'x', start: 0, end: 1, ids: ['a'] }, {}, true).decisions, undefined);
  const v = C.claimVerdict({ verdict: 'versionChanged', verdictLabel: 'Version may have changed' });
  const u = C.claimVerdict({ verdict: 'unresolved' });
  assert.deepEqual([v.cls, v.name, u.cls, u.name], ['maybe', 'Version may have changed', 'none', 'Which paper? Not checked']);
  const counts = C.claimCounts([{ site: { ids: ['a', 'b'] }, answer: { claim: 'c', results: [{ verdict: 'versionChanged' }, { verdict: 'supported', byModel: true }] } }], {});
  assert.match(C.claimSummary(counts), /1 supported, 1 version may have changed/);
});
