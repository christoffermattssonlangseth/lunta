// Saving several results at once from PubMed and Google Scholar search pages (extension/content.js,
// luntaResults): the results read from saved pages (results-pages/, parsed with the reader tests'
// small DOM), and the saving: papers in the library skipped, what happened said in a line.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const R = require(path.join(__dirname, '..', '..', 'extension', 'content.js'));
const page = async (name) => {
  const { parse } = await import(path.join(__dirname, '..', '..', 'scripts', 'reader-tests', 'mini-dom.mjs'));
  return parse(fs.readFileSync(path.join(__dirname, 'results-pages', name), 'utf8'));
};
const PUBMED = { hostname: 'pubmed.ncbi.nlm.nih.gov', pathname: '/' };

test('which pages: PubMed searches and Scholar results, not an article’s Similar Articles', async () => {
  const search = await page('pubmed-search.html'), article = await page('pubmed-article.html'), scholar = await page('scholar-search.html');
  assert.equal(R.pageKind(PUBMED, search), 'pubmed');
  assert.equal(R.pageKind({ hostname: 'pubmed.ncbi.nlm.nih.gov', pathname: '/39000001/' }, article), '');
  assert.equal(R.pageKind(PUBMED, article), '', 'no search results on it');
  assert.equal(R.pageKind({ hostname: 'scholar.google.com', pathname: '/scholar' }, scholar), 'scholar');
  assert.equal(R.pageKind({ hostname: 'scholar.google.co.uk', pathname: '/scholar' }, scholar), 'scholar');
  assert.equal(R.pageKind({ hostname: 'scholar.google.com', pathname: '/citations' }, scholar), '');
  assert.equal(R.pageKind({ hostname: 'example.org', pathname: '/' }, search), '');
});

test('PubMed: each result’s PMID, title, authors, journal, date and DOI; PubMed’s own checkboxes', async () => {
  const items = R.pubmed(await page('pubmed-search.html'), 'https://pubmed.ncbi.nlm.nih.gov/?term=spatial+transcriptomics');
  assert.equal(items.length, 3);
  assert.deepEqual(items[0].meta, {
    pmid: '39000001', doi: '10.1000/nn.2024.001', title: 'Mapping spatial transcriptomics across the mouse brain',
    authors: ['Lee A', 'Wu P', 'Ng K', 'Smith E'], journal: 'Nat Neurosci', date: '2024-03-05', url: 'https://pubmed.ncbi.nlm.nih.gov/39000001/'
  });
  assert.equal(items[0].key, 'pmid:39000001');
  assert.equal(items[0].checkbox.getAttribute('value'), '39000001');
  // a journal name with spaces, a year only, no DOI
  assert.deepEqual([items[1].meta.journal, items[1].meta.date, items[1].meta.doi, items[1].meta.authors], ['Proc Natl Acad Sci U S A', '2023', '', ['Ek B']]);
  // no checkbox of PubMed's (Lunta adds one), the PMID from the line, no authors
  assert.equal(items[2].checkbox, null);
  assert.equal(items[2].meta.pmid, '39000003');
  assert.equal(items[2].meta.title, 'Cells & tissues: a study [in Swedish]');
  assert.deepEqual(items[2].meta.authors, []);
  assert.equal(items[2].meta.date, '2022-11-01');
});

test('PubMed’s citation line and author list', () => {
  assert.deepEqual(R.pubmedCitation('J Neurosci. 2019 Jan;39(1):1-10. doi: 10.1523/JNEUROSCI.0001-18.2018. Epub 2018 Nov 2.'),
    { journal: 'J Neurosci', date: '2019-01', doi: '10.1523/JNEUROSCI.0001-18.2018' });
  assert.deepEqual(R.pubmedCitation(''), { journal: '', date: '', doi: '' });
  assert.deepEqual(R.pubmedAuthors('Smith J, Doe A, et al.'), ['Smith J', 'Doe A']);
});

