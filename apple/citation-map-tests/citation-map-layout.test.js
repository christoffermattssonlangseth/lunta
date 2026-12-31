// The citation map's layout (apple/Shared/CitationMapLayout.swift, issue #3): the same map is laid
// out the same way (also in a second process, where Swift's hashing differs), its sides are as
// placed, explored papers' connections sit near them, and without similar papers no Similar link
// or paper only they reach is shown. Compiled with a Swift test driver; needs the Swift compiler
// (macOS with Xcode), skipped elsewhere.
// Run: node --test apple/citation-map-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('citation map: layout and what is shown', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-citemap-'));
  const bin = path.join(dir, 'driver');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    path.join(ROOT, 'apple', 'Shared', 'CitationMapLayout.swift'), path.join(__dirname, 'swift', 'CitationMapLayoutTests.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const first = spawnSync(bin, [], { encoding: 'utf8' });
  assert.equal(first.status, 0, first.stdout + first.stderr);
  assert.match(first.stdout, /all passed/, first.stdout + first.stderr);
  // the positions printed are the same from another run
  const second = spawnSync(bin, [], { encoding: 'utf8' });
  const positions = (s) => s.split('\n').filter((l) => l.startsWith('pos '));
  assert.ok(positions(first.stdout).filter((l) => l.startsWith('pos timeline ')).length > 40);
  assert.ok(positions(first.stdout).filter((l) => !l.startsWith('pos timeline ')).length > 40);
  assert.deepEqual(positions(second.stdout), positions(first.stdout));
});
