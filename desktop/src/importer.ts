// Importing a library from Zotero, Mendeley, ReadCube, EndNote… and a folder of PDFs, like the Mac's
// File › Import (apple/Mac/LuntaApp.swift) and the iPhone's + › Import Library (ImportLibrary.swift).
// The work is in Rust (src-tauri/src/importer.rs → core/src/import_source.rs).
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open as openDialog, message } from '@tauri-apps/plugin-dialog';
import { h, fill, status } from './ui';

interface Source { export: string; root: string | null; temporary: string | null; suggested_folder: string; }
interface Summary { added: number; merged: number; pdfs: number; paper_ids: string[]; text: string; }
interface Progress { message: string; done: number; total: number; }
interface ViewsEvent { message: string; done: number; total: number; finished: boolean; }

// An export sent by the file manager can arrive during an import started from the menu.
let importing: Promise<void> | null = null;
function beginImport() {
  let finish!: () => void;
  importing = new Promise<void>((resolve) => { finish = resolve; });
  return () => { importing = null; finish(); };
}

/** The Zotero dialog's progress line, while it is open (the status bar has it otherwise). */
let zoteroLine: HTMLElement | null = null;
let onChange: () => void = () => {};

/** Called after papers came in (the library list reloads). */
export function setImportReload(f: () => void) { onChange = f; }

listen<Progress>('import-progress', (e) => {
  if (zoteroLine?.isConnected) { zoteroLine.textContent = e.payload.message; return; }
  if (importing) status(e.payload.message, 'busy');
});
let viewsReload = 0;
listen<ViewsEvent>('reading-views', (e) => {
  const v = e.payload;
  if (v.finished) { if (v.message) status(v.message); onChange(); return; }
  // in the status bar unless something else is showing its progress there
  if (!importing && !document.querySelector('#status.busy')) status(v.message, 'info', true);
  // the list shows the new reading views now and then
  if (++viewsReload % 10 === 0) onChange();
});

/** A modal with buttons; resolves to the chosen button's key, or null when dismissed. */
function choose(title: string, body: (HTMLElement | string)[], buttons: [string, string, boolean?][]): Promise<string | null> {
  return new Promise((resolve) => {
    const done = (v: string | null) => { back.remove(); resolve(v); };
    const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) done(null); } },
      h('div.modal.wide', {}, h('h3', { text: title }), ...body,
        h('div.buttons', {}, buttons.map(([key, label, primary]) =>
          h(primary ? 'button.primary' : 'button', { type: 'button', text: label, onclick: () => done(key) })))));
    back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') done(null); });
    document.body.append(back);
    (back.querySelector('button.primary') as HTMLElement | null)?.focus();
  });
}

/** Import Library…: what to pick (the export's folder, or a .bib / .ris / ZIP file), then the import. */
export async function importLibrary() {
  if (importing) { status('An import is already running.', 'error'); return; }
  const how = await choose('Import a library', [
    h('p', { text: 'From Zotero, Mendeley, ReadCube Papers, EndNote or JabRef: export the library (or one collection) as BibTeX or RIS.' }),
    h('p.hint', { text: 'In Zotero: File › Export Library…, format BibTeX, tick “Export Files”. Then choose the folder it makes, so the PDFs come too. A ZIP of that folder works as well; the .bib or .ris file alone brings the papers, and the PDFs its paths point to on this computer.' }),
  ], [['cancel', 'Cancel'], ['file', 'Choose a .bib, .ris or ZIP File…'], ['folder', 'Choose the Export Folder…', true]]);
  if (how !== 'file' && how !== 'folder') return;
  const picked = how === 'folder'
    ? await openDialog({ directory: true, title: 'The exported library’s folder' })
    : await openDialog({ title: 'The exported library', filters: [{ name: 'BibTeX, RIS or ZIP', extensions: ['bib', 'bibtex', 'ris', 'txt', 'zip'] }] });
  if (typeof picked === 'string') await importFile(picked);
}

