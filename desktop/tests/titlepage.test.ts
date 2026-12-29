// node --test tests/ (Node 22.18+ runs TypeScript as is)
// The title page's details (src/titlepage.ts): what the reader gives luntaTitlePage.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { titlePageArg, titlePageJS } from '../src/titlepage.ts';

const meta = { title: '  A corrected title ', authors: [' Ann Author', '', '  ', 'Ben Author'], journal: 'J Things', date: '2024-03', doi: ' 10.1/x ' };

test('the argument is a JS string holding the details as JSON', () => {
  const arg = titlePageArg(meta);
  const inner = JSON.parse(arg);   // a string literal
  assert.equal(typeof inner, 'string');
  assert.deepEqual(JSON.parse(inner), { authors: ['Ann Author', 'Ben Author'], date: '2024-03', doi: '10.1/x', journal: 'J Things', title: 'A corrected title' });
});

test('empty fields stay in as "" (the page keeps what is written for them)', () => {
  const d = JSON.parse(JSON.parse(titlePageArg({ title: '', authors: [], journal: '', date: '', doi: '' })));
  assert.deepEqual(d, { authors: [], date: '', doi: '', journal: '', title: '' });
});

test('quotes, backslashes and line breaks in a title are safe in the line run in the page', () => {
  const js = titlePageJS({ ...meta, title: 'It\'s "x" \\ y\n</script>' });
  assert.match(js, /^window\.luntaTitlePage && luntaTitlePage\(".*"\)$/s);
  let got: unknown = null;
  // run it as the page would, with a stand-in for the page script
  new Function('window', 'luntaTitlePage', js)({ luntaTitlePage: true }, (s: string) => { got = JSON.parse(s); });
  assert.equal((got as { title: string }).title, 'It\'s "x" \\ y\n</script>');
});
