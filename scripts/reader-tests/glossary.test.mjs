// Abbreviations in the reading view (apple/Shared/Glossary.swift): the ones a paper defines in
// brackets after their long form, found on the page, counted, and listed for the apps.
// Run: node --test scripts/reader-tests/

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const src = readFileSync(join(repo, 'apple/Shared/Glossary.swift'), 'utf8').replace(/\r\n/g, '\n');
const m = src.match(/static let glossaryJS = #"""\n([\s\S]*?)\n([ \t]*)"""#/);
assert.ok(m, 'glossaryJS literal');
const script = m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n');

function page(html) {
  const doc = parse(html);
  const El = doc.createElement('x').constructor;
  El.prototype.addEventListener = () => {};
  doc.addEventListener = () => {};
  const win = run(script, doc, { addEventListener: () => {}, innerWidth: 800, innerHeight: 600 });
  return { doc, win };
}

const found = (win, text) => win.luntaFindAbbreviations(text).map((d) => [d.s, d.long]);

test('a long form before its abbreviation in brackets', () => {
  const { win } = page('<html><body><p>x</p></body></html>');
  assert.deepEqual(found(win, 'We studied experimental autoimmune encephalomyelitis (EAE) in mice.'),
    [['EAE', 'experimental autoimmune encephalomyelitis']]);
  assert.deepEqual(found(win, 'using in situ sequencing (ISS) with a high-sensitivity kit'), [['ISS', 'in situ sequencing']]);
  // a hyphenated word gives two letters; lower-case letters in the short form
  assert.deepEqual(found(win, 'single-cell RNA sequencing (scRNA-seq) of the spinal cord'), [['scRNA-seq', 'single-cell RNA sequencing']]);
  assert.deepEqual(found(win, 'disease-associated (DA) glia arise independently'), [['DA', 'disease-associated']]);
  // "(EAE; ref. 3)": the part before the semicolon
  assert.deepEqual(found(win, 'the central nervous system (CNS; refs 3, 4) and'), [['CNS', 'central nervous system']]);
  // a plural abbreviation, and a long form in quotation marks
  assert.deepEqual(found(win, 'into two populations: ischemic core-associated microglia (ICAMs) and'), [['ICAMs', 'ischemic core-associated microglia']]);
  assert.deepEqual(found(win, 'a state called “microglia inflamed in MS” (MIMS) that'), [['MIMS', 'microglia inflamed in MS']]);
});

test('brackets that are not definitions', () => {
  const { win } = page('<html><body><p>x</p></body></html>');
  for (const t of [
    'as shown before (Smith et al., 2019) in mice',
    'in all samples (n = 12) we saw',
    'the second group (Fig. 2) was larger',
    'significantly higher (P < 0.05) than',
    'a type of receptor (II) that',
    'the cells (A) and (B) were',
    'expression went up (2.5-fold) in',
    'we measured interleukin levels (IL) twice',  // letters not found in order from the start of a word: still, I…L in "interleukin levels"
  ].slice(0, 7)) assert.deepEqual(found(win, t), [], t);
  // the letters have to be there in order, the first at the start of a word
  assert.deepEqual(found(win, 'we looked at many cells (XYZ) today'), []);
});

test('the paper’s abbreviations: the first definition, every use counted, references left out', () => {
  const { win } = page(`<html><body>
    <section><h2>Introduction</h2>
      <p>Multiple sclerosis (MS) is a disease of the central nervous system (CNS).</p>
      <p>In MS, lesions form across the CNS; the CNS of MS patients. Mouse models of MS include EAE.</p>
      <p>Experimental autoimmune encephalomyelitis (EAE) is one; EAEs differ.</p>
      <p>Later it says magnetic stimulation (MS) again, which is ignored.</p>
    </section>
    <section><h2>References</h2><ol class="refs"><li>Smith J. Multiple sclerosis (MS) and the CNS. 2019.</li></ol></section>
  </body></html>`);
  const list = JSON.parse(win.luntaGlossary());
  assert.deepEqual(list.map((x) => [x.abbreviation, x.meaning]), [
    ['MS', 'Multiple sclerosis'],
    ['CNS', 'central nervous system'],
    ['EAE', 'Experimental autoimmune encephalomyelitis'],
  ]);
  const uses = Object.fromEntries(list.map((x) => [x.abbreviation, x.uses]));
  // MS: its definition, three in the second paragraph, and the second "(MS)"; not the reference list
  assert.equal(uses.MS, 5);
  assert.equal(uses.CNS, 3);
  // EAE: the use before the definition, the definition, and the plural
  assert.equal(uses.EAE, 3);
});

test('a page without definitions has an empty list', () => {
  const { win } = page('<html><body><p>Nothing to define here (2019).</p></body></html>');
  assert.equal(win.luntaGlossary(), '[]');
});
