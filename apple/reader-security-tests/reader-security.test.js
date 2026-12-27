// The reading view's bridge (apple/Shared/ReaderLinks.swift, used by ExternalLinks.swift and the
// reader's message handlers): the paper's own scripts never run, frames inside it can't post to the
// app, and links leave the reader only for http(s) and mailto (and lunta://cite to the app), only
// when tapped. Checked with a real WKWebView. Needs the Swift compiler (macOS), skipped elsewhere.
// Run: node --test apple/reader-security-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('reader: only Lunta scripts, main frame only, links by tap', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-reader-security-'));
  const bin = path.join(dir, 'driver');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-o', bin,
    path.join(ROOT, 'apple', 'Shared', 'ReaderLinks.swift'), path.join(__dirname, 'swift', 'main.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const run = spawnSync(bin, [], { encoding: 'utf8', timeout: 60000 });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /all passed/);
});
