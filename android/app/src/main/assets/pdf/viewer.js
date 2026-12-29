// Only the bundled viewer and the one open paper are served by PdfWeb.kt.
const post = (name, value) => LuntaNative.post(name, JSON.stringify(value));

async function openPdf() {
  const pdfjs = await import('./pdfjs/legacy/build/pdf.min.mjs');
  pdfjs.GlobalWorkerOptions.workerSrc = new URL('./pdfjs/legacy/build/pdf.worker.min.mjs', import.meta.url).href;
  globalThis.pdfjsLib = pdfjs;
  const { EventBus, PDFLinkService, PDFViewer } = await import('./pdfjs/legacy/web/pdf_viewer.mjs');
  const hl = await import('./pdfhighlights.js');
  const container = document.querySelector('.pdf-container');
  const eventBus = new EventBus();
  const linkService = new PDFLinkService({ eventBus });
  const viewer = new PDFViewer({
    container, viewer: container.firstElementChild, eventBus, linkService,
    textLayerMode: 1, removePageBorders: true, annotationMode: pdfjs.AnnotationMode.ENABLE,
    maxCanvasPixels: 8 * 1024 * 1024,
  });
  const response = await fetch('/paper/current.pdf');
  if (!response.ok) throw new Error('Missing PDF');
  const data = new Uint8Array(await response.arrayBuffer());
  const task = pdfjs.getDocument({
    data, isEvalSupported: false,
    cMapUrl: new URL('./pdfjs/cmaps/', import.meta.url).href, cMapPacked: true,
    standardFontDataUrl: new URL('./pdfjs/standard_fonts/', import.meta.url).href,
    wasmUrl: new URL('./pdfjs/wasm/', import.meta.url).href,
  });
  const doc = await task.promise;
  linkService.externalLinkEnabled = false;
  linkService.setViewer(viewer);
  linkService.setDocument(doc, null);
  hl.attachPdfHighlights(viewer, doc, eventBus, {
    clicked: id => post('clicked', id),
    selectionActive: active => post('selection', active),
  });

  // Like the bitmap reader, save the page at the top even if the next one is more visible.
  const pageDiv = i => viewer.getPageView(i).div;
  function position() {
    const top = container.scrollTop;
    let lo = 0, hi = doc.numPages;
    while (lo + 1 < hi) {
      const mid = Math.floor((lo + hi) / 2);
      if (pageDiv(mid).offsetTop <= top) lo = mid;
      else hi = mid;
    }
    const div = pageDiv(lo);
    return { page: lo, y: Math.min(1, Math.max(0, (top - div.offsetTop) / (div.offsetHeight || 1))) };
  }
  function goTo(page, y) {
    const div = pageDiv(page);
    container.scrollTop = div.offsetTop + div.offsetHeight * y;
    post('position', position());
  }
  let zoom = 1;
  function fit(factor) {
    const { page, y } = position();
    zoom = factor;
    viewer.currentScaleValue = 'page-width';
    if (zoom !== 1) viewer.currentScale *= zoom;
    goTo(page, y);
  }

  window.luntaPdf = {
    goTo, zoom: fit,
    highlights: list => hl.pdfSetHighlights(list),
    async selection() {
      try { post('passage', await hl.pdfSelection()); }
      catch { post('passage', null); }
    },
    clear: hl.pdfClearSelection,
  };
  eventBus.on('pagesinit', () => { viewer.currentScaleValue = 'page-width'; });
  let ready = false;
  eventBus.on('pagerendered', e => {
    if (e.error) { post('failed', true); return; }
    if (ready || e.cssTransform) return;
    ready = true;
    post('ready', doc.numPages);
    container.addEventListener('scroll', () => post('position', position()), { passive: true });
    window.addEventListener('resize', () => fit(zoom));
  });
  viewer.setDocument(doc);
}

openPdf().catch(() => post('failed', true));