test('Google Scholar: titles without [PDF] or [CITATION], authors and venue as far as Scholar shows them, a DOI in the link', async () => {
  const items = R.scholar(await page('scholar-search.html'), 'https://scholar.google.com/scholar?q=spatial');
  assert.equal(items.length, 4);
  assert.deepEqual(items[0].meta, {
    doi: '10.1101/2023.01.01.000001', title: 'Spatial transcriptomics of the developing cortex', authors: ['AB Lee', 'P Wu', 'K Ng'],
    journal: 'bioRxiv', date: '2023', url: 'https://www.biorxiv.org/content/10.1101/2023.01.01.000001v1'
  });
  assert.equal(items[0].key, 'gs:AbC123xyz');
  assert.equal(items[0].checkbox, null, 'Lunta adds its own');
  // cut off by Scholar ("…"): the cut parts left out, not saved half
  assert.deepEqual([items[1].meta.doi, items[1].meta.authors, items[1].meta.journal, items[1].meta.date],
    ['10.1002/jcp.30001', ['E Smith', 'B Ek', 'C Doe'], '', '2021']);
  // a citation only: no link
  assert.deepEqual([items[2].meta.title, items[2].meta.url, items[2].meta.date, items[2].meta.journal], ['Notes on tissue mapping', '', '2019', '']);
  assert.deepEqual([items[3].meta.doi, items[3].meta.journal], ['', 'Nature']);
});

test('DOI links: distinct across hosts, case, escapes, query strings and duplicate PDF links', async () => {
  const { parse } = await import(path.join(__dirname, '..', '..', 'scripts', 'reader-tests', 'mini-dom.mjs'));
  const doc = parse(`<a href="https://doi.org/10.1000/a?ref=1">DOI</a>
    <a href="/doi/full/10.1000/A">A title about cells</a>
    <a href="https://dx.doi.org/10.1000%2Fb#section">Crossref</a>
    <a href="/articles/10.1000/c/pdf">PDF</a>
    <a href="javascript:alert('10.1000/x')">Other</a>
    <a href="/other">10.9999/nope</a>`);
  const links = R.doiLinks(doc, 'https://journal.org/toc');
  assert.deepEqual(links.map((i) => i.key), ['doi:10.1000/a', 'doi:10.1000/b', 'doi:10.1000/c']);
  assert.equal(links[0].title, 'A title about cells');
  assert.equal(links[1].meta.title, undefined, 'never save the link caption as a paper title');
});

function fakeLunta(lib) {
  function status(m) {
    const p = lib.find((x) => (m.doi && x.doi === m.doi) || (m.pmid && x.pmid === m.pmid) || (m.title && x.title === m.title));
    return p ? { inLibrary: true, id: p.id } : { inLibrary: false };
  }
  function save(m) {
    const id = status(m).id || 'p' + (lib.length + 1);
    lib.push({ ...m, id });
    return { inLibrary: true, id, hasPdf: true };
  }
  return {
    send: async (msg) => {
      if (msg.type === 'saveOptions') return { folders: [{ id: 'f', path: 'Thesis › Methods' }], tags: ['old'] };
      if (msg.type === 'lookup') return { results: msg.items.map(status) };
      if (msg.type === 'saveMany') return { results: msg.items.map(save) };
      if (msg.type === 'status') return status(msg);
      if (msg.type === 'save') return save(msg.meta);
      return { error: 'unknown request' };
    }
  };
}

test('saving a long list in order with progress and per-item failures, stopping on a lost answer', async () => {
  const items = Array.from({ length: 55 }, (_, i) => ({ key: String(i), meta: { doi: '10.1000/' + i } }));
  const sent = [], progress = [];
  const r = await R.saveMany(items, async (msg) => {
    assert.equal(msg.type, 'saveMany');
    assert.ok(msg.items.length <= 50);
    assert.deepEqual(msg.tags, ['test']);
    assert.equal(msg.folder, 'f');
    sent.push(...msg.items.map((m) => m.doi));
    return { results: msg.items.map((m) => m.doi.endsWith('/1') ? { error: 'Missing' } : { inLibrary: true, id: m.doi }) };
  }, (n) => progress.push(n), { folder: 'f', tags: ['test'] });
  assert.equal(progress.at(-1), 55);
  assert.deepEqual(sent, items.map((it) => it.meta.doi));
  assert.equal(r.errors['1'], 'Missing');
  assert.equal(R.summary(r), "Saved 54. 1 couldn't be saved: Missing");
  let calls = 0;
  const off = await R.saveMany(items, async () => { calls++; return { error: 'Offline' }; });
  assert.equal(calls, 1);
  assert.equal(R.summary(off), 'Offline');
  const ios = await R.saveMany(items.slice(0, 1), async () => ({ results: [{ queued: true }] }));
  assert.equal(R.summary(ios), 'Sent 1 to Lunta (open Lunta to add it)');
});

