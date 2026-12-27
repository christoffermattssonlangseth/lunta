// Import Highlights from PDF (apple/Shared/PDFMarkReader.swift): other apps' highlights, underlines
// and notes read out of a PDF with PDFKit, with the words under each, its comment, author, colour,
// date and replies. Compiled with a Swift test driver; needs the Swift compiler (macOS with Xcode),
// skipped elsewhere.
// Run: node --test apple/pdf-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('Import Highlights from PDF: marks read with PDFKit', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-pdfmarks-'));
  const bin = path.join(dir, 'driver');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    path.join(ROOT, 'apple', 'Shared', 'PDFMarkReader.swift'), path.join(__dirname, 'swift', 'PDFMarkReaderTests.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const run = spawnSync(bin, [], { encoding: 'utf8' });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /all passed/, run.stdout + run.stderr);
  fs.rmSync(dir, { recursive: true, force: true });
});
