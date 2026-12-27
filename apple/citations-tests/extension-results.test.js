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

function fakeLunta(lib, opts = {}) {
  const calls = [];
  return {
    calls,
    send: async (msg) => {
      calls.push(msg);
      if (opts.down) return { error: "Lunta isn't running. Open the Lunta app and try again." };
      if (msg.type === 'status') {
        const p = lib.find((x) => (msg.doi && x.doi === msg.doi) || x.title === msg.title);
        return p ? { inLibrary: true, id: p.id } : { inLibrary: false };
      }
      if (msg.type === 'save') {
        if (opts.fail && opts.fail.includes(msg.meta.title)) return { error: 'Lunta couldn’t look up that one.' };
        if (opts.queued) return { queued: true, message: 'Sent' };
        const id = 'p' + (lib.length + 1);
        lib.push({ id, doi: msg.meta.doi, title: msg.meta.title });
        return { inLibrary: true, id };
      }
      return { error: 'unknown request' };
    }
  };
}
const item = (title, doi) => ({ key: 'k:' + title, meta: { title, doi: doi || '', authors: [] } });

test('saving several: those in the library skipped, the rest saved one by one with a free PDF looked for', async () => {
  const lib = [{ id: 'old1', doi: '10.1/a', title: 'A' }, { id: 'old2', doi: '', title: 'B' }];
  const l = fakeLunta(lib);
  const seen = [];
  const r = await R.saveMany([item('A', '10.1/a'), item('B'), item('C', '10.1/c'), item('D')], l.send, (done, total) => seen.push(`${done}/${total}`));
  assert.deepEqual([r.saved, r.already, r.failed, r.queued], [2, 2, 0, 0]);
  assert.deepEqual(seen, ['1/4', '2/4', '3/4', '4/4']);
  assert.deepEqual(r.ids, { 'k:A': 'old1', 'k:B': 'old2', 'k:C': 'p3', 'k:D': 'p4' });
  const saves = l.calls.filter((c) => c.type === 'save');
  assert.deepEqual(saves.map((c) => c.meta.title), ['C', 'D']);
  assert.ok(saves.every((c) => c.meta.findPdf === true));
  assert.equal(R.summary(r), 'Saved 2, 2 already in your library');
});

test('the line: all already there, some failing, Lunta not running, Safari on iPhone and iPad', async () => {
  assert.equal(R.summary(await R.saveMany([item('A')], fakeLunta([{ id: '1', title: 'A' }]).send)), 'It is already in your library');
  assert.equal(R.summary(await R.saveMany([item('A'), item('B')], fakeLunta([{ id: '1', title: 'A' }, { id: '2', title: 'B' }]).send)), 'All 2 are already in your library');
  const some = await R.saveMany([item('A'), item('B'), item('C')], fakeLunta([{ id: '1', title: 'A' }], { fail: ['C'] }).send);
  assert.equal(R.summary(some), 'Saved 1, 1 already in your library. 1 couldn’t be saved: Lunta couldn’t look up that one.'.replace('couldn’t be', "couldn't be"));
  const none = await R.saveMany([item('C')], fakeLunta([], { fail: ['C'] }).send);
  assert.equal(R.summary(none), "1 couldn't be saved: Lunta couldn’t look up that one.");
  const down = fakeLunta([], { down: true });
  const off = await R.saveMany([item('A'), item('B')], down.send);
  assert.equal(off.stopped, true);
  assert.equal(down.calls.length, 1, 'stops at the first: nothing more asked');
  assert.equal(R.summary(off), "Lunta isn't running. Open the Lunta app and try again.");
  const ios = await R.saveMany([item('A'), item('B')], fakeLunta([{ id: '1', title: 'A' }], { queued: true }).send);
  assert.equal(R.summary(ios), 'Sent 1 to Lunta (open Lunta to add it), 1 already in your library');
  assert.equal(R.summary({ saved: 0, already: 0, queued: 0, failed: 0, stopped: false, error: '' }), 'Saved 0');
});

// the page's bar, run in the saved page with stand-ins for the browser and the extension
async function runPanel(name, loc, lib) {
  const vm = require('node:vm');
  const doc = await page(name);
  const sent = [];
  let listener = null;
  const l = fakeLunta(lib);
  const ctx = {
    document: doc, location: Object.assign({ href: `https://${loc.hostname}${loc.pathname}?term=x`, protocol: 'https:' }, loc),
    URL, setTimeout, clearTimeout, console, fetch: async () => ({}),
    MutationObserver: class { observe() {} },
    chrome: { runtime: { id: 'x', lastError: null,
      sendMessage: (msg, cb) => { sent.push(msg); l.send(msg).then(cb); },
      onMessage: { addListener: (fn) => { listener = fn; } } } }
  };
  ctx.window = ctx; ctx.top = ctx; ctx.self = ctx;
  vm.createContext(ctx);
  vm.runInContext(fs.readFileSync(path.join(__dirname, '..', '..', 'extension', 'content.js'), 'utf8'), ctx, { filename: 'content.js' });
  const wait = () => new Promise((r) => setTimeout(r, 20));
  await wait();
  const host = doc.getElementById('lunta-ext-root');
  const $ = (q) => host.shadowRoot.querySelector(q);
  return { doc, sent, $, wait, toggle: () => listener({ type: 'togglePanel' }) };
}

test('the bar on PubMed: in-library results marked, Save Selected with PubMed’s ticks, Save All skips what is there', async () => {
  const p = await runPanel('pubmed-search.html', PUBMED, [{ id: 'old', doi: '10.1000/nn.2024.001', title: 'x' }]);
  assert.equal(p.$('.count').textContent, '3 results · 1 in your library');
  assert.equal(p.doc.querySelectorAll('.lunta-in').length, 1);
  assert.equal(p.$('.sel').disabled, true, 'nothing ticked');
  // PubMed's box ticked on the second result
  const box = p.doc.getElementById('select-39000002');
  box.checked = true;
  box.type = 'checkbox';   // (the small DOM keeps attributes only)
  for (const h of p.doc.listeners || []) if (h.type === 'change') h.fn({ target: box });
  assert.equal(p.$('.sel').textContent, 'Save Selected to Lunta (1)');
  await p.$('.sel').onclick();
  assert.equal(p.$('.msg').textContent, 'Saved 1');
  assert.deepEqual(p.sent.filter((m) => m.type === 'save').map((m) => m.meta.pmid), ['39000002']);
  // the third had no PubMed box: Lunta's own
  assert.equal(p.doc.querySelectorAll('.lunta-pick').length, 1);
  await p.$('.all').onclick();
  assert.equal(p.$('.msg').textContent, 'Saved 1, 2 already in your library');
  assert.equal(p.doc.querySelectorAll('.lunta-in').length, 3);
  assert.equal(p.$('.count').textContent, '3 results · 3 in your library');
});

test('the bar on Google Scholar: a box beside each title', async () => {
  const p = await runPanel('scholar-search.html', { hostname: 'scholar.google.com', pathname: '/scholar' }, []);
  const boxes = p.doc.querySelectorAll('.lunta-pick');
  assert.equal(boxes.length, 4);
  boxes[0].checked = true; boxes[3].checked = true;
  for (const h of p.doc.listeners || []) if (h.type === 'change') h.fn({ target: boxes[0] });
  await p.$('.sel').onclick();
  assert.equal(p.$('.msg').textContent, 'Saved 2');
  assert.deepEqual(p.sent.filter((m) => m.type === 'save').map((m) => m.meta.title), ['Spatial transcriptomics of the developing cortex', 'Cell maps of the human body']);
});