export async function importFile(picked: string) {
  while (importing) await importing;
  const finish = beginImport();
  try { await importExport(picked); } finally { finish(); }
}

async function importExport(picked: string) {
  status(`Opening ${picked.split(/[\\/]/).pop()}…`, 'busy');
  let source: Source;
  try { source = await invoke<Source>('import_open', { path: picked }); }
  catch (e) { status(''); await message(String(e), { title: 'Import Library', kind: 'error' }); return; }
  status('');
  const folder = await askFolder(source.suggested_folder);
  if (folder === null) { invoke('import_discard', { source }).catch(() => {}); return; }
  status(`Importing ${source.export.split(/[\\/]/).pop()}…`, 'busy');
  let summary: Summary;
  try { summary = await invoke<Summary>('import_library', { source, folder: folder || null }); }
  catch (e) { status(`Import failed: ${e}`, 'error'); onChange(); return; }
  status(summary.text, 'info', true);
  onChange();
  const views = summary.paper_ids.length > 0;
  await message(summary.text + (views ? '\n\nReading views are made now in the background; the status bar shows how far it has got.' : ''), { title: 'Import Done' });
  if (views) invoke('make_reading_views', { ids: summary.paper_ids }).catch((e) => status(String(e), 'error'));
}

/** "Put the imported papers in a folder?": the name (empty: none), or null when cancelled. */
function askFolder(suggested: string): Promise<string | null> {
  return new Promise((resolve) => {
    const input = h('input', { type: 'text', value: suggested, placeholder: 'Folder name' }) as HTMLInputElement;
    const done = (v: string | null) => { back.remove(); resolve(v); };
    const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) done(null); } },
      h('form.modal', { onsubmit: (e: Event) => { e.preventDefault(); done(input.value.trim()); } },
        h('h3', { text: 'Put the imported papers in a folder?' }),
        h('p.hint', { text: 'Exports don’t include your folders. To move a collection from Zotero or Mendeley, export it on its own and import it into a folder of the same name.' }),
        input,
        h('div.buttons', {},
          h('button', { type: 'button', text: 'Cancel', onclick: () => done(null) }),
          h('button', { type: 'button', text: 'Import Without Folder', onclick: () => done('') }),
          h('button.primary', { type: 'submit', text: 'Import into Folder' }))));
    back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') done(null); });
    document.body.append(back);
    input.focus(); input.select();
  });
}

/** Import Folder of PDFs…: each PDF goes to the paper it belongs to (by its DOI, else its title). */
export async function importPdfFolder() {
  if (importing) { status('An import is already running.', 'error'); return; }
  const dir = await openDialog({ directory: true, title: 'A folder of PDFs to match to your papers' });
  if (typeof dir !== 'string') return;
  const finish = beginImport();
  status('Matching PDFs…', 'busy');
  try {
    const text = await invoke<string>('import_pdf_folder', { folder: dir });
    finish();
    status(text, 'info', true);
    onChange();
    invoke('make_reading_views', { ids: null }).catch(() => {});
  } catch (e) { finish(); status(`Couldn't match the PDFs: ${e}`, 'error'); }
}

/** Make Missing Reading Views: every paper without one, in the background. */
export async function makeMissingReadingViews() {
  const started = await invoke<boolean>('make_reading_views', { ids: null }).catch((e) => { status(String(e), 'error'); return true; });
  if (!started) status('Reading views are already being made.');
}

// ---- Import › From Zotero…: Zotero's own library, read from its data folder (importer.rs's
// import_zotero → core/src/zotero.rs), like the Mac's File › Import from Zotero… (ZoteroImport.swift)

interface ZoteroFolder { data_dir: string | null; base_attachment_dir: string | null; }
interface ZoteroSummary {
  added: number; matched: number; skipped_deleted: number; skipped_not_papers: number; skipped_removed_in_lunta: number; skipped_protected: number;
  group_items_skipped: number; collections: number; notes: number; highlights: number; page_notes: number;
  annotations_skipped: number; annotations_deferred: number; deferred_papers: string[]; files_attached: number; files_missing: number;
  other_pdfs: string[]; problems: string[]; paper_ids: string[];
}

