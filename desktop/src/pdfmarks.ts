// Import Highlights from PDF (PDFMarks.swift): highlights and notes made in another app (Acrobat,
// Preview, Mendeley, Zotero's export…) that are in the paper's PDF, read on this computer by the core
// (src-tauri/src/pdfmarks.rs) and shown first, to choose from, never imported unasked: a review
// manuscript's PDF can carry an editor's comments. The chosen ones become the paper's highlights.
import { invoke } from '@tauri-apps/api/core';
import { ask } from '@tauri-apps/plugin-dialog';
import { h, status } from './ui';
import type { Annotation, Paper } from './api';

export type PdfMark = Record<string, unknown> & { key: string };
export type PdfMarkImport = { key: string; kind: string; page: number; author: string; highlight: Annotation };
type Found = { marks: PdfMark[]; offered: PdfMarkImport[] };

const kindName: Record<string, string> = {
  highlight: 'Highlight', underline: 'Underline', strikeout: 'Strikethrough', squiggly: 'Squiggly underline', note: 'Note', text: 'Text box',
};

/** "Page 3 · Underline · Ann · 5 Mar 2021". */
export function markCaption(o: PdfMarkImport): string {
  const parts = [`Page ${o.page + 1}`, kindName[o.kind] || 'Highlight'];
  if (o.author) parts.push(o.author);
  if (o.highlight.created > 0) parts.push(new Date(o.highlight.created).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }));
  return parts.join(' · ');
}

export async function importPdfMarks(p: Paper, done: () => void) {
  const list = h('div.check-list', {}, h('p.hint', { text: 'Reading the PDF…' }));
  const head = h('p.hint');
  const chosen = new Set<string>();
  let found: Found | null = null;
  const importButton = h('button.primary', { type: 'button', text: 'Import', disabled: true }) as HTMLButtonElement;
  // A batch of PDFs waits for this choice before offering the next one's highlights.
  let finish!: () => void;
  const closed = new Promise<void>((resolve) => { finish = resolve; });
  const close = () => { back.remove(); finish(); };
  const sync = () => { importButton.disabled = !chosen.size; importButton.textContent = chosen.size ? `Import ${chosen.size}` : 'Import'; };
  importButton.onclick = async () => {
    if (!found) return;
    try {
      const n = await invoke<number>('import_pdf_marks', { id: p.id, marks: found.marks, chosen: [...chosen] });
      status(n === 1 ? '1 highlight imported' : `${n} highlights imported`);
    } catch (e) { status(String(e), 'error'); }
    close();
    done();
  };
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.check-modal', { role: 'dialog', 'aria-label': 'Import Highlights from PDF' },
      h('h3', { text: 'Import Highlights from PDF' }), head, list,
      h('p.hint', { text: 'Choose the ones to add to the paper’s highlights. They sync to your other devices. The PDF itself isn’t changed.' }),
      h('div.buttons', {}, h('button', { type: 'button', text: 'Cancel', onclick: close }), importButton)));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);
  try {
    found = await invoke<Found>('pdf_marks_to_import', { id: p.id });
    if (!found.offered.length) {
      list.replaceChildren(h('p.hint', { text: found.marks.length ? 'This PDF’s highlights and notes are in Lunta already.' : 'This PDF has no highlights or notes made in another app.' }));
      return closed;
    }
    const n = found.offered.length;
    head.textContent = n === 1 ? '1 highlight or note made in another app' : `${n} highlights and notes made in another app`;
    list.replaceChildren(...found.offered.map((o) => {
      chosen.add(o.key);
      const box = h('input', { type: 'checkbox', checked: true }) as HTMLInputElement;
      box.onchange = () => { if (box.checked) chosen.add(o.key); else chosen.delete(o.key); sync(); };
      const a = o.highlight;
      return h('label.check-item.mark-' + (a.color || 'yellow'), {},
        h('span.check-key', {}, box, a.quote ? h('span', { text: a.quote }) : h('span', { text: a.note })),
        a.quote && a.note ? h('span', { text: a.note }) : null,
        h('span.hint', { text: markCaption(o) }));
    }));
    sync();
  } catch (e) {
    list.replaceChildren(h('p.hint', { text: String(e) }));
  }
  return closed;
}

/** After a PDF is added: when it has highlights or notes from another app not in Lunta yet, says so
 *  and offers Import Highlights… (the review step). */
export async function offerPdfMarks(p: Paper, done: () => void) {
  const n = await invoke<number>('pdf_marks_count', { id: p.id }).catch(() => 0);
  if (!n) return;
  const what = n === 1 ? 'a highlight or note' : `${n} highlights and notes`;
  if (await ask(`This PDF has ${what} made in another app. You can choose which to add to the paper’s highlights.`,
    { title: 'Highlights in the PDF', okLabel: 'Import Highlights…', cancelLabel: 'Not Now' })) {
    await importPdfMarks(p, done);
  }
}
