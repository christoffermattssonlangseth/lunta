// Citations & Similar Papers (apple/Shared/ConnectedPapers.swift): a paper's citing works, its references
// and similar papers on OpenAlex (src-tauri/src/connected.rs, lunta_core::connected), each row saying
// whether it is in the library (Open) or adding it (Add). Find Missing Papers… is a folder's: what its
// papers cite, or are cited by, that it lacks. OpenAlex is asked only when the dialog opens.
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import { ask } from '@tauri-apps/plugin-dialog';
import { h, status, authorsShort } from './ui';
import { api, type Paper } from './api';
import { openCitationMap, canMap } from './citationmap';

export type ConnectedHit = {
  title: string; authors: string[]; year: string; journal: string; doi: string; pmid: string;
  cited_by: number; open_access: boolean; in_library: string | null;
  cited_by_these?: number; cites_these?: number;
};
export type Connections = {
  openalex: string; cited_by_count: number; references_count: number;
  cited_by: ConnectedHit[]; references: ConnectedHit[]; similar: ConnectedHit[]; problem: string | null;
};
type List = 'cited_by' | 'references' | 'similar';
const NAMES: Record<List, string> = { cited_by: 'Cited By', references: 'References', similar: 'Similar' };

let hooks: { openPaper: (id: string) => void; libraryChanged: () => void; follow: (doi: string) => void } | null = null;
export function setConnectedHooks(h: typeof hooks) { hooks = h; }
/** The hooks main.ts set (the Citation Map opens and adds papers through them too). */
export const connectedHooks = () => hooks;

/** Whether OpenAlex can be asked about the paper (by DOI, PubMed ID or arXiv id). */
export const canConnect = (p: Paper) => !!(p.meta.doi || p.meta.pmid || p.meta.arxiv);

/** The tab's title with its count: "Cited By 212". */
export function tabTitle(c: Connections | null, l: List): string {
  if (!c || !c.openalex) return NAMES[l];
  const n = l === 'cited_by' ? c.cited_by_count : l === 'references' ? Math.max(c.references_count, c.references.length) : c.similar.length;
  return n ? `${NAMES[l]} ${n}` : NAMES[l];
}

/** The references not in the library that can be added (they have a DOI or PubMed ID). */
export function missing(hits: ConnectedHit[]): ConnectedHit[] {
  return hits.filter((x) => !x.in_library && (x.doi || x.pmid));
}

export function modal(title: string, body: HTMLElement, foot: HTMLElement): { back: HTMLElement; close: () => void } {
  const close = () => back.remove();
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.connected-modal', { role: 'dialog', 'aria-label': title },
      h('h3', { text: title }), body, foot,
      h('div.buttons', {}, h('button.primary', { type: 'button', text: 'Done', onclick: close }))));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);
  return { back, close };
}

/** One paper: title, authors · journal · year, and Open (in the library) or Add. `onAdded`: after adding. */
function row(x: ConnectedHit, close: () => void, onAdded?: (id: string) => Promise<void>): HTMLElement {
  const line = [authorsShort(x.authors), x.journal, x.year].filter(Boolean).join(' · ');
  const pills = [x.open_access ? 'Open access' : '', x.cited_by ? `Cited ${x.cited_by}` : '',
    x.cited_by_these ? `Cited by ${x.cited_by_these} of its papers` : '', x.cites_these ? `cites ${x.cites_these}` : ''].filter(Boolean).join(' · ');
  const action = (): HTMLElement => {
    if (x.in_library) {
      return h('button', { text: onAdded ? 'Put in Folder' : 'Open', onclick: async () => {
        if (onAdded) { await onAdded(x.in_library!); b.replaceWith(h('span.hint', { text: 'In folder' })); return; }
        close(); hooks?.openPaper(x.in_library!);
      } });
    }
    const input = x.doi || x.pmid;
    if (!input) return h('span.hint', { text: 'No DOI' });
    const add: HTMLElement = h('button', { text: 'Add', onclick: async () => {
      (add as HTMLButtonElement).disabled = true; add.textContent = 'Adding…';
      try {
        const r = await api.addPaper(input);
        x.in_library = r.paper.id;
        if (onAdded) await onAdded(r.paper.id);
        add.replaceWith(h('span.hint', { text: onAdded ? 'In folder' : 'Added' }));
        hooks?.libraryChanged();
      } catch (e) { (add as HTMLButtonElement).disabled = false; add.textContent = 'Add'; status(String(e), 'error'); }
    } });
    return add;
  };
  const b = action();
  return h('div.connected-row', {},
    h('div.connected-text', {}, h('div.connected-title', { text: x.title }), h('div.hint', { text: line }), pills ? h('div.hint', { text: pills }) : null),
    b);
}

