// The Pencil drawings' files (apple/Shared/InkFiles.swift): writes that report failure, iCloud
// conflict versions merged and resolved only once they are in the file, and the revisions that
// keep a read of an older file from replacing strokes not yet saved. Compiled with a Swift test
// driver; needs the Swift compiler (macOS with Xcode), skipped elsewhere.
// Run: node --test apple/pdf-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('Pencil drawing files: saving, conflicts and revisions', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-ink-'));
  const bin = path.join(dir, 'driver');
  // PencilKit keeps state in the app's preferences: without a bundle identifier it traps
  const plist = path.join(dir, 'Info.plist');
  fs.writeFileSync(plist, '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
    + '<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>app.lunta.pdf-tests</string></dict></plist>\n');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    '-Xlinker', '-sectcreate', '-Xlinker', '__TEXT', '-Xlinker', '__info_plist', '-Xlinker', plist,
    path.join(ROOT, 'apple', 'Shared', 'InkFiles.swift'), path.join(__dirname, 'swift', 'InkFilesTests.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const files = path.join(dir, 'paper');
  fs.mkdirSync(files);
  const run = spawnSync(bin, [files], { encoding: 'utf8' });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /all passed/, run.stdout + run.stderr);
});
