// Tests for pairing the browser extension with the Lunta app (extension/pairing.js, background.js,
// gdocs/background-gdocs.js) against a stand-in for the app's endpoint on 127.0.0.1:47480, which
// answers as apple/Mac/ExtensionServer.swift and desktop/src-tauri/src/extension.rs do.
// Run: node --test apple/citations-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const EXT = path.join(__dirname, '..', '..', 'extension');
const json = (status, body) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

/** The app: pairs with the code it shows, then wants the key on everything else. `old`: a Lunta from before pairing. */
function fakeApp(opts = {}) {
  const app = { code: null, keys: new Set(), seen: [], running: true, old: !!opts.old };
  app.fetch = async (url, init = {}) => {
    if (!app.running) throw new TypeError('fetch failed');
    const u = new URL(url);
    const h = init.headers || {};
    app.seen.push({ path: u.pathname, headers: { ...h } });
    if (app.old) {
      if (h['X-Margins-Client'] !== 'extension') return json(403, { error: 'only the Lunta browser extension may use this endpoint' });
      if (u.pathname.startsWith('/pair')) return json(404, { error: 'not found' });
      return json(200, { inLibrary: false });
    }
    const paired = app.keys.has(h['X-Lunta-Key']);
    const body = init.body ? JSON.parse(init.body) : {};
    switch (u.pathname) {
      case '/pair/status': return json(200, { pairing: true, paired });
      case '/pair/begin': app.code = '482913'; app.browser = body.browser; return json(200, { ok: true, expiresIn: 600 });
      case '/pair':
        if (!app.code) return json(403, { error: 'Lunta isn’t showing a code.', kind: 'code' });
        if (body.code !== app.code) return json(403, { error: 'That isn’t the code Lunta shows.', kind: 'code' });
        app.code = null; app.keys.add('k'.repeat(64)); return json(200, { key: 'k'.repeat(64), id: 'p1', browser: body.browser });
      case '/pair/forget': app.keys.delete(h['X-Lunta-Key']); return json(200, { ok: true });
      default:
        if (!paired) return json(401, { error: 'Lunta now pairs with the browser extension once. Update the Lunta extension, then click Pair with Lunta.', pair: true });
        if (u.pathname === '/cite/status') return json(200, { ok: true, papers: 3, api: 2 });
        return json(200, { inLibrary: true, id: 'a', title: 'A paper' });
    }
  };
  return app;
}

