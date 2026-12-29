// The guard that keeps one PDF from stopping the app at every launch (apple/Shared/ConversionGuard.swift,
// issue #5): a paper left being made alone is marked, several left being made at once become
// suspects, and quitting or finishing takes them off. Compiled with a Swift test driver; needs the
// Swift compiler (macOS with Xcode), skipped elsewhere.
// Run: node --test apple/conversion-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('reading views: the app stopping while one is made', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-convguard-'));
  const bin = path.join(dir, 'driver');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    path.join(ROOT, 'apple', 'Shared', 'ConversionGuard.swift'), path.join(__dirname, 'swift', 'ConversionGuardTests.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const run = spawnSync(bin, [dir], { encoding: 'utf8' });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /all passed/, run.stdout + run.stderr);
});
