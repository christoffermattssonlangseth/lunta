// Check Citations: approvals that survive revisions (common.js checkClaims, claimState,
// luntaClaims2). Lunta's side (the placed sentence, the stamps, the recheck) is tested in
// core/src/claims/stamps_tests.rs; here a fake Lunta answers as it does. Synthetic text only.
// Run: node --test apple/citations-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const C = require('../citations/common.js');
const Older = require('./older/claims-1.4.4.js');

function memory() {
  const m = {};
  return { m, getItem: (k) => (k in m ? m[k] : null), setItem: (k, v) => { m[k] = String(v); }, removeItem: (k) => { delete m[k]; } };
}

// ---- a page, as small as claimsReview needs ----
function makeDoc() {
  function el(tag) {
    const e = {
      tag, className: '', textContent: '', children: [], href: '', title: '', open: false, onclick: null,
      appendChild(c) { e.children.push(c); return c; },
      set innerHTML(v) { if (v === '') e.children = []; },
      get innerHTML() { return ''; }
    };
    return e;
  }
  return { createElement: el };
}
function all(e, out = []) { out.push(e); e.children.forEach((c) => all(c, out)); return out; }
const byClass = (root, cls) => all(root).filter((e) => (' ' + e.className + ' ').includes(' ' + cls + ' '));
const text = (e) => all(e).map((x) => x.textContent).join(' ');

/**
 * A fake Lunta: papers {id: {source, doi, switchedAt, notices, sents}}; answers /claims as the core
 * does, in shape: the claim (citations out), the placed sentence (this one <HERE>), and a stamp per
 * paper whose evidence is its first two sentences. `asked` the bodies.
 */
function fakeLunta(papers) {
  const asked = [];
  const hash = (s) => require('crypto').createHash('sha256').update(s.toLowerCase().replace(/\s+/g, ' ')).digest('hex');
  const h = (s) => hash(s).slice(0, 12);
  function stamp(id) {
    const p = papers[id];
    if (!p) return { source: 'missing', doi: '', switchedAt: 0, notices: [], text: '', evidence: [] };
    return { source: p.source || 'fullText', doi: p.doi || '', switchedAt: p.switchedAt || 0, notices: p.notices || [],
      text: hash(p.sents.join(' ')).slice(0, 16), evidence: p.sents.slice(0, 2).map(h) };
  }
  function ask(body) {
    asked.push(body);
    if (body.revalidate) {
      return Promise.resolve({ papers: body.revalidate.map((q) => {
        const p = papers[q.id], have = new Set(p ? p.sents.map(h) : []);
        return { id: q.id, source: p ? p.source || 'fullText' : 'missing', text: stamp(q.id).text, present: q.evidence.map((e) => have.has(e)) };
      }) });
    }
    const spans = [[body.start, body.end]].concat(body.others || []).sort((a, b) => a[0] - b[0]);
    let claim = '', placed = '', at = 0;
    spans.forEach(([s, e]) => {
      claim += body.text.slice(at, s);
      placed += body.text.slice(at, s) + (s === body.start ? '<HERE>' : '');
      at = e;
    });
    claim = (claim + body.text.slice(at)).replace(/\s+/g, ' ').replace(/ ([.,])/g, '$1').trim();
    placed = (placed + body.text.slice(at)).replace(/\s+/g, ' ').replace(/ ([.,])/g, '$1').trim();
    const judged = body.judge !== false;
    return Promise.resolve({ claim, sentence: body.text, context: '', judged, note: '', privacy: C.CLAIM_PRIVACY, placed,
      results: body.ids.map((id) => ({ id, label: id.toUpperCase() + ' 2024', title: 'Synthetic ' + id, source: stamp(id).source,
        verdict: judged ? 'supported' : 'possible', verdictLabel: judged ? 'Supported' : 'Possible support', byModel: judged, reason: '',
        note: '', evidence: [], passages: papers[id] ? [{ text: papers[id].sents[0], section: 'Results', score: 0.5, link: 'lunta://open?id=' + id }] : [],
        stamp: stamp(id) })) });
  }
  return { ask, asked };
}

