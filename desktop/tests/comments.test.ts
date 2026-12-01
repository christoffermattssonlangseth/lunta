// node --test tests/ (Node 22.18+ runs TypeScript as is)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { letterPaper, summaryLine } from '../src/comments-text.ts';

test('paper size by region', () => {
  assert.equal(letterPaper('en-US'), true);
  assert.equal(letterPaper('fr-CA'), true);
  assert.equal(letterPaper('en-GB'), false);
  assert.equal(letterPaper('sv-SE'), false);
  assert.equal(letterPaper('sv'), false);
});

test('the summary line', () => {
  assert.equal(summaryLine({ comments: 1, not_located: 0 }), '1 highlight');
  assert.equal(summaryLine({ comments: 5, not_located: 2 }), '5 highlights · 2 not found in the PDF (shown with their section)');
});
