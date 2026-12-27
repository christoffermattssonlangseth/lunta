// Copy Table in the reading view (apple/Shared/CopyTable.swift): what a table puts on the
// clipboard for a spreadsheet: tab-separated rows (merged cells repeated), the caption above,
// the notes below, and the same as an HTML table.
// Run: node --test scripts/reader-tests/

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const src = readFileSync(join(repo, 'apple/Shared/CopyTable.swift'), 'utf8').replace(/\r\n/g, '\n');
const m = src.match(/static let copyTableJS = #"""\n([\s\S]*?)\n([ \t]*)"""#/);
assert.ok(m, 'copyTableJS literal');
const script = m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n');

function page(html) {
  const doc = parse(html);
  const El = doc.createElement('x').constructor;
  El.prototype.addEventListener = () => {};
  doc.addEventListener = () => {};
  const win = run(script, doc, { addEventListener: () => {} });
  return { doc, win };
}

test('a JATS table: caption, header, merged cells repeated, notes', () => {
  const { doc, win } = page(`<html><body>
    <div class="table-wrap" id="t1"><p class="caption">Table 1. Patient characteristics</p>
      <table>
        <thead><tr><th>Group</th><th colspan="2">Age (years)</th></tr>
               <tr><th></th><th>Mean</th><th>SD</th></tr></thead>
        <tbody><tr><td rowspan="2">MS</td><td>34.2</td><td>8.1</td></tr>
               <tr><td>36.0</td><td>7.4</td></tr>
               <tr><td>Control\n group</td><td>33.9</td><td>9.0</td></tr></tbody>
      </table>
      <div class="tablefoot"><p>SD, standard deviation.</p></div>
    </div></body></html>`);
  const t = win.luntaTableText(doc.querySelector('table'));
  assert.equal(t.text, [
    'Table 1. Patient characteristics',
    'Group\tAge (years)\tAge (years)',
    '\tMean\tSD',
    'MS\t34.2\t8.1',
    'MS\t36.0\t7.4',
    'Control group\t33.9\t9.0',
    'SD, standard deviation.',
    '',
  ].join('\n'));
  // the header rows as <th>, text escaped
  assert.match(t.html, /^<table><caption>Table 1\. Patient characteristics<\/caption><tr><th>Group<\/th>/);
  assert.match(t.html, /<tr><td>MS<\/td><td>36\.0<\/td><td>7\.4<\/td><\/tr>/);
  assert.match(t.html, /<p>SD, standard deviation\.<\/p>$/);
});

test('a table without caption or notes; short rows padded; < and & escaped in HTML', () => {
  const { doc, win } = page(`<html><body><table>
    <tr><th>Gene</th><th>p</th><th>Note</th></tr>
    <tr><td>SOX10</td><td>&lt;0.001</td></tr>
    <tr><td>A&amp;B</td><td>0.2</td><td>x</td></tr>
  </table></body></html>`);
  const t = win.luntaTableText(doc.querySelector('table'));
  assert.equal(t.text, 'Gene\tp\tNote\nSOX10\t<0.001\t\nA&B\t0.2\tx\n');
  assert.match(t.html, /<td>&lt;0\.001<\/td>/);
  assert.match(t.html, /<td>A&amp;B<\/td>/);
});