const para = (t, ...cites) => ({ text: t, cites: cites.map(([c, ids]) => ({ text: c, ids })) });
const S = {
  a: 'Iron-laden microglia rim chronic lesions [1].',
  b: 'Remyelination declines with age [2].',
  c: 'Astrocytes at the rim are reactive [3].',
  d: 'Rims persist for years [4].',
  e: 'Preprint findings were confirmed [5].',
};
function library() {
  return {
    p1: { doi: '10.5555/a', sents: ['Rims of iron-laden microglia surround chronic lesions.', 'They persist.', 'Other text.'] },
    p2: { doi: '10.5555/b', sents: ['Remyelination declines with age.', 'Old lesions rarely remyelinate.'] },
    p3: { doi: '10.5555/c', sents: ['Astrocytes at the rim were reactive.', 'GFAP was high.', 'A third sentence.'] },
    p4: { doi: '10.5555/d', sents: ['The rims persisted for years.', 'In 42 of 50 patients.'] },
    p5: { doi: '10.1101/preprint', sents: ['Preprint result.', 'Confirmed later.'] },
  };
}
const firstDraft = () => [para(S.a, ['[1]', ['p1']]), para(S.b, ['[2]', ['p2']]), para(S.c, ['[3]', ['p3']]), para(S.d, ['[4]', ['p4']]), para(S.e, ['[5]', ['p5']])];

test('a revised manuscript: unchanged approvals kept, evidence changes reopened, the model only for what needs review', async () => {
  const store = memory();
  C.useStorage(store);
  const lib = library(), lunta = fakeLunta(lib);
  let items = await C.checkClaims(C.claimSites(firstDraft()), lunta.ask, null, null, {});
  // nothing decided yet: one pass, with the model
  assert.deepEqual(lunta.asked.map((b) => b.judge), [true, true, true, true, true]);
  assert.deepEqual(items.map((it) => it.prior), ['new', 'new', 'new', 'new', 'new']);
  assert.equal(C.revisionSummary(C.claimCounts(items)), '');
  items.forEach((it) => C.decideClaim(it, 'right'));
  // nothing of the manuscript in the storage: no sentence, no paper id, no DOI
  assert.doesNotMatch(store.m.luntaClaims2, /microglia|Remyelination|p1|p2|10\.5555|preprint/i);
  assert.equal(store.m.luntaClaims, undefined);

  // the coauthor's revision: a comma (spacing) in one, a new citation; meanwhile in the library a
  // correction for p2, p3's reading view made again (same sentences), p4's approved sentence
  // changed, p5 switched to its published version
  lib.p2.notices = [{ kind: 'correction', label: 'Correction', doi: '10.5555/b-corr', date: '2026-03-04' }];
  lib.p3.sents = lib.p3.sents.slice(0, 2).concat(['A third sentence, reworded.']);
  lib.p4.sents = ['The rims persisted for months.', 'In 42 of 50 patients.'];
  lib.p5.doi = '10.5555/published'; lib.p5.switchedAt = 1767000000000;
  const revised = firstDraft();
  revised[0] = para('Iron-laden  microglia rim chronic lesions [1].', ['[1]', ['p1']]);
  revised.push(para('Microglia take up iron [6].', ['[6]', ['p1']]));
  lunta.asked.length = 0;
  const phases = [];
  items = await C.checkClaims(C.claimSites(revised), lunta.ask, (i, n, ph) => phases.push(ph), null, {});
  // one recheck, for the papers whose text changed (p3, p4), with the hashes kept, not the sentences
  const re = lunta.asked.filter((b) => b.revalidate);
  assert.equal(re.length, 1);
  assert.deepEqual(re[0].revalidate.map((q) => q.id), ['p3', 'p4']);
  assert.ok(phases.includes('recheck') && phases.includes('model'));
  assert.deepEqual(items.map((it) => it.prior), ['right', 'changed', 'right', 'changed', 'changed', 'new']);
  const why = items.map((it) => C.claimState(it).why.join('; '));
  assert.match(why[1], /new notice: Correction \(4 March 2026\)/);
  assert.match(why[3], /a passage it was approved on is no longer in its text/);
  assert.match(why[4], /switched to its published version/);
  // the model asked again only for those to review: p2, p4, p5 and the new one
  assert.deepEqual(lunta.asked.filter((b) => b.judge === true).map((b) => b.ids[0]), ['p2', 'p4', 'p5', 'p1']);
  const c = C.claimCounts(items);
  assert.equal(C.revisionSummary(c), '2 unchanged · 3 evidence changes · 1 new');
  assert.match(C.claimSummary(c), /^2 unchanged · 3 evidence changes · 1 new\. 6 citations checked/);
  assert.equal(c.open, 4);

  // the review: Needs Review shows those four; what changed is said
  const doc = makeDoc(), box = doc.createElement('div'), opts = {};
  C.claimsReview(doc, box, items, opts);
  assert.equal(byClass(box, 'cl-item').length, 6);
  assert.equal(byClass(box, 'cl-changed').length, 3);
  assert.match(text(box), /Marked Looks right before\. Since then: new notice: Correction/);
  assert.match(text(box), /its evidence is unchanged, so it wasn’t checked again/);
  const only = byClass(box, 'cl-only')[0];
  assert.equal(only.textContent, 'Needs Review (4)');
  only.onclick();
  assert.equal(byClass(box, 'cl-item').length, 4);
  assert.equal(byClass(box, 'cl-only')[0].textContent, 'Show All');
  // approving one again keeps what it rests on now: out of Needs Review
  const changedRow = byClass(box, 'cl-changed')[0];
  byClass(changedRow, 'cl-ok').find((b) => b.tag === 'button').onclick();
  assert.equal(byClass(box, 'cl-item').length, 3);
  // the same check once more: the re-approved one is unchanged now
  lunta.asked.length = 0;
  items = await C.checkClaims(C.claimSites(revised), lunta.ask, null, null, {}, { judge: false });
  assert.equal(C.revisionSummary(C.claimCounts(items)), '3 unchanged · 2 evidence changes · 1 new');
  assert.ok(lunta.asked.every((b) => b.judge === false || b.revalidate));
  // Recheck All: the model for every citation
  lunta.asked.length = 0;
  await C.checkClaims(C.claimSites(revised), lunta.ask, null, null, {}, { recheckAll: true });
  assert.equal(lunta.asked.filter((b) => b.judge === true).length, 6);
  C.useStorage(null);
});

