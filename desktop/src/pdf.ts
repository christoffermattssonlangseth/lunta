// The original PDF, shown with PDF.js (bundled from pdfjs-dist, no CDN): pages with a text
// layer, so text can be selected and copied, and found (PDF.js's own find controller, driven by
// the reader's find bar). Highlights are drawn on it, wherever they were made (in the PDF here or
// on the Mac, iPhone or iPad, or in the reading view), as the Apple apps' PDF view draws them: each
// is found in the PDF's text by its quote (pdfhighlights-text.ts), and drawn over its words once
// the page's text layer is there (pages render lazily, and again on zoom). Text selected in the PDF
// is reported (`PdfPages.selection`) for the reader's colour bar, which saves a highlight made in
// the PDF (location "pdf") from pdfSelection(); clicking a highlight is reported (`clicked`).
import 'pdfjs-dist/legacy/web/pdf_viewer.css';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import { api, type Annotation } from './api';
import { attachCitations, closeCitation } from './pdfcite';
import { docText, locate, mergeLines, normalize, pageText, selected, type DocText, type Selected } from './pdfhighlights-text';

let viewer: any = null;
let doc: any = null;
/** The PDF's loading task: destroying it frees the document (PDF.js 6's document has no destroy()). */
let task: any = null;
let bus: any = null;
let findState: any = null;
let findQuery = '';
/** Told the find's progress: matches so far and the current one (-1: none), or null while searching. */
let findListener: ((r: { count: number; index: number } | null) => void) | null = null;

async function lib() {
  const pdfjs: any = await import('pdfjs-dist/legacy/build/pdf.mjs');
  pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;
  (globalThis as any).pdfjsLib = pdfjs;      // pdf_viewer.mjs reads it from here
  const v: any = await import('pdfjs-dist/legacy/web/pdf_viewer.mjs');
  return { pdfjs, v };
}

/** Told when the pages are laid out (`ready`) and when the page shown changes (0 is the first);
 *  `selection`: where the text selected in the PDF is (in the window), null when nothing is;
 *  `clicked`: a highlight was clicked (its id). */
export interface PdfPages {
  ready: () => void; changed: (page: number) => void;
  selection?: (r: { x: number; y: number; w: number; h: number } | null) => void;
  clicked?: (id: string) => void;
}

/** Shows the paper's PDF in `host`; `open` opens another paper (a citation card's Open in Lunta);
 *  `pages` follows its pages (the reading position, reader.ts). */
export async function showPdf(host: HTMLElement, id: string, open: (id: string) => void = () => {}, pages?: PdfPages) {
  const { pdfjs, v } = await lib();
  const data = new Uint8Array(await api.pdfBytes(id));
  const container = document.createElement('div');
  container.className = 'pdf-container';
  const inner = document.createElement('div');
  inner.className = 'pdfViewer';
  container.append(inner);
  host.replaceChildren(container);
  const eventBus = new v.EventBus();
  const linkService = new v.PDFLinkService({ eventBus });
  // the find bar waits for typing to pause already
  const findController = new v.PDFFindController({ eventBus, linkService, delay: 0 });
  viewer = new v.PDFViewer({ container, viewer: inner, eventBus, linkService, findController, textLayerMode: 1, removePageBorders: false });
  bus = eventBus;
  findState = v.FindState;
  const report = (m: { current: number; total: number } | undefined, pending = false) => {
    if (!findListener || !findQuery) return;
    findListener(pending ? null : { count: m?.total || 0, index: (m?.current || 0) - 1 });
  };
  // while the pages are being searched the count can be 0 for a moment: only NOT_FOUND means none
  eventBus.on('updatefindmatchescount', (e: any) => { if (e.matchesCount?.total) report(e.matchesCount); });
  eventBus.on('updatefindcontrolstate', (e: any) =>
    report(e.matchesCount, e.state === findState.PENDING || (e.state !== findState.NOT_FOUND && !e.matchesCount?.total)));
  linkService.setViewer(viewer);
  // a clicked citation: its reference in a card instead of the jump (pdfcite.ts)
  attachCitations({ container, linkService, doc: () => doc, id, open });
  eventBus.on('pagesinit', () => { viewer.currentScaleValue = 'page-width'; pages?.ready(); });
  eventBus.on('pagechanging', (e: any) => { if (typeof e.pageNumber === 'number') pages?.changed(e.pageNumber - 1); });
  // highlights: drawn on a page once its text is laid out (and again after a zoom re-renders it)
  eventBus.on('textlayerrendered', (e: any) => { if (typeof e.pageNumber === 'number') drawPage(e.pageNumber - 1); });
  eventBus.on('pagerendered', (e: any) => {
    const i = typeof e.pageNumber === 'number' ? e.pageNumber - 1 : -1;
    if (i >= 0 && placed.has(i) && !viewer?.getPageView?.(i)?.div?.querySelector(':scope > .lunta-pdf-hl')) drawPage(i);
  });
  hooks = pages ?? null;
  watchSelection(container);
  task = pdfjs.getDocument({ data, isEvalSupported: false });
  const d = await task.promise;
  doc = d;
  viewer.setDocument(doc);
  linkService.setDocument(doc, null);
  texts = loadTexts(d);
  if (import.meta.env.DEV) (window as any).__pdf = { viewer, doc };
}

