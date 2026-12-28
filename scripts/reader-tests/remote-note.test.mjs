// A book that points at images on the web, which reading views don't load (core/src/epub.rs
// NO_REMOTE): a quiet line at the top says so (apple/Shared/CloudLibrary.swift, remoteNoteJS).
// The line is drawn by CSS from an attribute, so it adds no text to the page.
// Run: node --test scripts/reader-tests/

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse, run } from './mini-dom.mjs';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const src = readFileSync(join(repo, 'apple/Shared/CloudLibrary.swift'), 'utf8').replace(/\r\n/g, '\n');
const m = src.match(/static let remoteNoteJS = #"""\n([\s\S]*?)\n([ \t]*)"""#/);
assert.ok(m, 'remoteNoteJS literal');
const script = m[1].split('\n').map((l) => l.slice(m[2].length)).join('\n');

function page(html) {
  const doc = parse(html);
  doc.addEventListener = () => {};
  const win = run(script, doc);
  return { doc, win };
}
const text = (doc) => { let t = ''; const w = (n) => { for (const c of n.childNodes) { if (c.nodeType === 3) t += c.data; else w(c); } }; w(doc.body); return t; };

test('images on the web: one quiet line, no text of the page', () => {
  const html = `<html><head></head><body><p>Intro</p>
    <img src="https://example.org/a.png"/><img src="//cdn.example.org/b.png"/>
    <img src="../images/fig1.png"/><img src="data:image/png;base64,AAAA"/>
    <video poster="http://example.org/p.jpg"></video><svg><image href="https://example.org/c.png"></image></svg></body></html>`;
  const { doc, win } = page(html);
  assert.equal(win.luntaRemoteCount(), 4);
  const note = doc.getElementById('lunta-remote-note');
  assert.ok(note, 'the note');
  assert.equal(doc.body.childNodes.find((n) => n.nodeType === 1), note, 'at the top');
  assert.match(note.getAttribute('data-note'), /^4 images from the web aren’t shown/);
  assert.equal(note.childNodes.length, 0, 'no text nodes');
  assert.equal(text(doc).includes('web'), false);
});

test('a book with its images inside (every reading view Lunta makes): no note', () => {
  const { doc, win } = page(`<html><head></head><body><figure><img src="../images/fig1.png"/></figure><a href="https://doi.org/10.1/x">a link</a></body></html>`);
  assert.equal(win.luntaRemoteCount(), 0);
  assert.equal(doc.getElementById('lunta-remote-note'), null);
});

test('one image: said in the singular', () => {
  const { doc } = page(`<html><head></head><body><img src="https://example.org/a.png"/></body></html>`);
  assert.match(doc.getElementById('lunta-remote-note').getAttribute('data-note'), /^One image from the web isn’t shown/);
});