/** Citations & Similar Papers… for a library paper. */
export async function openConnected(p: Paper, start: List = 'cited_by') {
  let c: Connections | null = null;
  let list: List = start;
  const tabs = h('div.connected-tabs');
  const body = h('div.connected-list', {}, h('p.hint', { text: 'Asking OpenAlex…' }));
  const foot = h('div.connected-foot');
  const { close } = modal('Citations & Similar Papers', h('div', {}, tabs, body), foot);

  const draw = () => {
    tabs.replaceChildren(...(Object.keys(NAMES) as List[]).map((l) =>
      h('button' + (l === list ? '.primary' : ''), { type: 'button', text: tabTitle(c, l), onclick: () => { list = l; draw(); } })),
      // the same connections drawn as a map (citationmap.ts); OpenAlex's answer is kept for the session
      ...(canMap(p) ? [h('div.spacer'), h('button', { type: 'button', text: 'Show Map', title: 'Citation Map: these connections drawn as a map', onclick: () => { close(); openCitationMap(p); } })] : []));
    if (!c) return;
    if (!c.openalex) { body.replaceChildren(h('p.hint', { text: 'OpenAlex doesn’t have this paper yet.' })); foot.replaceChildren(); return; }
    const hits = c[list];
    const head: (HTMLElement | null)[] = [];
    if (list === 'references' && hits.length) {
      const todo = missing(hits);
      head.push(h('div.connected-row', {}, h('span.hint', { text: `${hits.length - hits.filter((x) => !x.in_library).length} of ${hits.length} in your library` }),
        todo.length ? h('button', { text: `Add All Missing (${todo.length})`, onclick: async (e: Event) => {
          if (todo.length > 5 && !(await ask(`Add ${todo.length} references to your library?`, { title: 'Add All Missing', kind: 'info' }))) return;
          (e.target as HTMLButtonElement).disabled = true;
          for (const x of todo) {
            try { const r = await api.addPaper(x.doi || x.pmid); x.in_library = r.paper.id; } catch (err) { status(String(err), 'error'); }
          }
          hooks?.libraryChanged(); draw();
        } }) : null));
    }
    const empty = { cited_by: 'OpenAlex knows of no papers citing this one yet.', references: 'OpenAlex has no references for this paper.', similar: 'OpenAlex lists no similar papers for this one.' }[list];
    body.replaceChildren(...head.filter(Boolean) as HTMLElement[], ...(hits.length ? hits.map((x) => row(x, close)) : [h('p.hint', { text: empty })]));
    const notes: string[] = [];
    if (list === 'cited_by' && c.cited_by_count > c.cited_by.length) notes.push(`The ${c.cited_by.length} most cited of ${c.cited_by_count} papers citing it.`);
    if (list === 'references' && c.references_count > c.references.length) notes.push(`The ${c.references.length} of its ${c.references_count} references that OpenAlex has details for.`);
    if (c.problem) notes.push(c.problem);
    const id = c.openalex;
    foot.replaceChildren(...notes.map((n) => h('p.hint', { text: n })),
      h('p.hint', {}, h('a', { href: '#', text: 'See it on OpenAlex', onclick: (e: Event) => { e.preventDefault(); openUrl(`https://openalex.org/works/${id}`); } }),
        p.meta.doi ? ' · ' : '', p.meta.doi ? h('a', { href: '#', text: 'Follow (new papers citing it come to New for You)', onclick: (e: Event) => { e.preventDefault(); hooks?.follow(p.meta.doi); } }) : null));
  };
  draw();
  try { c = await invoke<Connections>('paper_connections', { id: p.id, refresh: false }); }
  catch (e) { body.replaceChildren(h('p.hint', { text: `OpenAlex couldn’t be reached: ${e}` })); return; }
  draw();
}

/** Find Missing Papers… for a folder: added papers go into it. */
export async function openMissing(folder: { id: string; name: string }) {
  const body = h('div.connected-list', {}, h('p.hint', { text: 'Asking OpenAlex about the folder’s papers…' }));
  const foot = h('div.connected-foot', {}, h('p.hint', { text: 'Sends the DOIs of the folder’s papers to OpenAlex, the open catalogue of scholarly papers.' }));
  const { close } = modal(`Missing from “${folder.name}”`, body, foot);
  try {
    const m = await invoke<{ papers: number; missing: ConnectedHit[]; problem: string | null }>('collection_missing', { folder: folder.id });
    if (!m.papers) { body.replaceChildren(h('p.hint', { text: 'None of the folder’s papers have a DOI OpenAlex knows.' })); return; }
    const put = async (id: string) => { await api.setMembership(folder.id, id, true); hooks?.libraryChanged(); };
    body.replaceChildren(...(m.missing.length ? m.missing.map((x) => row(x, close, put)) : [h('p.hint', { text: 'Nothing its papers share is missing from it.' })]));
    foot.replaceChildren(h('p.hint', { text: `Papers that several of its ${m.papers} papers cite or that cite them, ranked by how many they share and how close they are to the folder.` }),
      m.problem ? h('p.hint', { text: m.problem }) : '');
  } catch (e) {
    body.replaceChildren(h('p.hint', { text: `OpenAlex couldn’t be reached: ${e}` }));
  }
}
