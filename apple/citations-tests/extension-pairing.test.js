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
