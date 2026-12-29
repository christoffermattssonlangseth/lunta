// The original PDF, shown with PDF.js (bundled from pdfjs-dist, no CDN): pages with a text
// layer, so text can be selected and copied, and found (PDF.js's own find controller, driven by
// the reader's find bar). Highlights are drawn on it, wherever they were made (in the PDF here or
// on the Mac, iPhone or iPad, or in the reading view), as the Apple apps' PDF view draws them: each
// is found in the PDF's text by its quote (pdfhighlights-text.ts), and drawn over its words once
// the page's text layer is there (pages render lazily, and again on zoom). Text selected in the PDF
// is reported (`PdfPages.selection`) for the reader's colour bar, which saves a highlight made in
// the PDF (location "pdf") from pdfSelection(); clicking a highlight is reported (`clicked`).
import 'pdfjs-dist/legacy/web/pdf_viewer.css';
import './pdfhighlights.css';
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url';
import { api } from './api';
import { attachCitations, closeCitation } from './pdfcite';
import { attachPdfHighlights, detachPdfHighlights, type PdfHighlightHooks } from './pdfhighlights';
export { drawnInPdf, pdfGoToPage, pdfSetHighlights, pdfShowHighlight, pdfSelection, pdfClearSelection } from './pdfhighlights';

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
export interface PdfPages extends PdfHighlightHooks {
  ready: () => void; changed: (page: number) => void;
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
  task = pdfjs.getDocument({ data, isEvalSupported: false });
  const d = await task.promise;
  doc = d;
  attachPdfHighlights(viewer, doc, eventBus, pages);
  viewer.setDocument(doc);
  linkService.setDocument(doc, null);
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
  detachPdfHighlights();
  try { viewer?.setDocument(null); } catch { /* not loaded */ }
  task?.destroy?.();
  task = null;
  viewer = null;
  doc = null;
  bus = null;
  findQuery = '';
  findListener = null;
}