/** The page shown (0 is the first), or null with no PDF. */
export function pdfPage(): number | null {
  return viewer && doc ? Math.max(0, (viewer.currentPageNumber || 1) - 1) : null;
}

/** How far down the page shown the top of the view is (0 its top, 1 its bottom); 0 when the top
 *  shows the page before it, null with no PDF. */
export function pdfPageY(): number | null {
  const n = pdfPage();
  const div: HTMLElement | undefined = n === null ? undefined : viewer.getPageView?.(n)?.div;
  const box: HTMLElement | null = viewer?.container ?? null;
  if (!div || !box || !div.offsetHeight) return null;
  return Math.min(1, Math.max(0, (box.scrollTop - div.offsetTop) / div.offsetHeight));
}

/** Goes to a page (0 is the first), kept within the document, `y` of the way down it (0 its top). */
export function pdfGoToPage(page: number, y = 0) {
  if (!viewer || !doc) return;
  const n = Math.min(doc.numPages, Math.max(1, Math.floor(page) + 1));
  viewer.currentPageNumber = n;
  const div: HTMLElement | undefined = viewer.getPageView?.(n - 1)?.div;
  const box: HTMLElement | null = viewer.container ?? null;
  if (y > 0.02 && div && box && div.offsetHeight) box.scrollTop = div.offsetTop + Math.min(1, y) * div.offsetHeight;
}

/** The number of pages, 0 with no PDF. */
export function pdfPageCount(): number {
  return doc?.numPages || 0;
}

export function pdfZoom(f: number) {
  if (viewer) viewer.currentScale = Math.min(5, Math.max(0.3, viewer.currentScale * f));
}

/** Finds `query` in the PDF (case and accents ignored), from the page shown; '' clears. */
export function pdfFind(query: string, onUpdate: (r: { count: number; index: number } | null) => void) {
  findListener = onUpdate;
  findQuery = query;
  if (!bus) return;
  if (!query) { bus.dispatch('findbarclose', { source: null }); return; }
  bus.dispatch('find', { source: null, type: '', query, caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: false, matchDiacritics: false });
}

/** The next (or previous) match of the current search. */
export function pdfFindStep(forward: boolean) {
  if (!bus || !findQuery) return;
  bus.dispatch('find', { source: null, type: 'again', query: findQuery, caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: !forward, matchDiacritics: false });
}

export function pdfFindClear() {
  findQuery = '';
  findListener = null;
  bus?.dispatch('findbarclose', { source: null });
}

export function closePdf() {
  closeCitation();
  unwatchSelection?.();
  unwatchSelection = null;
  hooks = null;
  texts = null;
  pageTexts = null;
  marks = [];
  placed = new Map();
  placedAt = new Map();
  showing = null;
  try { viewer?.setDocument(null); } catch { /* not loaded */ }
  task?.destroy?.();
  task = null;
  viewer = null;
  doc = null;
  bus = null;
  findQuery = '';
  findListener = null;
}

// ---- highlights in the PDF ----