test('what must not keep an approval: swapped citations, a changed sentence, other papers', async () => {
  C.useStorage(memory());
  const lunta = fakeLunta(library());
  const before = [para('X increased [1], while Y decreased [2].', ['[1]', ['p1']], ['[2]', ['p2']])];
  let items = await C.checkClaims(C.claimSites(before), lunta.ask, null, null, {}, { judge: false });
  items.forEach((it) => C.decideClaim(it, 'right'));
  const after = (t, ...c) => C.checkClaims(C.claimSites([para(t, ...c)]), lunta.ask, null, null, {}, { judge: false });
  // the swap: both citations' sentences without citations are the same, the placed ones aren't
  items = await after('X increased [2], while Y decreased [1].', ['[2]', ['p2']], ['[1]', ['p1']]);
  assert.equal(items[0].answer.claim, 'X increased, while Y decreased.');
  assert.deepEqual(items.map((it) => it.prior), ['new', 'new']);
  // a word, a sign, a unit, a genotype, the case
  for (const t of ['X increased [1], while Y increased [2].', 'X > Y [1], while Y decreased [2].']) {
    items = await after(t, ['[1]', ['p1']], ['[2]', ['p2']]);
    assert.deepEqual(items.map((it) => it.prior), ['new', 'new'], t);
  }
  const one = async (a, b) => {
    C.useStorage(memory());
    const first = await after(a, ['[1]', ['p1']]);
    C.decideClaim(first[0], 'right');
    return (await after(b, ['[1]', ['p1']]))[0].prior;
  };
  assert.equal(await one('Significant at p < 0.05 [1].', 'Significant at p > 0.05 [1].'), 'new');
  assert.equal(await one('Raised in CD8+ cells [1].', 'Raised in CD8− cells [1].'), 'new');
  assert.equal(await one('Treated with 10 µM [1].', 'Treated with 10 mM [1].'), 'new');
  assert.equal(await one('Larger in Trem2−/− mice [1].', 'Larger in Trem2+/− mice [1].'), 'new');
  assert.equal(await one('The MS cohort [1].', 'The ms cohort [1].'), 'new');
  assert.equal(await one('Microglia take up iron and expand lesions [1].', 'Microglia take up iron [1] and expand lesions.'), 'new');
  // the same sentence citing another paper
  C.useStorage(memory());
  const first = await after('Rims persist [1].', ['[1]', ['p1']]);
  C.decideClaim(first[0], 'right');
  assert.equal((await after('Rims persist [1].', ['[1]', ['p2']]))[0].prior, 'new');
  assert.equal((await after('Rims persist [1].', ['[1]', ['p1', 'p2']]))[0].prior, 'new');
  C.useStorage(null);
});

