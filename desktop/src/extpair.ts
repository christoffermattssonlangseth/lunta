// Pairing the browser extension (Windows, Linux), as on the Mac (apple/Mac/ExtensionPairing.swift):
// the code to type in the extension, shown when the extension asks (Pair with Lunta) or from
// Settings › Browser Extension…, and the paired browsers with Unpair. Backend: src-tauri/src/pairing.rs.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { h, fill } from './ui';

interface Shown { code: string; browser: string; expires_in: number }
interface Paired { id: string; browser: string; added: number }

let codeBox: { back: HTMLElement; body: HTMLElement; shown: Shown | null; paired: string | null; until: number; timer?: number } | null = null;

function closeCode() {
  if (!codeBox) return;
  clearInterval(codeBox.timer);
  codeBox.back.remove();
  codeBox = null;
}

function paintCode() {
  if (!codeBox) return;
  const { body, shown, paired } = codeBox;
  if (paired) {
    fill(body,
      h('p', {}, h('strong', { text: `✓ Paired with ${paired}.` })),
      h('p.cite-text', { text: `The Lunta extension in ${paired} can save papers and cite in Google Docs again. Unpair it in Settings › Browser Extension….` }));
    return;
  }
  const left = Math.max(0, Math.round((codeBox.until - Date.now()) / 1000));
  if (!shown || left === 0) {
    fill(body,
      h('p', { text: shown ? 'The code has run out.' : 'No code is shown: it was used, ran out, or was typed wrong too many times.' }),
      h('div', {}, h('button.primary', { text: 'Show a New Code', onclick: () => showPairingCode() })));
    return;
  }
  fill(body,
    h('p', { text: shown.browser ? `Type this code in the Lunta extension in ${shown.browser}:` : 'Type this code in the Lunta extension:' }),
    h('p', { style: 'font: 600 40px/1.2 ui-monospace, Menlo, Consolas, monospace; text-align: center; margin: 12px 0; user-select: text',
      text: `${shown.code.slice(0, 3)} ${shown.code.slice(3)}` }),
    h('p.cite-text', { style: 'color:var(--dim)', text: `The code works for ${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')} more. Only pair a browser you opened the pairing page in yourself.` }),
    h('p.cite-text', { style: 'color:var(--dim)', text: 'No pairing page open? In the extension’s panel on an article page, click Pair with Lunta.' }));
}

/** The code window (asked by the extension: `shown` is given; from Settings: a code is made). */
export async function showPairingCode(given?: Shown) {
  const shown = given ?? await invoke<Shown>('extension_pair_begin');
  if (!codeBox) {
    const body = h('div.citations-body');
    const back = h('div.modal-back', {},
      h('div.modal', { style: 'width: 420px' },
        h('h3', { text: 'Pair Browser Extension' }),
        body,
        h('div.buttons', {}, h('span', { style: 'flex:1' }), h('button.primary', { text: 'Done', onclick: () => closeCode() }))));
    back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') closeCode(); });
    document.body.append(back);
    codeBox = { back, body, shown: null, paired: null, until: 0 };
    codeBox.timer = window.setInterval(paintCode, 1000);
  }
  codeBox.shown = shown;
  codeBox.paired = null;
  codeBox.until = Date.now() + shown.expires_in * 1000;
  paintCode();
}

// the extension's Pair with Lunta (extension.rs): the code, or "" when it can't be used any more
listen<string>('extension-pairing', (e) => {
  if (!e.payload) { if (codeBox) { codeBox.shown = null; paintCode(); } return; }
  try { showPairingCode(JSON.parse(e.payload) as Shown); } catch { /* not for us */ }
});
listen<string>('extension-paired', (e) => {
  if (e.payload && codeBox) { codeBox.paired = e.payload; paintCode(); }
  onPairedChange();
});

let onPairedChange: () => void = () => {};

/** Settings › Browser Extension…: the paired browsers, Unpair, Pair Browser Extension…. */
export async function browserExtensionDialog() {
  const body = h('div.citations-body');
  const close = () => { onPairedChange = () => {}; back.remove(); };
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.citations', {},
      h('h3', { text: 'Browser Extension' }),
      body,
      h('div.buttons', {},
        h('button', { text: 'Pair Browser Extension…', onclick: () => showPairingCode() }),
        h('span', { style: 'flex:1' }),
        h('button.primary', { text: 'Done', onclick: () => close() }))));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);

  async function refresh() {
    const list = await invoke<Paired[]>('extension_pairings').catch(() => [] as Paired[]);
    fill(body,
      h('p.cite-text', { text: 'The Lunta extension in Chrome, Edge or Firefox saves papers and cites in Google Docs through Lunta on this computer. Each browser pairs once with a code Lunta shows, so other programs and web pages can’t reach your library.' }),
      list.length ? '' : h('p', { style: 'color:var(--dim)', text: 'No browser paired.' }),
      ...list.map((p) => h('div.cite-step', {},
        h('div.cite-text', {}, h('strong', { text: p.browser }), h('div', { style: 'color:var(--dim)', text: `Paired ${new Date(p.added * 1000).toLocaleDateString()}` })),
        h('div.cite-actions', {}, h('button', { text: 'Unpair', onclick: async () => { await invoke('extension_unpair', { id: p.id }); refresh(); } })))));
  }
  onPairedChange = refresh;
  await refresh();
}
