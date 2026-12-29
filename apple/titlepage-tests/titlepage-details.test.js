// The title page's details (TitlePageDetails in apple/Shared/TitlePageDetails.swift): the JSON the
// reader gives luntaTitlePage (TitlePage.swift). Compiled with a Swift test driver; needs the Swift
// compiler (macOS with Xcode), skipped elsewhere.
// Run: node --test apple/titlepage-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('title page details: trimmed, sorted, safe as a literal', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-titlepage-'));
  const bin = path.join(dir, 'driver');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    path.join(ROOT, 'apple', 'Shared', 'TitlePageDetails.swift'), path.join(__dirname, 'swift', 'TitlePageDetailsTests.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const run = spawnSync(bin, [], { encoding: 'utf8' });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /all passed/, run.stdout + run.stderr);
});
