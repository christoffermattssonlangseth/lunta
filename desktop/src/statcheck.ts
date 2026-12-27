// Check Statistics (CheckStatistics.swift): the p-values a paper reports, recomputed from their test
// statistics as statcheck does (t, F, χ², r and z in APA style; two-tailed; rounding allowed), by the
// core on this computer (src-tauri/src/statcheck.rs). Choosing a result finds it in the reading view.
import { invoke } from '@tauri-apps/api/core';
import { h } from './ui';
import type { Paper } from './api';

export type StatVerdict = 'consistent' | 'consistent_one_tailed' | 'inconsistent' | 'decision_error';
export type StatResult = { text: string; offset: number; computed_p: number; verdict: StatVerdict };

export const verdictName: Record<StatVerdict, string> = {
  consistent: 'Consistent', consistent_one_tailed: 'Consistent if one-tailed', inconsistent: 'Inconsistent', decision_error: 'Decision error',
};

/** "p = .036", "p < .001" as APA writes them. */
export function pLabel(p: number): string {
  return p < 0.001 ? 'p < .001' : `p = ${p.toFixed(3).replace(/^0/, '')}`;
}

/** "3 results, 1 inconsistent, 1 decision error". */
export function statSummary(all: StatResult[]): string {
  const bad = all.filter((r) => r.verdict === 'inconsistent').length;
  const errors = all.filter((r) => r.verdict === 'decision_error').length;
  let s = all.length === 1 ? '1 result' : `${all.length} results`;
  if (!bad && !errors) return s + ', all consistent';
  if (bad) s += `, ${bad} inconsistent`;
  if (errors) s += errors === 1 ? ', 1 decision error' : `, ${errors} decision errors`;
  return s;
}

export async function checkStatistics(p: Paper, show: (id: string, find: string) => void) {
  const list = h('div.check-list', {}, h('p.hint', { text: 'Checking…' }));
  const head = h('p.hint');
  const close = () => back.remove();
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.check-modal', { role: 'dialog', 'aria-label': 'Check Statistics' },
      h('h3', { text: 'Check Statistics' }), head, list,
      h('p.hint', { text: 'Each p-value recomputed from its test statistic (two-tailed for t, r and z), allowing for the rounding of both. A decision error is an inconsistency that changes significance at .05. Tables, and mistakes in the reading view’s text (a lost minus sign), can mislead: check against the PDF.' }),
      h('div.buttons', {}, h('button.primary', { type: 'button', text: 'Done', onclick: close }))));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);
  try {
    const results = await invoke<StatResult[]>('check_statistics', { id: p.id });
    if (!results.length) {
      list.replaceChildren(h('p.hint', { text: 'No results written as t(df) = x, F(df1, df2) = x, χ²(df) = x, r(df) = x or z = x with a p-value were found in the paper’s text.' }));
      return;
    }
    head.textContent = statSummary(results);
    list.replaceChildren(...results.map((r) => h('div.check-item.stat-' + r.verdict.replace(/_/g, '-'), {
      role: 'button', tabindex: '0', title: 'Show in the paper',
      onclick: () => { close(); show(p.id, r.text.replace(/\s+/g, ' ')); },
    },
      h('span.check-key', {}, h('span.badge' + (r.verdict === 'decision_error' ? '.flag-red' : r.verdict === 'inconsistent' ? '.flag-orange' : ''), { text: verdictName[r.verdict] }),
        r.text.replace(/\s+/g, ' ')),
      h('span.hint', { text: `recomputed ${pLabel(r.computed_p)}` }))));
  } catch (e) {
    list.replaceChildren(h('p.hint', { text: String(e) }));
  }
}
