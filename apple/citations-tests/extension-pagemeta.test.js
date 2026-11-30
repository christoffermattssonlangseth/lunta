// The browser extension's fallback when Lunta can't look a paper up: it saves what the page's tags
// say (extension/content.js, luntaPageMeta). Dates as journals and preprint servers write them, the
// January 1 bioRxiv gives every preprint of a year, and abstract tags with their HTML in them.
const { test } = require('node:test');
const assert = require('node:assert');
const path = require('node:path');

const { isoDate, pickDate, plainText } = require(path.join(__dirname, '..', '..', 'extension', 'content.js'));

test('dates as pages write them', () => {
  for (const [s, d] of [
    ['2021/01/01', '2021-01-01'],
    ['2022-01-12T08:00:00Z', '2022-01-12'],
    ['2022 Jan 12', '2022-01-12'],
    ['2022 Jan', '2022-01'],
    ['May 15, 2023', '2023-05-15'],
    ['15 May 2023', '2023-05-15'],
    ['Sept. 3, 2020', '2020-09-03'],
    ['2019', '2019'],
    ['', ''],
    ['soon', ''],
  ]) assert.strictEqual(isoDate(s), d, s);
});

test("bioRxiv's January 1 gives way to the day the preprint was posted", () => {
  assert.strictEqual(pickDate({ publication: '2021/01/01', date: '2021/06/05', online: '2021/06/05' }), '2021-06-05');
  assert.strictEqual(pickDate({ publication: '2021/01/01', online: '2021/06/07' }), '2021-06-07');
  // a paper that did come out on January 1, with nothing to say otherwise
  assert.strictEqual(pickDate({ publication: '2020/01/01' }), '2020-01-01');
  assert.strictEqual(pickDate({ publication: '2022 Jan 12', date: '2021/12/30' }), '2022-01-12');
  assert.strictEqual(pickDate({ dc: 'May 15, 2023' }), '2023-05-15');
  assert.strictEqual(pickDate({}), '');
});

test('abstract tags with HTML in them are plain text', () => {
  assert.strictEqual(plainText('<p>We map <b>every</b> cell.</p>\n<p>Second.</p>'), 'We map every cell. Second.');
  assert.strictEqual(plainText('&lt;p&gt;Escaped &amp; kept: P&lt;0.001&lt;/p&gt;'), 'Escaped & kept: P<0.001');
  assert.strictEqual(plainText('n < 5 and m > 3'), 'n < 5 and m > 3');
  assert.strictEqual(plainText(''), '');
});
