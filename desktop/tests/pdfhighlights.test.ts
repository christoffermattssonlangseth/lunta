// node --test tests/ (Node 22.18+ runs TypeScript as is)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { clean, docText, locate, mergeLines, normalize, pageText, selected } from '../src/pdfhighlights-text.ts';

const slice = (pages: string[], parts: { page: number; start: number; end: number }[]) => parts.map((p) => pages[p.page].slice(p.start, p.end));

test('normalize leaves out whitespace, joins words broken across lines, folds look-alikes', () => {
  assert.equal(normalize('tran-\nscription  factor').norm, 'transcriptionfactor');
  assert.equal(normalize('well-known').norm, 'well-known');            // not at a line's end
  assert.equal(normalize('Smith-\nJones').norm, 'Smith-Jones');         // a capital: a real hyphen
  assert.equal(normalize('\uFB01rst “quoted” 5–6 µm').norm, 'first"quoted"5-6μm');
  const n = normalize('a b\nc');
  assert.deepEqual(n.map, [0, 2, 4]);
});

test('clean keeps spaces, collapses whitespace, joins hyphenated words', () => {
  assert.equal(clean('the tran-\nscription  of\n genes'), 'the transcription of genes');
  assert.equal(clean('Smith-\nJones'), 'Smith- Jones');
});

test('pageText: item strings, a line break after a line', () => {
  assert.equal(pageText([{ str: 'One', hasEOL: true }, { type: 'beginMarkedContent' }, { str: 'two', hasEOL: false }, { str: ' three', hasEOL: true }]), 'One\ntwo three\n');
});

test('locate finds a quote however it is spaced or hyphenated', () => {
  const pages = ['We measured the tran-\nscription of the gene\nin cells.\n'];
  const d = docText(pages);
  const parts = locate({ quote: 'the transcription of the gene' }, d);
  assert.equal(parts.length, 1);
  assert.equal(clean(slice(pages, parts)[0]), 'the transcription of the gene');
  assert.deepEqual(locate({ quote: 'not in it' }, d), []);
  assert.deepEqual(locate({ quote: 'in' }, d), []);   // too short to place
});

test('locate picks the place whose text around it agrees, then the one nearest where it was made', () => {
  const pages = ['Results were large. Results were small. Results were large.'];
  const d = docText(pages);
  // prefix and suffix agree with the second one only
  const p2 = locate({ quote: 'Results were', prefix: 'were large. ', suffix: ' small.' }, d);
  assert.equal(p2[0].start, 20);
  // the same words twice with the same text around them: the one nearest its position
  const p3 = locate({ quote: 'Results were large', near: 40 }, d);
  assert.equal(p3[0].start, 40);
  const p1 = locate({ quote: 'Results were large', near: 2 }, d);
  assert.equal(p1[0].start, 0);
});

test('locate places a quote across a page break as a part on each page', () => {
  const pages = ['Intro text. The effect was\n', 'strongest in mice. More.\n'];
  const parts = locate({ quote: 'The effect was strongest in mice' }, docText(pages));
  assert.deepEqual(parts.map((p) => p.page), [0, 1]);
  assert.deepEqual(slice(pages, parts).map((s) => s.trim()), ['The effect was', 'strongest in mice']);
});

test('a long quote from the reading view that does not match whole is placed by its start', () => {
  const body = 'Alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega. ';
  const pages = [body + 'HEADER 3 ' + body];
  const quote = body + body;   // the reading view's text has no page header in the middle
  const parts = locate({ quote }, docText(pages));
  assert.equal(parts.length, 1);
  assert.equal(parts[0].start, 0);
});

test('selected: a selection as a highlight made in the PDF stores it', () => {
  const pages = ['Page one has some words.\n', 'Before it the selected tran-\nscript, and after it more words here.\n'];
  const a = 'Before it the '.length, b = pages[1].indexOf(', and');
  const s = selected(pages, 1, a, 1, b)!;
  assert.equal(s.quote, 'selected transcript');
  assert.equal(s.prefix, 'Before it the ');
  assert.equal(s.suffix, ', and after it more words here. ');
  assert.equal(s.start, pages[0].length + a);
  // what it stores finds it again
  const parts = locate({ quote: s.quote, prefix: s.prefix, suffix: s.suffix, near: s.start }, docText(pages));
  assert.equal(parts[0].page, 1);
  assert.equal(parts[0].start, a);
  assert.equal(parts[0].end, b);
  // over a page break
  const x = selected(pages, 0, 'Page one has '.length, 1, 'Before'.length)!;
  assert.equal(x.quote, 'some words. Before');
  assert.equal(selected(pages, 0, 3, 0, 3), null);
  assert.equal(selected(['a   \n  b'], 0, 1, 0, 5), null);
  assert.equal(selected(['x'.repeat(100) + 'QUOTE'], 0, 100, 0, 105)!.prefix.length, 40);
});

