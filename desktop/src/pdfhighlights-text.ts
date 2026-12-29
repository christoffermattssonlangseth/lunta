// The text side of highlighting in the PDF (pdf.ts): finding a highlight's passage in the PDF's
// text, and what a selection in the PDF stores. Mirrors the Apple apps (apple/Shared/PDFPlacement.swift
// PDFTextPlacer, PDFHighlights.swift selection()), so a highlight made on one shows on the others.
// No imports and no DOM: node --test runs it as it is (tests/pdfhighlights.test.ts).
//
// A page's text is PDF.js's text content as its text layer shows it: each item's string, and "\n"
// after an item that ends a line (`hasEOL`). See pageText().

/** A highlight's passage, as an Annotation stores it. `near`: where it was made in the PDF (its
 *  `position`), only for one made in the PDF; the reading view counts another text. */
export interface Passage { quote: string; prefix?: string; suffix?: string; near?: number | null }

/** A part of a passage on one page: [start, end) in that page's text. */
export interface Part { page: number; start: number; end: number }

/** What a highlight made in the PDF stores (api.ts Annotation's quote, prefix, suffix, position). */
export interface Selected { quote: string; prefix: string; suffix: string; start: number }

/** A page's text from PDF.js's getTextContent() items (marked-content items have no `str`). */
export function pageText(items: readonly any[]): string {
  let s = '';
  for (const it of items) {
    if (!it || typeof it.str !== 'string') continue;
    s += it.str;
    if (it.hasEOL) s += '\n';
  }
  return s;
}

const LIGATURES: Record<number, string> = { 0xfb00: 'ff', 0xfb01: 'fi', 0xfb02: 'fl', 0xfb03: 'ffi', 0xfb04: 'ffl' };
const FOLD: Record<number, number> = {
  0x00b5: 0x03bc, 0x2018: 39, 0x2019: 39, 0x201c: 34, 0x201d: 34,
  0x2010: 45, 0x2011: 45, 0x2012: 45, 0x2013: 45, 0x2014: 45, 0x2212: 45,
};
const isSpace = (c: number) => c === 32 || c === 9 || c === 10 || c === 13 || c === 0xa0 || c === 0x2028;
const isLower = (ch: string) => /\p{Ll}/u.test(ch);

/** The text with all whitespace left out, a word broken across lines ("tran-\nscription") joined,
 *  ligatures spelled out and look-alike characters folded (PDFTextPlacer.normalize). `map` gives,
 *  for each UTF-16 unit of the result, its index in `s`. */
export function normalize(s: string): { norm: string; map: number[] } {
  const out: string[] = [];
  const map: number[] = [];
  const n = s.length;
  let i = 0;
  while (i < n) {
    const c = s.charCodeAt(i);
    if (c === 0x2d || c === 0xad) {   // a hyphen at the end of a line followed by a lowercase letter
      let j = i + 1, newline = false;
      while (j < n && isSpace(s.charCodeAt(j))) { if (s.charCodeAt(j) === 10 || s.charCodeAt(j) === 13) newline = true; j++; }
      if (newline && j < n && isLower(s[j])) { i = j; continue; }
    }
    if (isSpace(c) || c === 0x200b) { i++; continue; }
    const lig = LIGATURES[c];
    if (lig) for (const u of lig) { out.push(u); map.push(i); }
    else { out.push(String.fromCharCode(FOLD[c] ?? c)); map.push(i); }
    i++;
  }
  return { norm: out.join(''), map };
}

/** Lowercase, one unit for one (so indexes still hold). */
function lower(s: string): string {
  let o = '';
  for (const ch of s) {
    if (ch.length !== 1) { o += ch; continue; }
    const l = ch.toLowerCase();
    o += l.length === 1 ? l : ch;
  }
  return o;
}

/** Stored readably (spaces kept), with words broken across lines joined (selection()'s clean). */
export function clean(s: string): string {
  return s.replace(/[-\u00AD][ \t]*[\r\n]+\s*(?=\p{Ll})/gu, '').replace(/\s+/g, ' ');
}

/** The document's text as the placer searches it: every page normalized, one after the other. */
export interface DocText { pages: string[]; norms: { norm: string; map: number[] }[]; all: string; starts: number[] }

export function docText(pages: string[]): DocText {
  const norms = pages.map(normalize);
  const starts: number[] = [];
  let all = '';
  for (const t of norms) { starts.push(all.length); all += t.norm; }
  return { pages, norms, all: lower(all), starts };
}

/** Where a highlight's passage is (PDFTextPlacer.locate): of the places its quote is, the one whose
 *  text before and after match the highlight's best, then the one nearest where it was made. A quote
 *  that runs over a page break gives a part on each page. Empty: not in this PDF. */