// the page's bar, run in the saved page with stand-ins for the browser and the extension
async function runPanel(name, loc, lib, local = {}) {
  const vm = require('node:vm');
  const doc = typeof name === 'string' ? await page(name) : name;
  // The article panel also uses case-insensitive meta selectors and layout.
  const query = doc.querySelectorAll.bind(doc);
  doc.querySelectorAll = (s) => s.startsWith('.full-text-links') ? [] : query(s.replaceAll(' i]', ']'));
  doc.querySelector = (s) => doc.querySelectorAll(s)[0] || null;
  for (const el of query('meta')) el.content = el.getAttribute('content');
  for (const el of query('a')) { el.href = el.getAttribute('href'); el.getClientRects = () => []; }
  for (const el of query('main, body')) el.innerText = el.textContent;
  const sent = [];
  let listener = null;
  const l = fakeLunta(lib);
  const ctx = {
    document: doc, location: Object.assign({ href: `https://${loc.hostname}${loc.pathname}?term=x`, protocol: 'https:' }, loc),
    URL, setTimeout: (...args) => setTimeout(...args).unref(), clearTimeout, console, addEventListener() {}, fetch: async () => ({}),
    MutationObserver: class { observe() {} },
    chrome: { storage: { local: { get: async () => local, set: async (o) => Object.assign(local, o) } }, runtime: { id: 'x', lastError: null,
      sendMessage: (msg, cb) => { sent.push(JSON.parse(JSON.stringify(msg))); l.send(msg).then(cb); },
      onMessage: { addListener: (fn) => { listener = fn; } } } }
  };
  ctx.window = ctx; ctx.top = ctx; ctx.self = ctx;
  vm.createContext(ctx);
  vm.runInContext(fs.readFileSync(path.join(__dirname, '..', '..', 'extension', 'content.js'), 'utf8'), ctx, { filename: 'content.js' });
  const wait = () => new Promise((r) => setTimeout(r, 20));
  await wait();
  const host = doc.getElementById('lunta-ext-root');
  const $ = (q) => host.shadowRoot.querySelector(q);
  return { doc, sent, $, wait, root: host.shadowRoot, toggle: () => listener({ type: 'togglePanel' }) };
}

test('PubMed: new papers checked, existing paper marked and unticked, folder and tags shared', async () => {
  const local = { luntaLastFolder: 'f' };
  const p = await runPanel('pubmed-search.html', PUBMED, [{ id: 'old', pmid: '39000001' }], local);
  assert.equal(p.$('.start').textContent, 'Save 3 papers…');
  assert.equal(p.doc.querySelectorAll('.lunta-in').length, 1);
  p.toggle(); await p.wait();
  assert.equal(p.$('.count').textContent, '3 results · 1 in your library');
  assert.equal(p.$('.in').textContent, '✓ In Lunta');
  assert.deepEqual(p.$('.list').querySelectorAll('input').map((b) => b.checked), [false, true, true]);
  assert.equal(p.$('select').value, 'f');
  assert.equal(p.$('datalist').firstChild.value, 'old');
  assert.equal(p.$('textarea'), null);
  const input = p.$('.fields').querySelector('input');
  input.value = 'old, new, old'; input.onchange();
  assert.equal(p.root.querySelectorAll('.chip').length, 2);
  p.$('.chip').onclick();
  await p.$('.sel').onclick();
  const batch = p.sent.find((m) => m.type === 'saveMany');
  assert.deepEqual(batch.tags, ['new']);
  assert.equal(batch.folder, 'f');
  assert.deepEqual(batch.items.map((m) => m.pmid), ['39000002', '39000003']);
  assert.ok(batch.items.every((m) => m.title && m.findPdf));
  assert.equal(p.$('.msg').textContent, 'Saved 2');
  assert.equal(p.$('.sel').disabled, true);
  assert.equal(p.doc.querySelectorAll('.lunta-in').length, 3);
});