let hooks: PdfPages | null = null;
/** Every page's text (pageText()) and the document's, read once per PDF. */
let texts: Promise<{ pages: string[]; doc: DocText }> | null = null;
let pageTexts: string[] | null = null;
/** The highlights shown, and where each is: its parts on each page, by page. */
let marks: Annotation[] = [];
let placed = new Map<number, { a: Annotation; start: number; end: number }[]>();
/** A highlight's first page. */
let placedAt = new Map<string, number>();
/** A highlight to bring into view once its page is drawn (pdfShowHighlight). */
let showing: string | null = null;
let unwatchSelection: (() => void) | null = null;

async function loadTexts(d: any): Promise<{ pages: string[]; doc: DocText }> {
  const pages: string[] = [];
  for (let i = 1; i <= d.numPages; i++) {
    try { pages.push(pageText((await (await d.getPage(i)).getTextContent()).items)); } catch { pages.push(''); }
  }
  return { pages, doc: docText(pages) };
}

/** Is it drawn in the PDF? What the Apple apps' PDF view draws: a passage highlighted or noted,
 *  wherever it was made; not a region marked on a figure, an explanation, a passage of the summary
 *  card, or a note on the whole paper. */
export function drawnInPdf(a: Annotation): boolean {
  return (a.kind === 'Highlight' || a.kind === 'Underline' || a.kind === 'Note')
    && a.location !== 'figure' && a.location !== 'summary' && a.quote.trim() !== '';
}

/** Shows the paper's highlights in the PDF (those drawnInPdf); the ones not found in its text are not drawn. */
export async function pdfSetHighlights(list: Annotation[]) {
  const t = texts, d = doc;
  if (!t || !d) return;
  const { pages, doc: all } = await t;
  if (doc !== d) return;
  pageTexts = pages;
  marks = list.filter(drawnInPdf);
  placed = new Map();
  placedAt = new Map();
  for (const a of marks) {
    const near = a.location === 'pdf' ? parseInt(a.position, 10) : NaN;
    const parts = locate({ quote: a.quote, prefix: a.prefix, suffix: a.suffix, near: Number.isFinite(near) ? near : null }, all);
    for (const p of parts) {
      let l = placed.get(p.page);
      if (!l) placed.set(p.page, l = []);
      l.push({ a, start: p.start, end: p.end });
    }
    if (parts.length) placedAt.set(a.id, parts[0].page);
  }
  for (let i = 0; i < d.numPages; i++) drawPage(i);
}

/** Goes to a highlight in the PDF; false if it isn't found in the PDF's text. */
export function pdfShowHighlight(id: string): boolean {
  const page = placedAt.get(id);
  if (page === undefined) return false;
  showing = id;
  pdfGoToPage(page);
  // already drawn: now, else once its page is (drawPage)
  requestAnimationFrame(() => bringIntoView());
  return true;
}

function bringIntoView() {
  const id = showing;
  const box: HTMLElement | null = viewer?.container ?? null;
  if (!id || !box) return;
  const el = box.querySelector<HTMLElement>(`.lunta-pdf-hl [data-id="${CSS.escape(id)}"]`);
  if (!el) return;
  showing = null;
  el.scrollIntoView({ block: 'center' });
  box.querySelectorAll<HTMLElement>(`.lunta-pdf-hl [data-id="${CSS.escape(id)}"]`).forEach((b) => {
    b.classList.remove('flash'); void b.offsetWidth; b.classList.add('flash');
  });
}