test('what keeps an approval: spacing, the papers’ order in a citation, an unrelated citation added', async () => {
  C.useStorage(memory());
  const lunta = fakeLunta(library());
  const check = (t, ...c) => C.checkClaims(C.claimSites([para(t, ...c)]), lunta.ask, null, null, {}, { judge: false });
  const first = await check('Rims of microglia surround lesions [1], unlike early ones.', ['[1]', ['p1', 'p2']]);
  C.decideClaim(first[0], 'right');
  assert.equal(C.claimKey2(['p2', 'p1', 'p2'], { placed: ' A  <HERE>. ' }), C.claimKey2(['p1', 'p2'], { placed: 'A <HERE>.' }));
  assert.equal((await check('Rims of microglia surround  lesions [1], unlike early ones.', ['[1]', ['p2', 'p1']]))[0].prior, 'right');
  const added = await check('Rims of microglia surround lesions [1], unlike early ones [7].', ['[1]', ['p1', 'p2']], ['[7]', ['p3']]);
  assert.deepEqual(added.map((it) => it.prior), ['right', 'new']);
  C.useStorage(null);
});

test('approvals from an earlier version: reopened when the paper was switched or has a notice, else untracked until Track Current Evidence', async () => {
  const store = memory();
  C.useStorage(store);
  const lib = library(), lunta = fakeLunta(lib);
  lib.p2.notices = [{ kind: 'retraction', label: 'Retraction', doi: '10.5555/r', date: '2026-01-02' }];
  lib.p5.switchedAt = 1767000000000;
  // what 1.4.4 kept: decisions under its digest of the papers and the claim
  let items = await C.checkClaims(C.claimSites(firstDraft()), lunta.ask, null, null, {}, { judge: false });
  C.useStorage(null);
  Older.useStorage(store);
  items.forEach((it) => Older.rememberClaim(Older.claimKey(it.site.ids, it.answer.claim), it.site.ids[0] === 'p3' ? 'dismissed' : 'right'));
  Older.useStorage(null);
  C.useStorage(store);
  items = await C.checkClaims(C.claimSites(firstDraft()), lunta.ask, null, null, {}, { judge: false });
  assert.deepEqual(items.map((it) => it.prior), ['untracked', 'changed', 'dismissed', 'untracked', 'changed']);
  assert.match(C.claimState(items[1]).why.join(), /has a notice: Retraction \(2 January 2026\)/);
  assert.match(C.claimState(items[4]).why.join(), /switched to its published version/);
  const c = C.claimCounts(items);
  assert.equal(C.revisionSummary(c), '2 evidence changes · 2 untracked · 1 dismissed before');
  assert.equal(c.right, 2);   // still counted as approved
  const doc = makeDoc(), box = doc.createElement('div');
  C.claimsReview(doc, box, items, {});
  assert.match(text(box), /✓ Looks right · evidence not tracked/);
  const track = byClass(box, 'cl-track')[0];
  assert.equal(track.textContent, 'Track Current Evidence (2)');
  track.onclick();
  assert.equal(byClass(box, 'cl-track').length, 0);
  const kept = C.claimDecisions2()[C.claimKey2(items[0].site.ids, items[0].answer)];
  assert.deepEqual([kept.d, kept.o], ['right', 'baseline']);
  assert.deepEqual(items.map((it) => C.claimState(it).state), ['right', 'changed', 'dismissed', 'right', 'changed']);
  // tracked now: a later change reopens it
  lib.p1.sents = ['Rims of iron-laden microglia surround chronic lesions in mice.', 'They persist.'];
  items = await C.checkClaims(C.claimSites(firstDraft()), lunta.ask, null, null, {}, { judge: false });
  assert.equal(items[0].prior, 'changed');
  // Undo forgets the earlier version's decision too
  C.decideClaim(items[2], null);
  assert.equal(C.claimState(items[2]).state, 'new');
  C.useStorage(null);
});

