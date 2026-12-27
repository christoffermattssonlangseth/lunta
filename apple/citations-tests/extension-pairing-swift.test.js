// Lunta for Mac's side of pairing the browser extension (apple/Mac/ExtensionPairing.swift), compiled
// with a test driver (swift/PairingDriver.swift). Needs the Swift compiler (macOS with Xcode); skipped elsewhere.
// Run: node --test apple/citations-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('Lunta for Mac pairs the extension and wants its key on every request', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-pairing-swift-'));
  const bin = path.join(dir, 'driver');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    path.join(ROOT, 'apple', 'Mac', 'ExtensionPairing.swift'), path.join(__dirname, 'swift', 'PairingDriver.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const run = spawnSync(bin, [], { encoding: 'utf8' });
  assert.equal(run.stdout.trim(), 'OK', run.stdout + run.stderr);
  fs.rmSync(dir, { recursive: true, force: true });
});