/** Highlights left for later: made in a Zotero PDF that isn't the paper's PDF in Lunta (as the Mac says it). */
export function deferredLine(n: number, papers: number): string {
  const what = n === 1 ? '1 highlight was' : `${n} highlights were`;
  const whose = papers === 1 ? 'the paper’s PDF' : 'their papers’ PDFs';
  return `${what} made in a Zotero PDF that isn’t ${whose} in Lunta, so they were left for later. Replace the PDF with Zotero’s and import again to bring them.`;
}

/** From Zotero…: the folder found (or chosen), two options, Import; progress; then the report. */
export async function importZotero() {
  if (importing) { status('An import is already running.', 'error'); return; }
  const found = await invoke<ZoteroFolder>('zotero_locate').catch(() => ({ data_dir: null, base_attachment_dir: null } as ZoteroFolder));
  let dataDir = found.data_dir;
  const close = () => { back.remove(); zoteroLine = null; };
  const folderText = h('span.zotero-path', { text: dataDir ?? 'None found' });
  const folderNote = h('p.hint', { text: dataDir ? '' : 'No Zotero library was found in its usual place. Choose the folder with zotero.sqlite in it (Zotero shows it under Settings › Advanced › Files and Folders).' });
  const groups = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const autoTags = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const importButton = h('button.primary', { type: 'button', text: 'Import', disabled: !dataDir, onclick: () => run() }) as HTMLButtonElement;
  const choose = async () => {
    const dir = await openDialog({ directory: true, title: 'Your Zotero folder (the one with zotero.sqlite)', defaultPath: dataDir ?? undefined });
    if (typeof dir !== 'string') return;
    if (await invoke<boolean>('zotero_is_data_dir', { path: dir }).catch(() => false)) {
      dataDir = dir;
      folderText.textContent = dir;
      folderNote.textContent = '';
      importButton.disabled = false;
    } else {
      folderNote.textContent = `“${dir.split(/[\\/]/).pop()}” isn’t a Zotero folder: it has no zotero.sqlite. Zotero shows its folder under Settings › Advanced › Files and Folders (Data Directory Location).`;
    }
  };
  const windows = /windows/i.test(navigator.userAgent);
  const body = h('div.zotero-body', {},
    h('p', { text: 'Papers, collections, tags, notes, PDFs and the highlights you made in Zotero’s reader.' }),
    h('div', {}, h('strong', { text: 'Zotero folder: ' }), folderText, ' ',
      h('button', { type: 'button', text: 'Choose Another Folder…', onclick: choose })),
    folderNote,
    h('label.check', {}, groups, 'Include group libraries'),
    h('p.hint', { text: 'Each group’s papers go into a folder named after the group.' }),
    h('label.check', {}, autoTags, 'Include automatic tags'),
    h('p.hint', { text: 'The keywords Zotero took from the publisher; otherwise only your own tags.' }),
    h('p.hint', { text: 'Lunta reads a copy of your Zotero database. Nothing in Zotero is changed.' }),
    windows ? h('p.hint', { text: 'If Zotero is open, close it first.' }) : null);
  const buttons = h('div.buttons', {}, h('button', { type: 'button', text: 'Cancel', onclick: close }), importButton);
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back && !importing) close(); } },
    h('div.modal.wide', {}, h('h3', { text: 'Import your Zotero library' }), body, buttons));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape' && !importing) close(); });
  document.body.append(back);
  importButton.focus();

  async function run() {
    if (!dataDir || importing) return;
    const finish = beginImport();
    zoteroLine = h('p', { text: 'Reading Zotero’s database…' });
    // the import goes on with the dialog hidden; its progress is then in the status bar
    fill(body, h('div.zotero-progress', {}, h('div.spinner'), zoteroLine),
      h('p.hint', { text: 'You can hide this and go on working; the report appears when the import is done.' }));
    fill(buttons, h('button', { type: 'button', text: 'Hide', onclick: () => { back.remove(); zoteroLine = null; status('Importing from Zotero…', 'busy'); } }));
    let r: ZoteroSummary;
    try {
      r = await invoke<ZoteroSummary>('import_zotero', { dataDir, includeGroups: groups.checked, automaticTags: autoTags.checked });
    } catch (e) {
      finish();
      zoteroLine = null;
      onChange();
      if (back.isConnected) {
        fill(body, h('p', { text: `Couldn’t import from Zotero: ${e}` }));
        fill(buttons, h('button.primary', { type: 'button', text: 'Done', onclick: close }));
      } else status(`Couldn’t import from Zotero: ${e}`, 'error');
      return;
    }
    finish();
    zoteroLine = null;
    status(`Imported from Zotero: ${r.added} papers added, ${r.matched} already in your library.`, 'info', true);
    onChange();
    // shown again if it was hidden
    const hidden = !back.isConnected;
    fill(body, zoteroReport(r));
    fill(buttons, h('button.primary', { type: 'button', text: 'Done', onclick: close }));
    back.querySelector('h3')!.textContent = 'Imported from Zotero';
    if (hidden) document.body.append(back);
    (buttons.querySelector('button') as HTMLElement | null)?.focus();
    // reading views for the papers that came across, in the background (as after Import Library…)
    if (r.paper_ids.length) invoke('make_reading_views', { ids: r.paper_ids }).catch((e) => status(String(e), 'error'));
  }
}