test('an older build leaves luntaClaims2 alone; Disconnect forgets both', async () => {
  const store = memory();
  C.useStorage(store);
  const lunta = fakeLunta(library());
  let items = await C.checkClaims(C.claimSites(firstDraft()), lunta.ask, null, null, {}, { judge: false });
  items.forEach((it) => C.decideClaim(it, 'right'));
  C.rememberClaim('h1:' + '0'.repeat(32), 'right');
  const kept = store.m.luntaClaims2;
  // 1.4.4 opens the same storage: reads (and migrates) its own decisions, decides, undoes
  C.useStorage(null);
  Older.useStorage(store);
  store.m.luntaClaims = JSON.stringify(Object.assign(JSON.parse(store.m.luntaClaims), { 'p9|An entry of the version before.': 'right' }));
  Older.claimDecisions();
  Older.rememberClaim(Older.claimKey(['p1'], 'Something else.'), 'right');
  Older.rememberClaim(Older.claimKey(['p1'], 'Something else.'), null);
  assert.equal(store.m.luntaClaims2, kept);
  Older.useStorage(null);
  C.useStorage(store);
  items = await C.checkClaims(C.claimSites(firstDraft()), lunta.ask, null, null, {}, { judge: false });
  assert.deepEqual(items.map((it) => it.prior), ['right', 'right', 'right', 'right', 'right']);
  // Disconnect in the older build takes the key: what luntaClaims2 kept can't be read any more
  C.useStorage(null);
  Older.useStorage(store);
  Older.forgetClaims();
  Older.useStorage(null);
  C.useStorage(store);
  assert.equal(store.m.luntaClaims2, kept);
  assert.deepEqual(C.claimDecisions2(), {});
  // Disconnect here forgets everything
  items.forEach((it) => C.decideClaim(it, 'right'));
  C.forgetClaims();
  assert.deepEqual([store.m.luntaClaims, store.m.luntaClaims2, store.m.luntaClaimsKey], [undefined, undefined, undefined]);
  C.useStorage(null);
});

test('an older Lunta (no stamps, no placed sentence): decisions kept, untracked; at most 2,000', async () => {
  const store = memory();
  C.useStorage(store);
  const old = (body) => fakeLunta(library()).ask(body).then((a) => { delete a.placed; a.results.forEach((r) => delete r.stamp); return a; });
  const items = await C.checkClaims(C.claimSites(firstDraft()), old, null, null, {}, { judge: false });
  C.decideClaim(items[0], 'right');
  assert.equal(C.claimState(items[0]).state, 'untracked');
  // the cap: the oldest go first
  const d = {};
  for (let i = 0; i < 2005; i++) d['h2:' + String(i).padStart(32, '0')] = { d: 'right', at: i, o: 'review', p: {} };
  store.setItem('luntaClaims2', JSON.stringify({ v: 2, k: JSON.parse(store.m.luntaClaims2).k, d }));
  C.decideClaim(items[1], 'dismissed');
  const now = C.claimDecisions2();
  assert.equal(Object.keys(now).length, 2000);
  assert.ok(!now['h2:' + '0'.repeat(32)] && now[C.claimKey2(items[1].site.ids, items[1].answer)]);
  assert.equal(C.claimProgress(0, 3, 'recheck'), 'Checking whether the approved passages are still in 3 papers…');
  C.useStorage(null);
});