/** The text nodes of a page's text layer and its line breaks (<br>), in order: the layer's text. */
function units(layer: HTMLElement): (Text | HTMLBRElement)[] {
  const out: (Text | HTMLBRElement)[] = [];
  const w = document.createTreeWalker(layer, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  for (let n = w.nextNode(); n; n = w.nextNode()) {
    if (n.nodeType === Node.TEXT_NODE) out.push(n as Text);
    else if ((n as Element).tagName === 'BR') out.push(n as HTMLBRElement);
  }
  return out;
}
const unitText = (u: Text | HTMLBRElement) => (u.nodeType === Node.TEXT_NODE ? (u as Text).data : '\n');
const layerText = (us: (Text | HTMLBRElement)[]) => us.map(unitText).join('');

/** A point in the text layer (a Range's boundary) as an offset in its text. */
function offsetIn(us: (Text | HTMLBRElement)[], node: Node, offset: number): number {
  let n = 0;
  if (node.nodeType === Node.TEXT_NODE) {
    for (const u of us) { if (u === node) return n + offset; n += unitText(u).length; }
    return n;
  }
  const at = document.createRange();
  at.setStart(node, offset);
  for (const u of us) {
    if (at.comparePoint(u, 0) >= 0) break;
    n += unitText(u).length;
  }
  return n;
}

/** [start, end) of a layer's text as a DOM Range over its text nodes. */
function rangeOf(us: (Text | HTMLBRElement)[], start: number, end: number): Range | null {
  let n = 0, s: [Text, number] | null = null, e: [Text, number] | null = null;
  for (const u of us) {
    const len = unitText(u).length;
    if (u.nodeType === Node.TEXT_NODE) {
      if (!s && n + len > start) s = [u as Text, Math.max(0, start - n)];
      if (s && n + len >= end) { e = [u as Text, Math.max(0, end - n)]; break; }
      if (s) e = [u as Text, len];
    }
    n += len;
  }
  if (!s || !e) return null;
  const r = document.createRange();
  r.setStart(s[0], s[1]);
  r.setEnd(e[0], e[1]);
  return r;
}

/** A part found in PDF.js's text of the page found again in its text layer's, if they differ. */
function refind(layer: string, want: string): [number, number] | null {
  const w = normalize(want).norm.toLowerCase(), l = normalize(layer);
  if (!w) return null;
  const at = l.norm.toLowerCase().indexOf(w);
  return at < 0 || l.norm.length !== l.norm.toLowerCase().length ? null : [l.map[at], l.map[at + w.length - 1] + 1];
}

/** Draws a page's highlights (if its text layer is there): boxes over their words, a line at a time,
 *  under the text layer (its text stays selectable), placed as fractions of the page so a zoom
 *  that only scales the page keeps them on their words. */
function drawPage(i: number) {
  const pv = viewer?.getPageView?.(i);
  const pageDiv: HTMLElement | undefined = pv?.div;
  if (!pageDiv) return;
  pageDiv.querySelector(':scope > .lunta-pdf-hl')?.remove();
  const layer: HTMLElement | undefined = pv?.textLayer?.div;
  const items = placed.get(i);
  if (!layer || !items?.length || !layer.isConnected) return;
  const box = layer.getBoundingClientRect();
  if (box.width < 1 || box.height < 1) return;
  const us = units(layer);
  const text = layerText(us);
  if (!text) return;
  const known = pageTexts?.[i];
  const hl = document.createElement('div');
  hl.className = 'lunta-pdf-hl';
  for (const { a, start, end } of items) {
    let s = start, e = end;
    if (known !== undefined && known !== text) {
      const r = refind(text, known.slice(start, end));
      if (!r) continue;
      [s, e] = r;
    }
    const range = rangeOf(us, s, e);
    if (!range) continue;
    const rects = [...range.getClientRects()]
      .filter((r) => r.height < box.height / 4)
      .map((r) => ({ x: r.left - box.left, y: r.top - box.top, w: r.width, h: r.height }));
    const color = ['yellow', 'green', 'blue', 'pink'].includes(a.color) ? a.color : 'yellow';
    for (const b of mergeLines(rects)) {
      const d = document.createElement('div');
      d.className = `c-${color}` + (a.kind === 'Underline' ? ' underline' : '');
      d.dataset.id = a.id;
      d.style.left = `${(100 * b.x) / box.width}%`;
      d.style.top = `${(100 * b.y) / box.height}%`;
      d.style.width = `${(100 * b.w) / box.width}%`;
      d.style.height = `${(100 * b.h) / box.height}%`;
      if (a.note) d.title = a.note;
      hl.append(d);
    }
  }
  if (!hl.childElementCount) return;
  layer.before(hl);
  if (showing) bringIntoView();
}

/** The highlight under a point of the window, if any (the latest made when they overlap). */
function highlightAt(x: number, y: number, target: Element | null): string | null {
  const page = target?.closest('.page');
  if (!page) return null;
  let id: string | null = null, when = -Infinity;
  for (const b of page.querySelectorAll<HTMLElement>(':scope > .lunta-pdf-hl > [data-id]')) {
    const r = b.getBoundingClientRect();
    if (x < r.left || x > r.right || y < r.top - 1 || y > r.bottom + 1) continue;
    const a = marks.find((m) => m.id === b.dataset.id);
    const t = a ? a.created || 0 : 0;
    if (t >= when) { when = t; id = b.dataset.id || null; }
  }
  return id;
}

/** The selection, if it is text in this PDF. */
function pdfRange(): Range | null {
  const box: HTMLElement | null = viewer?.container ?? null;
  const sel = window.getSelection();
  if (!box || !sel || sel.isCollapsed || !sel.rangeCount) return null;
  const r = sel.getRangeAt(0);
  if (!box.contains(r.commonAncestorContainer) || !String(sel).trim()) return null;
  return r;
}

/** Follows the selection in the PDF (`selection`) and clicks on highlights (`clicked`). */
function watchSelection(container: HTMLElement) {
  let frame = 0;
  const report = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      const r = pdfRange();
      if (!r) { hooks?.selection?.(null); return; }
      // the selected words' boxes (not the text layer's end-of-content box, which a selection can take in)
      const rects = [...r.getClientRects()].filter((b) => b.width > 0.5 && b.height > 0.5 && b.height < 200);
      if (!rects.length) { hooks?.selection?.(null); return; }
      const x0 = Math.min(...rects.map((b) => b.left)), y0 = Math.min(...rects.map((b) => b.top));
      const x1 = Math.max(...rects.map((b) => b.right)), y1 = Math.max(...rects.map((b) => b.bottom));
      hooks?.selection?.({ x: x0, y: y0, w: x1 - x0, h: y1 - y0 });
    });
  };
  const changed = () => { if (!pdfRange()) hooks?.selection?.(null); };
  container.addEventListener('mouseup', report);
  container.addEventListener('keyup', (e) => { if (e.shiftKey || e.key === 'Shift') report(); });
  container.addEventListener('scroll', () => { if (pdfRange()) report(); }, { passive: true });
  document.addEventListener('selectionchange', changed);
  container.addEventListener('click', (e) => {
    if (pdfRange() || !hooks?.clicked) return;
    const t = e.target as Element | null;
    if (t?.closest('.annotationLayer a, .annotationLayer section, a')) return;   // a link (a citation: pdfcite.ts)
    const id = highlightAt(e.clientX, e.clientY, t);
    if (id) hooks.clicked(id);
  });
  let over = 0;
  container.addEventListener('mousemove', (e) => {
    if (over) return;
    over = requestAnimationFrame(() => {
      over = 0;
      container.classList.toggle('on-hl', !!highlightAt(e.clientX, e.clientY, e.target as Element | null));
    });
  });
  unwatchSelection = () => { document.removeEventListener('selectionchange', changed); cancelAnimationFrame(frame); };
}