/** The report: the main counts, then what was skipped or missing, and the problems (expandable). */
function zoteroReport(r: ZoteroSummary): HTMLElement {
  const n = (count: number, one: string, many: string) =>
    h('div.zotero-count', {}, h('strong', { text: String(count) }), ' ', count === 1 ? one : many);
  const small = (count: number, text: string) => count > 0 ? h('p.hint', { text: `${count} ${text}` }) : null;
  const list = (items: string[]) => h('ul.zotero-list', {}, items.map((s) => h('li', { text: s })));
  return h('div.zotero-report', {},
    n(r.added, 'paper added', 'papers added'),
    n(r.matched, 'already in your library', 'already in your library'),
    n(r.collections, 'collection', 'collections'),
    n(r.notes + r.page_notes, 'note', 'notes'),
    n(r.highlights, 'highlight', 'highlights'),
    n(r.files_attached, 'PDF attached', 'PDFs attached'),
    small(r.files_missing, 'PDFs Zotero lists aren’t on this computer (not synced from Zotero, or moved)'),
    small(r.annotations_skipped, 'drawings, image annotations and annotations in EPUBs or web snapshots skipped'),
    small(r.skipped_deleted, 'items in Zotero’s trash skipped'),
    small(r.skipped_not_papers, 'standalone notes and files, or items without a title, skipped'),
    small(r.skipped_removed_in_lunta, 'imported before and since deleted in Lunta: not added again'),
    small(r.skipped_protected, 'already in your library, kept away from AI or without online lookups: not added again'),
    small(r.group_items_skipped, 'items in group libraries skipped (Include group libraries to bring them)'),
    r.annotations_deferred ? h('details', {}, h('summary', { text: deferredLine(r.annotations_deferred, r.deferred_papers.length) }), list(r.deferred_papers)) : null,
    r.other_pdfs.length ? h('details', {}, h('summary', { text: `${r.other_pdfs.length} further PDFs not attached (the paper has one)` }), list(r.other_pdfs)) : null,
    r.problems.length ? h('details', {}, h('summary', { text: `${r.problems.length} problems` }), list(r.problems)) : null,
    r.paper_ids.length ? h('p.hint', { text: 'Reading views are made now in the background; the status bar shows how far it has got. Importing again later adds only what is new.' }) : null);
}