/** background.js with pairing.js (and gdocs/background-gdocs.js), as the browser loads them. */
function loadBackground(app, { gdocs = false } = {}) {
  const local = {}, tabs = [], badges = [];
  const listeners = {};
  const event = (name) => ({ addListener: (f) => { listeners[name] = f; } });
  const chrome = {
    runtime: { onMessage: event('message'), onInstalled: event('installed'), getURL: (p) => 'chrome-extension://abc/' + p, lastError: null },
    action: {
      onClicked: event('clicked'),
      setBadgeText: async (o) => badges.push(o.text), setBadgeBackgroundColor: async () => {}, setTitle: async () => {},
    },
    tabs: { query: async () => [], create: async (o) => { tabs.push(o.url); return {}; }, update: async () => {}, sendMessage: async () => {} },
    storage: {
      local: {
        get: async (k) => ({ [k]: local[k] }),
        set: async (o) => Object.assign(local, o),
        remove: async (k) => { delete local[k]; },
      },
      session: { get: async () => ({}), set: async () => {}, remove: async () => {} },
    },
  };
  const ctx = { chrome, fetch: app.fetch, URL, URLSearchParams, Response, AbortController, setTimeout, clearTimeout, console, atob, btoa,
    navigator: { userAgent: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36' } };
  vm.createContext(ctx);
  const run = (f) => vm.runInContext(fs.readFileSync(path.join(EXT, f), 'utf8'), ctx, { filename: f });
  run('pairing.js');
  if (gdocs) {
    ctx.LUNTA_GOOGLE_CLIENT_ID = '';
    ctx.LuntaCite = require('../citations/common.js');
    ctx.LuntaDocs = require('../../extension/gdocs/docs-model.js');
    ctx.makeLuntaGDocs = require('../../extension/gdocs/flow.js');
    run('gdocs/background-gdocs.js');
  }
  run('background.js');
  const send = (msg) => new Promise((resolve) => listeners.message(msg, {}, (r) => resolve(JSON.parse(JSON.stringify(r)))));
  return { send, local, tabs, badges, listeners, ctx };
}

test('an extension not paired says so, pairs with the code Lunta shows, and then sends its key', async () => {
  const app = fakeApp();
  const bg = loadBackground(app);
  // before pairing: the panel gets {error, pair} (it shows Pair with Lunta), and the button says so
  let r = await bg.send({ type: 'status', doi: '10.1/x' });
  assert.equal(r.pair, true);
  assert.match(r.error, /isn’t paired with Lunta yet/);
  assert.deepEqual(bg.badges, ['!']);
  assert.deepEqual(await bg.send({ type: 'pairStatus' }), { app: 'running', paired: false });
  // Pair with Lunta in the panel opens the pairing page
  await bg.send({ type: 'pairOpen' });
  assert.deepEqual(bg.tabs, ['chrome-extension://abc/pair.html']);
  // Show Code in Lunta, a wrong code, the right one
  assert.equal((await bg.send({ type: 'pairBegin' })).ok, true);
  assert.equal(app.browser, 'Chrome');
  r = await bg.send({ type: 'pairFinish', code: '111111' });
  assert.match(r.error, /isn’t the code/);
  assert.equal(bg.local.luntaKey, undefined);
  r = await bg.send({ type: 'pairFinish', code: '482 913' });
  assert.deepEqual(r, { paired: true, browser: 'Chrome' });
  assert.equal(bg.local.luntaKey, 'k'.repeat(64));
  assert.equal(bg.badges.at(-1), '');
  // now every request carries the key (and the old header, for an older Lunta)
  r = await bg.send({ type: 'status', doi: '10.1/x' });
  assert.equal(r.inLibrary, true);
  const last = app.seen.at(-1);
  assert.equal(last.headers['X-Lunta-Key'], 'k'.repeat(64));
  assert.equal(last.headers['X-Margins-Client'], 'extension');
  assert.deepEqual(await bg.send({ type: 'pairStatus' }), { app: 'running', paired: true });
  // Unpair: forgotten on both sides
  assert.deepEqual(await bg.send({ type: 'pairForget' }), { paired: false });
  assert.equal(bg.local.luntaKey, undefined);
  assert.equal(app.keys.size, 0);
  assert.equal((await bg.send({ type: 'save', meta: { title: 'x' } })).pair, true);
});

test('after an update the pairing page opens when Lunta asks for pairing, not otherwise', async () => {
  const app = fakeApp();
  let bg = loadBackground(app);
  await bg.listeners.installed({ reason: 'update' });
  assert.deepEqual(bg.tabs, ['chrome-extension://abc/pair.html']);
  // a browser update (reason "chrome_update"): nothing
  bg = loadBackground(app);
  await bg.listeners.installed({ reason: 'chrome_update' });
  assert.deepEqual(bg.tabs, []);
  // Lunta not running: nothing now (the panels say it when it's needed)
  app.running = false;
  bg = loadBackground(app);
  await bg.listeners.installed({ reason: 'update' });
  assert.deepEqual(bg.tabs, []);
  assert.deepEqual(await bg.send({ type: 'pairStatus' }), { app: 'offline', paired: false });
  // an older Lunta (no pairing): it keeps working as before, no page
  const old = fakeApp({ old: true });
  bg = loadBackground(old);
  await bg.listeners.installed({ reason: 'update' });
  assert.deepEqual(bg.tabs, []);
  assert.deepEqual(await bg.send({ type: 'pairStatus' }), { app: 'old', paired: true });
  assert.equal((await bg.send({ type: 'status', doi: '10.1/x' })).inLibrary, false);
  assert.match((await bg.send({ type: 'pairBegin' })).error, /without pairing/);
});

test('Google Docs citing asks for pairing too', async () => {
  const app = fakeApp();
  const bg = loadBackground(app, { gdocs: true });
  const s = JSON.parse(JSON.stringify(await bg.ctx.handleGDocs({ op: 'search', q: 'x' })));
  assert.equal(s.kind, 'pair');
  assert.match(s.error, /isn’t paired with Lunta yet/);
  // paired: the citation API answers, with the key
  await bg.send({ type: 'pairBegin' });
  await bg.send({ type: 'pairFinish', code: '482913' });
  const hits = JSON.parse(JSON.stringify(await bg.ctx.handleGDocs({ op: 'search', q: 'x' })));
  assert.equal(hits.error, undefined);
  assert.equal(app.seen.at(-1).path, '/cite/search');
  assert.equal(app.seen.at(-1).headers['X-Lunta-Key'], 'k'.repeat(64));
});

test('browser names and the files Safari copies', () => {
  const { luntaBrowserName } = require('../../extension/pairing.js');
  assert.equal(luntaBrowserName('Mozilla/5.0 (Macintosh) Gecko/20100101 Firefox/133.0'), 'Firefox');
  assert.equal(luntaBrowserName('Mozilla/5.0 Chrome/131.0 Safari/537.36 Edg/131.0'), 'Edge');
  assert.equal(luntaBrowserName('Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/18.2 Safari/605.1.15'), 'Safari');
  // the Safari extension is the same files: the build phase copies the new ones too
  const copy = fs.readFileSync(path.join(__dirname, '..', 'SafariExtension', 'copy-extension.sh'), 'utf8');
  for (const f of ['pairing.js', 'pair.html', 'pair.js']) assert.ok(copy.includes(f), f);
  const m = JSON.parse(fs.readFileSync(path.join(EXT, 'manifest.json'), 'utf8'));
  assert.equal(m.background.scripts[0], 'pairing.js');
  assert.match(fs.readFileSync(path.join(EXT, 'background.js'), 'utf8'), /importScripts\("pairing\.js"/);
});

test('folders, tags and list operations go to the paired app with the same key as a single save', async () => {
  const app = fakeApp(), calls = [];
  const original = app.fetch;
  app.fetch = async (url, init) => {
    const path = new URL(url).pathname;
    if (path.startsWith('/pair')) return original(url, init);
    calls.push({ path, key: init.headers['X-Lunta-Key'], body: init.body && JSON.parse(init.body) });
    if (path === '/folders') return json(200, [{ id: 'f', name: 'Methods', path: 'Thesis › Methods' }]);
    if (path === '/tags') return json(200, ['read']);
    if (path === '/lookup') return json(200, { results: [{ inLibrary: false }] });
    return json(200, { results: [{ inLibrary: true, id: 'p' }] });
  };
  const bg = loadBackground(app);
  await bg.send({ type: 'pairBegin' });
  await bg.send({ type: 'pairFinish', code: '482913' });
  const choices = await bg.send({ type: 'saveOptions' });
  assert.equal(choices.folders[0].path, 'Thesis › Methods');
  assert.deepEqual(choices.tags, ['read']);
  const items = [{ pmid: '39000001', title: 'The result' }];
  await bg.send({ type: 'lookup', items });
  const batch = { items, folder: 'f', tags: ['read'] };
  await bg.send({ type: 'saveMany', ...batch });
  assert.deepEqual(calls.map((c) => c.path), ['/folders', '/tags', '/lookup', '/save-many']);
  assert.ok(calls.every((c) => c.key === 'k'.repeat(64)));
  assert.deepEqual(calls[2].body, { items });
  assert.deepEqual(calls[3].body, batch);
});

test('iOS Safari gets the choices and list from the inbox and queues each save with its filing choices', async () => {
  const app = fakeApp(), bg = loadBackground(app), commits = [];
  bg.ctx.browser = { runtime: { sendNativeMessage: async (_, m) => {
    if (m.op === 'ping') return { platform: 'ios' };
    if (m.op === 'options') return { folders: [], tags: ['read'] };
    if (m.op === 'lookup') return { results: m.items.map(() => ({ inLibrary: false })) };
    if (m.op === 'begin') return { token: 't' };
    if (m.op === 'commit') { commits.push(JSON.parse(JSON.stringify(m.request))); return { queued: true }; }
    throw new Error(m.op);
  } } };
  const meta = { doi: '10.1000/a', folder: 'f', tags: ['read'], note: 'First note' };
  assert.deepEqual(await bg.send({ type: 'saveOptions' }), { folders: [], tags: ['read'] });
  await bg.send({ type: 'save', meta });
  const items = [{ pmid: '12345', title: 'Paper' }, { doi: '10.1000/b' }];
  assert.equal((await bg.send({ type: 'lookup', items })).results.length, 2);
  const batch = await bg.send({ type: 'saveMany', items, tags: ['review'], folder: 'f' });
  assert.deepEqual(batch.results, [{ queued: true }, { queued: true }]);
  assert.deepEqual(commits[0], { kind: 'save', meta });
  assert.deepEqual(commits.slice(1).map((c) => c.meta), items.map((item) => ({ ...item, tags: ['review'], folder: 'f' })));
  assert.equal(app.seen.length, 0);
});