export function locate(a: Passage, d: DocText): Part[] {
  const quote = lower(normalize(a.quote).norm);
  if (quote.length < 3) return [];
  const before = lower(normalize(a.prefix || '').norm).slice(-16);
  const after = lower(normalize(a.suffix || '').norm).slice(0, 16);
  const near = typeof a.near === 'number' && Number.isFinite(a.near) ? a.near : null;
  const all = d.all;
  // a long quote may not match whole (the reading view's text of it, a page's header in the middle): its start
  const candidates = quote.length > 140 ? [quote, quote.slice(0, 100)] : [quote];
  for (const q of candidates) {
    let best: { at: number; len: number; score: number; distance: number } | null = null;
    let from = 0;
    while (from < all.length) {
      const at = all.indexOf(q, from);
      if (at < 0) break;
      let score = 1;
      if (before && all.slice(Math.max(0, at - before.length - 2), at).endsWith(before)) score += 2;
      if (after && q.length === quote.length && all.slice(at + q.length, at + q.length + after.length + 2).startsWith(after)) score += 2;
      const distance = near === null ? 0 : Math.abs(rawOffset(d, at) - near);
      if (!best || score > best.score || (score === best.score && distance < best.distance)) best = { at, len: q.length, score, distance };
      from = at + Math.max(1, q.length);
    }
    if (best) return parts(d, best.at, best.at + best.len);
  }
  return [];
}

/** A range of the whole normalized text as a range of each page's text it covers. */
function parts(d: DocText, lo: number, hi: number): Part[] {
  const out: Part[] = [];
  for (let i = 0; i < d.starts.length; i++) {
    const t = d.norms[i], s = d.starts[i];
    const a = Math.max(lo, s), b = Math.min(hi, s + t.norm.length);
    if (a >= b) continue;
    out.push({ page: i, start: t.map[a - s], end: t.map[b - 1 - s] + 1 });
  }
  return out;
}

/** A place in the whole normalized text as a highlight's `position` counts it: the characters of the
 *  pages before, then the offset on its page. */
function rawOffset(d: DocText, at: number): number {
  let i = 0;
  while (i + 1 < d.starts.length && d.starts[i + 1] <= at) i++;
  let n = 0;
  for (let k = 0; k < i; k++) n += d.pages[k].length;
  const t = d.norms[i];
  return n + (t && at - d.starts[i] < t.map.length ? t.map[at - d.starts[i]] : 0);
}

/** A selection from (`startPage`, `startOffset`) to (`endPage`, `endOffset`) in the pages' text, as a
 *  highlight stores it (selection()): the quote cleaned, up to 40 characters before it on its first
 *  page and after it on its last, and where it starts in the whole document's text. Null: nothing
 *  but whitespace. */
export function selected(pages: string[], startPage: number, startOffset: number, endPage: number, endOffset: number): Selected | null {
  if (startPage > endPage || (startPage === endPage && startOffset >= endOffset)) return null;
  let raw = '';
  for (let p = startPage; p <= endPage; p++) {
    const t = pages[p] ?? '';
    const a = p === startPage ? startOffset : 0, b = p === endPage ? endOffset : t.length;
    raw += t.slice(a, b);
    if (p < endPage && !/\s$/.test(raw)) raw += '\n';   // a page ends a line
  }
  if (!raw.trim()) return null;
  const first = pages[startPage] ?? '', last = pages[endPage] ?? '';
  const prefix = clean(first.slice(Math.max(0, startOffset - 60), startOffset));
  const suffix = clean(last.slice(endOffset, endOffset + 60));
  let start = startOffset;
  for (let p = 0; p < startPage; p++) start += (pages[p] ?? '').length;
  return { quote: clean(raw).trim(), prefix: prefix.slice(-40), suffix: suffix.slice(0, 40), start };
}

/** A box on a page, in any unit. */
export interface Box { x: number; y: number; w: number; h: number }

/** The boxes of a passage's text merged a line at a time (a Range's client rects come a span at a
 *  time, and overlap): boxes that share most of their height and touch or nearly touch are one. */
export function mergeLines(boxes: Box[], gap = 4): Box[] {
  const list = boxes.filter((b) => b.w > 0.5 && b.h > 0.5).sort((a, b) => a.y - b.y || a.x - b.x);
  const out: Box[] = [];
  for (const b of list) {
    const m = out.find((o) => {
      const overlap = Math.min(o.y + o.h, b.y + b.h) - Math.max(o.y, b.y);
      return overlap > 0.5 * Math.min(o.h, b.h) && b.x <= o.x + o.w + gap && o.x <= b.x + b.w + gap;
    });
    if (!m) { out.push({ ...b }); continue; }
    const x0 = Math.min(m.x, b.x), y0 = Math.min(m.y, b.y);
    const x1 = Math.max(m.x + m.w, b.x + b.w), y1 = Math.max(m.y + m.h, b.y + b.h);
    m.x = x0; m.y = y0; m.w = x1 - x0; m.h = y1 - y0;
  }
  return out;
}
