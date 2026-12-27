// Annotated PDF (apple/Shared/AnnotatedPDF.swift, with PDFPlacement.swift): a copy of the PDF with
// the highlights, notes and Pencil ink written in as PDF annotations, opened again with PDFKit and
// drawn, to see that each is there and in its place (a turned, cropped page too). Compiled with a
// Swift test driver; needs the Swift compiler (macOS with Xcode), skipped elsewhere.
// Run: node --test apple/pdf-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const ROOT = path.join(__dirname, '..', '..');
const swiftc = process.platform === 'darwin' && spawnSync('xcrun', ['--find', 'swiftc'], { encoding: 'utf8' }).status === 0;

test('Annotated PDF: highlights, notes and ink written in', { skip: !swiftc && 'no Swift compiler', timeout: 300000 }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lunta-annotated-'));
  const bin = path.join(dir, 'driver');
  // PencilKit keeps state in the app's preferences: without a bundle identifier it traps
  const plist = path.join(dir, 'Info.plist');
  fs.writeFileSync(plist, '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
    + '<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>app.lunta.pdf-tests</string></dict></plist>\n');
  const built = spawnSync('xcrun', ['swiftc', '-Onone', '-parse-as-library', '-o', bin,
    '-Xlinker', '-sectcreate', '-Xlinker', '__TEXT', '-Xlinker', '__info_plist', '-Xlinker', plist,
    path.join(ROOT, 'apple', 'Shared', 'PDFPlacement.swift'), path.join(ROOT, 'apple', 'Shared', 'AnnotatedPDF.swift'),
    path.join(ROOT, 'apple', 'Shared', 'PDFMarkReader.swift'),
    path.join(__dirname, 'swift', 'AnnotatedPDFTests.swift')], { encoding: 'utf8' });
  assert.equal(built.status, 0, built.stderr);
  const run = spawnSync(bin, [path.join(dir, 'annotated.pdf')], { encoding: 'utf8' });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /all passed/, run.stdout + run.stderr);
});
