// Export Comments… (ExportComments.swift): the paper's highlights and notes as a document for
// co-reviewers or a supervisor, Markdown or PDF, each with its page and line in the PDF (the
// manuscript's line numbers when it has them), its section or figure, and the note. Made by the
// core on this computer (src-tauri/src/comments.rs); nothing leaves it.
import { invoke } from '@tauri-apps/api/core';
import { save as saveDialog } from '@tauri-apps/plugin-dialog';
import { h, status } from './ui';
import type { Paper } from './api';
import { letterPaper, summaryLine } from './comments-text';

type Preview = { markdown: string; file_name: string; comments: number; not_located: number };

export function exportComments(paper: Paper) {
  // for a manuscript under review: not remembered, chosen each time
  let leaveOut = false;
  let includeBare = localStorage.getItem('commentsIncludeBare') !== '0';
  let group = localStorage.getItem('commentsGroupByColour') === '1';
  let explanations = localStorage.getItem('commentsIncludeExplanations') !== '0';
  let last: Preview | null = null;
  let seq = 0;
  const preview = h('pre.comments-preview', { text: 'Finding each passage in the PDF…' });
  const info = h('p.hint');
  const options = () => ({ leave_out_title: leaveOut, include_bare: includeBare, group_by_colour: group, letter: letterPaper(), include_explanations: explanations });
  const buttons: HTMLButtonElement[] = [];
  const refresh = async () => {
    const n = ++seq;
    buttons.forEach((b) => { b.disabled = true; });
    try {
      const p = await invoke<Preview>('comments_preview', { id: paper.id, options: options() });
      if (n !== seq) return;
      last = p;
      preview.textContent = p.markdown;
      info.textContent = summaryLine(p);
      buttons.forEach((b) => { b.disabled = false; });
    } catch (e) {
      if (n === seq) preview.textContent = String(e);
    }
  };
  const toggle = (label: string, get: () => boolean, set: (v: boolean) => void) =>
    h('label.check', {}, h('input', { type: 'checkbox', checked: get(), onchange: (e: Event) => { set((e.target as HTMLInputElement).checked); refresh(); } }), label);
  const save = async (pdf: boolean) => {
    if (!last) return;
    const ext = pdf ? 'pdf' : 'md';
    const path = await saveDialog({ defaultPath: `${last.file_name}.${ext}`, filters: [{ name: pdf ? 'PDF' : 'Markdown', extensions: [ext] }] });
    if (typeof path !== 'string') return;
    invoke('comments_save', { id: paper.id, options: options(), path, pdf })
      .then(() => status(`Saved ${path.split(/[\\/]/).pop()}.`))
      .catch((e) => status(String(e), 'error'));
  };
  const close = () => back.remove();
  const md = h('button', { type: 'button', text: 'Save Markdown…', onclick: () => save(false) }) as HTMLButtonElement;
  const pdf = h('button.primary', { type: 'button', text: 'Save PDF…', onclick: () => save(true) }) as HTMLButtonElement;
  buttons.push(md, pdf);
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.wide', { role: 'dialog', 'aria-label': 'Export Comments' },
      h('h3', { text: 'Export Comments' }),
      toggle("Leave out the paper's title and authors", () => leaveOut, (v) => { leaveOut = v; }),
      toggle('Include highlights without a note', () => includeBare, (v) => { includeBare = v; localStorage.setItem('commentsIncludeBare', v ? '1' : '0'); }),
      toggle('Include explanations (written by a language model)', () => explanations, (v) => { explanations = v; localStorage.setItem('commentsIncludeExplanations', v ? '1' : '0'); }),
      toggle('Group by color', () => group, (v) => { group = v; localStorage.setItem('commentsGroupByColour', v ? '1' : '0'); }),
      h('p.hint', { text: 'Each highlight with its page and line in the PDF (the manuscript’s line numbers when it has them), its section or figure, and your note. Made on this computer.' }),
      info,
      preview,
      h('div.buttons', {}, h('button', { type: 'button', text: 'Done', onclick: close }), md, pdf)));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);
  pdf.focus();
  refresh();
}