test('mergeLines makes one box a line', () => {
  const boxes = mergeLines([
    { x: 0, y: 0, w: 50, h: 10 }, { x: 48, y: 1, w: 30, h: 9 }, { x: 10, y: 0, w: 20, h: 10 },   // one line, overlapping
    { x: 0, y: 14, w: 40, h: 10 },                                                                   // the next
    { x: 0, y: 30, w: 0, h: 10 },                                                                    // nothing
  ]);
  assert.deepEqual(boxes, [{ x: 0, y: 0, w: 78, h: 10 }, { x: 0, y: 14, w: 40, h: 10 }]);
});

// ---- with PDF.js: a PDF made here (two pages, a word broken over a line, a sentence over the page break) ----

function makePdf(pages: string[][]): Uint8Array {
  const objs: string[] = [];
  const kids = pages.map((_, i) => `${3 + i * 2} 0 R`).join(' ');
  const font = 3 + pages.length * 2;
  objs[1] = '<< /Type /Catalog /Pages 2 0 R >>';
  objs[2] = `<< /Type /Pages /Kids [${kids}] /Count ${pages.length} >>`;
  pages.forEach((lines, i) => {
    const esc = (t: string) => t.replace(/[\\()]/g, (c) => '\\' + c);
    const stream = `BT /F1 12 Tf 14 TL 72 720 Td ${lines.map((l) => `(${esc(l)}) Tj T*`).join(' ')} ET`;
    objs[3 + i * 2] = `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 ${font} 0 R >> >> /Contents ${4 + i * 2} 0 R >>`;
    objs[4 + i * 2] = `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`;
  });
  objs[font] = '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>';
  let out = '%PDF-1.4\n';
  const offsets: number[] = [];
  for (let i = 1; i < objs.length; i++) { offsets[i] = out.length; out += `${i} 0 obj\n${objs[i]}\nendobj\n`; }
  const xref = out.length;
  out += `xref\n0 ${objs.length}\n0000000000 65535 f \n` + offsets.slice(1).map((o) => `${String(o).padStart(10, '0')} 00000 n \n`).join('');
  out += `trailer\n<< /Size ${objs.length} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return new TextEncoder().encode(out);
}

test('with PDF.js: a highlight made on another device is found in the PDF’s text', async () => {
  const pdfjs: any = await import('pdfjs-dist/legacy/build/pdf.mjs');
  const data = makePdf([
    ['Methods', 'We measured the tran-', 'scription of the gene in', 'cultured cells. The effect was'],
    ['strongest in older mice and', 'weakest in younger ones.'],
  ]);
  const task = pdfjs.getDocument({ data, isEvalSupported: false, verbosity: 0 });
  const d = await task.promise;
  const pages: string[] = [];
  for (let i = 1; i <= d.numPages; i++) pages.push(pageText((await (await d.getPage(i)).getTextContent()).items));
  await task.destroy();
  const all = docText(pages);
  // as the reading view stores it (spaces, the word whole)
  const t = locate({ quote: 'the transcription of the gene', prefix: 'We measured ' }, all);
  assert.equal(t.length, 1);
  assert.equal(clean(slice(pages, t)[0]), 'the transcription of the gene');
  // over the page break
  const b = locate({ quote: 'The effect was strongest in older mice' }, all);
  assert.deepEqual(b.map((p) => p.page), [0, 1]);
  assert.equal(clean(slice(pages, b).join(' ')).trim(), 'The effect was strongest in older mice');
  // made here: what a selection stores places it where it was made
  const s = selected(pages, 1, pages[1].indexOf('older'), 1, pages[1].indexOf(' and'))!;
  assert.equal(s.quote, 'older mice');
  const again = locate({ quote: s.quote, prefix: s.prefix, suffix: s.suffix, near: s.start }, all);
  assert.deepEqual(again, [{ page: 1, start: pages[1].indexOf('older'), end: pages[1].indexOf(' and') }]);
});
