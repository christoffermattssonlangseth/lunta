import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dropped, launchQueue } from '../src/launch.ts';

test('only one PDF dropped on a paper is an attachment', () => {
  assert.deepEqual(dropped(['A.Pdf'], 'p'), [{ kind: 'file', path: 'A.Pdf', attachTo: 'p' }]);
  assert.deepEqual(dropped(['A.Pdf'], null), [{ kind: 'file', path: 'A.Pdf' }]);
  assert.deepEqual(dropped(['A.bib'], 'p'), [{ kind: 'file', path: 'A.bib' }]);
  assert.deepEqual(dropped(['a.pdf.tmp', 'b.txt'], null), []);
});

test('a mixed drop adds every supported file to the library, even over a paper', () => {
  const paths = ['a.pdf', 'a.BIB', 'b.Ris', 'two words.PDF'];
  assert.deepEqual(dropped([...paths, 'other.txt'], 'p'), paths.map((path) => ({ kind: 'file', path })));
});

test('a second launch waits for the import dialog, and one failure does not stop the rest', async () => {
  const seen: string[] = [];
  let resume!: () => void;
  const dialog = new Promise<void>((resolve) => { resume = resolve; });
  const queue = launchQueue(async (request) => {
    if (request.kind !== 'file') return;
    seen.push(request.path);
    if (request.path === 'a.bib') await dialog;
    if (request.path === 'bad.pdf') throw Error('bad PDF');
  }, (e) => seen.push(String(e)));
  queue(dropped(['a.bib', 'bad.pdf'], null));
  const finished = queue(dropped(['b.ris'], null));
  await Promise.resolve();
  assert.deepEqual(seen, ['a.bib']);
  resume();
  await finished;
  assert.deepEqual(seen, ['a.bib', 'bad.pdf', 'Error: bad PDF', 'b.ris']);
});
