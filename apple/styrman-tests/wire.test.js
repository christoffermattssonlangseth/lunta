// The Agent panel's side of Styrman's app API (apple/Shared/StyrmanWire.swift): PKCE (RFC 7636's test vector), the
// pairing link and its callback, client and server messages (unknown types and kinds ignored) and the transcript,
// checked against every JSON example in Styrman's docs/apps.md (recorded in fixtures/apps-v1.json).
// Compiled with a Swift test driver; needs the Swift compiler (macOS with Xcode), skipped elsewhere.
// Run: node --test apple/styrman-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('Styrman app API: PKCE, links, messages, transcript', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-styrman-'));
  const bin = path.join(dir, 'driver');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    path.join(ROOT, 'apple', 'Shared', 'StyrmanWire.swift'), path.join(__dirname, 'swift', 'StyrmanWireTests.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const run = spawnSync(bin, [path.join(__dirname, 'fixtures', 'apps-v1.json')], { encoding: 'utf8' });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /all passed/);
});