test('PubMed and Scholar page ticks narrow the list, All new and None work inside the panel', async () => {
  for (const [name, loc] of [['pubmed-search.html', PUBMED], ['scholar-search.html', { hostname: 'scholar.google.com', pathname: '/scholar' }]]) {
    const p = await runPanel(name, loc, []);
    const box = p.doc.getElementById('select-39000002') || p.doc.querySelector('.lunta-pick');
    box.type = 'checkbox'; box.checked = true;
    p.doc.dispatch({ type: 'change', target: box });
    p.toggle(); await p.wait();
    assert.equal(p.$('.sel').textContent, 'Save to Lunta (1)');
    await p.$('.sel').onclick();
    assert.equal(p.$('.msg').textContent, 'Saved 1');
    p.$('.all').onclick();
    assert.equal(p.$('.sel').textContent, loc === PUBMED ? 'Save to Lunta (2)' : 'Save to Lunta (3)');
    p.$('.none').onclick();
    assert.equal(p.$('.sel').disabled, true);
  }
});

test('article: fall back from a deleted folder, remember the choice, file an existing paper with a fresh note', async () => {
  const local = { luntaLastFolder: 'gone' };
  const p = await runPanel('pubmed-article.html', { ...PUBMED, pathname: '/39000001/' }, [], local);
  p.toggle(); await p.wait();
  assert.equal(p.$('select').value, '');
  p.$('select').value = 'f'; await p.$('select').onchange();
  assert.equal(local.luntaLastFolder, 'f');
  p.$('textarea').value = '  First note  ';
  p.$('.fields').querySelector('input').value = 'tag';
  await p.$('.lib').querySelector('button').onclick();
  assert.equal(p.$('textarea').value, '');
  p.$('textarea').value = 'Second note';
  p.$('select').value = ''; await p.$('select').onchange();
  await p.$('.filing').querySelector('button').onclick();
  const saves = p.sent.filter((m) => m.type === 'save').map((m) => m.meta);
  assert.deepEqual(saves.map((m) => [m.folder, m.tags, m.note]), [['f', ['tag'], 'First note'], [undefined, undefined, 'Second note']]);
  assert.equal(local.luntaLastFolder, '');
});

test('a DOI list waits for the click and saves just the ticked links', async () => {
  const { parse } = await import(path.join(__dirname, '..', '..', 'scripts', 'reader-tests', 'mini-dom.mjs'));
  const doc = parse(['a', 'b', 'c', 'a'].map((k) => `<a href="https://doi.org/10.1000/${k}">Crossref</a>`).join(''));
  const p = await runPanel(doc, { hostname: 'example.org', pathname: '/issue' }, [{ id: 'p', doi: '10.1000/b' }]);
  assert.equal(p.sent.length, 0);
  assert.equal(p.$('.start').textContent, 'Save 3 papers…');
  p.$('.start').onclick(); await p.wait();
  const box = p.$('.paper').querySelector('input');
  box.checked = false; box.onchange();
  await p.$('.sel').onclick();
  assert.deepEqual(p.sent.find((m) => m.type === 'saveMany').items.map((m) => m.doi), ['10.1000/c']);
});

test('three distinct references add a list without replacing the article panel', async () => {
  const { parse } = await import(path.join(__dirname, '..', '..', 'scripts', 'reader-tests', 'mini-dom.mjs'));
  const article = (ids) => parse(`<meta name="citation_title" content="The article itself"><meta name="citation_doi" content="10.1000/main">
    <main>${ids.map((k) => `<a href="https://doi.org/10.1000/${k}">Crossref</a>`).join('')}</main>`);
  const loc = { hostname: 'example.org', pathname: '/article' };
  const small = await runPanel(article(['a', 'b', 'a']), loc, []);
  assert.equal(small.$('.references'), null);
  const p = await runPanel(article(['a', 'b', 'c']), loc, []);
  assert.equal(p.$('.t').textContent, 'The article itself');
  assert.equal(p.$('.references').textContent, 'Save 3 papers…');
  p.$('.references').onclick(); await p.wait();
  const bar = p.doc.getElementById('lunta-ext-references').shadowRoot;
  assert.equal(bar.querySelectorAll('.paper').length, 3);
  assert.equal(p.sent.find((m) => m.type === 'status').doi, '10.1000/main');
});