/** The text selected in the PDF as a highlight made there stores it (PDFHighlights.swift selection()):
 *  the quote, a little of the text before and after it, and where it starts in the PDF's text. */
export async function pdfSelection(): Promise<Selected | null> {
  const r = pdfRange();
  const t = texts;
  if (!r || !t || !viewer) return null;
  const known = await t;
  const pages = known.pages.slice();
  let first = -1, last = -1, start = 0, end = 0;
  for (let i = 0; i < pages.length; i++) {
    const layer: HTMLElement | undefined = viewer.getPageView?.(i)?.textLayer?.div;
    if (!layer || !layer.isConnected || !r.intersectsNode(layer)) continue;
    const us = units(layer);
    pages[i] = layerText(us);   // as it is shown (it should be PDF.js's text of the page, as placed)
    if (first < 0) { first = i; start = layer.contains(r.startContainer) ? offsetIn(us, r.startContainer, r.startOffset) : 0; }
    last = i;
    end = layer.contains(r.endContainer) ? offsetIn(us, r.endContainer, r.endOffset) : pages[i].length;
  }
  if (first < 0) return null;
  return selected(pages, first, start, last, end);
}

export function pdfClearSelection() {
  if (pdfRange()) window.getSelection()?.removeAllRanges();
  hooks?.selection?.(null);
}
