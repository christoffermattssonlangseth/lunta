// The library window: sidebar (places, folders, smart folders, tags), paper list with search and
// sort, and the selected paper's details. Layout and wording follow apple/Mac/LibraryWindow.swift.
import { open as openDialog, save as saveDialog, ask } from '@tauri-apps/plugin-dialog';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { openUrl } from '@tauri-apps/plugin-opener';
import { api, smartApi, type Paper, type Row, type SearchProgress, type Sidebar, type Source, type CiteStyle, type Folder, type TrashedPaper } from './api';
import { editDetails, editSmart, blankSmart } from './editors';
import { setupDrag, type Payload } from './drag';
import { fill, h, $, status, prompt, menu, menuBelow, copy, authorsShort, type MenuItem } from './ui';
import { openReader, readerPaper, closeReader, addingNow, paperChanged, paperMoved } from './reader';
import { startUpdateChecks, checkNow, updatesApi } from './updates';
import { aiSettingsDialog, libraryAskButton, setAskOpener } from './ai';
import { explanationSettings } from './explain';
import { setOpenPaper, voiceDialog } from './listen';
import { showForYou, hideForYou, forYouCount, setForYouHooks, startForYou, watchItems } from './foryou';
import { dropped, launchQueue, type Launch } from './launch';
import { importFile, importLibrary, importPdfFolder, importZotero, makeMissingReadingViews, setImportReload } from './importer';
import { resolveTexCitations } from './texresolve';
import { checkTexCitations } from './claims';
import { loadUpdates, updatesBadge, updatesBanner, checkMenuItems, paperCheckItems, folderCheckItem, setChecksReload, citeWarning, updateChecksDialog } from './checks';
import { openTidy, setTidyReload } from './tidy';
import { outlineDialog, setOutlineOpener } from './outline';
import { citationsDialog } from './citations';
import { browserExtensionDialog } from './extpair';
import { agentsDialog, agentChangesDialog, setAgentUndoReload } from './agents';
import { checkStatistics } from './statcheck';
import { openConnected, openMissing, setConnectedHooks, canConnect } from './connected';
import { openCitationMap, canMap } from './citationmap';
import { importPdfMarks, offerPdfMarks } from './pdfmarks';
import { backupDialog, startSnapshots } from './backup';
import { startDrive, syncLine, cloudMark, paperDriveItems, storageDialog } from './drive';
import { showWelcome, checklistAfterStart } from './welcome';

let source: Source = { kind: 'all' };
let query = '';
let sort = localStorage.getItem('sort') || 'added';
let rows: Row[] = [];
let selected: string | null = null;           // the paper shown in the details pane
let picked = new Set<string>();               // all selected papers (⌘/Ctrl-click, Shift-click)
let anchor: string | null = null;
let side: Sidebar | null = null;
let busy = 0;
/** Recently Deleted (shown when source is 'trash'): rows holds its papers too, for the selection. */
let trash: TrashedPaper[] = [];

// ---- first run ----

async function start() {
  const info = await api.info();
  if (info.opened) return showLibrary();
  $('#welcome').hidden = false;
  // which devices Lunta will be used on, then where the library should be (welcome.ts)
  await showWelcome($('#welcome-card'), info, async () => {
    $('#welcome').hidden = true;
    await showLibrary();
    checklistAfterStart((await api.info()).storage);
  });
}

async function showLibrary() {
  startSnapshots();
  await listen('library-opened', watchSearchProgress);
  watchSearchProgress();
  $('#library').hidden = false;
  $<HTMLSelectElement>('#sort').value = sort;
  await resumeAdds();
  await reload();
  // New for You: the day's papers at the morning time; a paper opened from it shows in All Papers
  setForYouHooks({ badge: renderSidebar, libraryChanged: () => { reload(); }, openPaper: async (id) => {
    source = { kind: 'all' }; clearSearch();
    await reload(); select(id);
  } });
  startForYou();
  // Citations & Similar Papers, Find Missing Papers… (connected.ts)
  setConnectedHooks({ libraryChanged: () => { reload(); }, openPaper: async (id) => {
    source = { kind: 'all' }; clearSearch();
    await reload(); select(id);
  }, follow: (doi) => { watchItems({ meta: { doi, title: '', authors: [] } })[0]?.action(); } });
  // a library in Google Drive: synced through the API in the background; reload when it brought changes
  const synced = () => {
    const id = readerPaper();
    if (id) void paperChanged(id);   // Keep Away from AI may have changed on another device
    reload();
  };
  startDrive(synced);
  // changes synced from other devices (their op logs) show up within ten seconds
  setInterval(async () => { if (await api.refresh().catch(() => false)) synced(); }, 10000);
  startUpdateChecks();
  // Listen before taking the first batch so a launch during startup can't fall between them.
  await listen('launch', takeLaunches);
  await takeLaunches();
}

// ---- loading ----

/** Damaged records in the library's change logs (core log_problems), read again with each reload. */
let logProblems: { log: string; line: number }[] = [];

async function reload() {
  await loadUpdates();   // what the checks found: badges, the details' banner (checks.ts)
  logProblems = await api.logProblems().catch(() => []);
  side = await api.sidebar();
  bibFiles = await api.bibFiles().catch(() => ({}));
  notesFolder = await api.notesFolder().catch(() => null);
  renderSidebar();
  await reloadList();
  scheduleBibUpdate();
  scheduleNotesUpdate();
  void handleRemakes();
}

// Try each request once this session, serially, regardless of the visible folder.
// On failure the request stays in the log for a retry or the Mac's converter.
const attemptedRemakes = new Set<string>();
let remaking: string | null = null;
async function handleRemakes() {
  if (remaking || !side) return;
  const next = Object.entries(side.remakes).find(([, token]) => !attemptedRemakes.has(token));
  if (!next) return;
  const [id, token] = next;
  remaking = id;
  attemptedRemakes.add(token);
  try {
    await api.makeReadingView(id, token);
    await paperChanged(id);
  } catch {
    status('Couldn’t remake a requested reading view here.');
  } finally {
    remaking = null;
    await reload();
  }
}

// ---- the notes folder kept up to date (Keep Notes Folder Updated…: a Markdown file per paper) ----

let notesFolder: string | null = null;
let notesProblem = '';
let notesTimer = 0;

/** Rewrites the notes folder's files a moment after the library changed (only those whose text changed). */
function scheduleNotesUpdate() {
  if (!notesFolder) return;
  clearTimeout(notesTimer);
  notesTimer = window.setTimeout(async () => {
    notesProblem = await api.updateNotesFolder().catch((e) => String(e));
    if (notesProblem) status(`Notes folder: ${notesProblem}`, 'error');
  }, 1500);
}

// a highlight or note saved, changed or deleted in the reader
window.addEventListener('lunta-annotations', () => scheduleNotesUpdate());

function notesItems(): MenuItem[] {
  const choose = async () => {
    const p = await openDialog({ directory: true, title: 'Keep Notes Folder Updated (a Markdown file for each paper, for Obsidian; what you write below “## My notes” is kept)', defaultPath: notesFolder || undefined });
    if (!p || Array.isArray(p)) return;
    try { await api.setNotesFolder(p); status(`Lunta keeps the notes in ${p} updated`); } catch (e) { status(String(e), 'error'); }
    await reload();
  };
  if (!notesFolder) return [{ label: 'Keep Notes Folder Updated…', action: choose }];
  return [
    { label: `Notes folder: ${notesFolder.split(/[\\/]/).pop()}${notesProblem ? ' ⚠' : ''}`, disabled: true, action: () => {} },
    { label: 'Choose Another Notes Folder…', action: choose },
    { label: 'Stop Updating Notes Folder', action: () => after(api.setNotesFolder(null)) },
  ];
}

// ---- .bib files kept up to date (Keep BibTeX File Updated…) ----

let bibFiles: Record<string, string> = {};
let bibProblems: Record<string, string> = {};
let bibTimer = 0;

/** Rewrites the linked .bib files a moment after the library changed (only those whose text changed). */
function scheduleBibUpdate() {
  if (!Object.keys(bibFiles).length) return;
  clearTimeout(bibTimer);
  bibTimer = window.setTimeout(async () => {
    const before = JSON.stringify(bibProblems);
    bibProblems = await api.updateBibFiles().catch((e) => ({ '*': String(e) }));
    if (JSON.stringify(bibProblems) !== before) renderSidebar();
  }, 1500);
}

function bibItems(source: string, name: string): MenuItem[] {
  const path = bibFiles[source];
  const choose = async () => {
    const p = await saveDialog({ title: 'Keep BibTeX File Updated', defaultPath: path || `${name.replace(/[\\/:]/g, '-')}.bib`, filters: [{ name: 'BibTeX', extensions: ['bib'] }] });
    if (!p) return;
    try { await api.setBibFile(source, p); status(`Lunta keeps ${p} updated`); } catch (e) { status(String(e), 'error'); }
    await reload();
  };
  // Resolve Citations in a .tex file (texresolve.ts): the papers go into this folder
  const resolve: MenuItem[] = source === '*' ? [] : [{ label: 'Resolve Citations in a .tex File…', action: () => resolveTex(source) }];
  // a CSL-JSON file for Pandoc and Quarto, with the same keys (kept under "csl:" + source)
  const cslKey = `csl:${source}`;
  const cslPath = bibFiles[cslKey];
  const chooseCsl = async () => {
    const p = await saveDialog({ title: 'Keep CSL-JSON File Updated', defaultPath: cslPath || `${name.replace(/[\\/:]/g, '-')}.json`, filters: [{ name: 'CSL-JSON', extensions: ['json'] }] });
    if (!p) return;
    try { await api.setBibFile(cslKey, p); status(`Lunta keeps ${p} updated`); } catch (e) { status(String(e), 'error'); }
    await reload();
  };
  const csl: MenuItem[] = !cslPath
    ? [{ label: 'Keep CSL-JSON File Updated…', action: chooseCsl }]
    : [
        { label: `CSL-JSON file: ${cslPath.split(/[\\/]/).pop()}`, disabled: true, action: () => {} },
        { label: 'Save CSL-JSON File Elsewhere…', action: chooseCsl },
        { label: 'Stop Updating CSL-JSON File', action: () => after(api.setBibFile(cslKey, null)) },
      ];
  if (!path) return [{ label: 'Keep BibTeX File Updated…', action: choose }, ...csl, ...resolve];
  return [
    ...resolve,
    { label: `BibTeX file: ${path.split(/[\\/]/).pop()}`, disabled: true, action: () => {} },
    { label: 'Save BibTeX File Elsewhere…', action: choose },
    { label: 'Stop Updating BibTeX File', action: () => after(api.setBibFile(source, null)) },
    ...csl,
  ];
}

function resolveTex(folder: string | null) {
  resolveTexCitations(side?.folders || [], Object.keys(bibFiles).filter((k) => !k.startsWith('csl:')), folder, () => { reload(); });
}

/** A sidebar name with a mark when a .bib file is kept for it. */
function bibLabel(name: string, source: string): string {
  const csl = `csl:${source}`;
  if (!bibFiles[source] && !bibFiles[csl]) return name;
  return `${name} ${bibProblems[source] || bibProblems[csl] ? '⚠' : bibFiles[source] ? '·bib' : '·json'}`;
}

const searchInput = $<HTMLInputElement>('#search');
let searchTimer: number | undefined;
let searchProgress: SearchProgress | null = null;
let progressTimer: number | undefined;
let librarySerial = 0;

function clearSearch() {
  clearTimeout(searchTimer);
  searchTimer = undefined;
  query = searchInput.value = '';
  renderSearchProgress();
}

function searchingLibrary() {
  // Recently Deleted filters locally and New for You has its own feed.
  return source.kind !== 'trash' && source.kind !== 'foryou' && !!searchInput.value.trim();
}

function renderSearchProgress() {
  const p = searchProgress;
  const line = $('#search-progress');
  const text = p && searchingLibrary()
    ? `Preparing search… ${p.done.toLocaleString('en-US')} of ${p.total.toLocaleString('en-US')} papers` : '';
  if (line.textContent !== text) line.textContent = text;
}

/** Once per open, including a folder switch or a move to or from Google Drive. */
function watchSearchProgress() {
  const serial = ++librarySerial;
  clearTimeout(progressTimer);
  searchProgress = null;
  renderSearchProgress();
  async function check() {
    const progress = await api.searchProgress().catch(() => undefined);
    if (serial !== librarySerial) return;
    const finished = searchProgress !== null && progress === null;
    searchProgress = progress ?? null;
    renderSearchProgress();
    if (progress) progressTimer = window.setTimeout(check, 1000);
    else if (finished && searchingLibrary() && searchTimer === undefined && !$('#library').hidden) {
      // An edit still being debounced or a return from the reader will reload the list itself.
      await reloadList();
    }
  }
  void check();
}

let listSerial = 0;
async function reloadList() {
  const serial = ++listSerial;
  renderSearchProgress();
  if (source.kind === 'foryou') { rows = []; picked.clear(); selected = null; showForYou(); return; }
  hideForYou();
  let r: Row[];
  if (source.kind === 'trash') {
    trash = await api.trashedPapers().catch((e) => { status(String(e), 'error'); return [] as TrashedPaper[]; });
    // the search field narrows it by title or author
    const q = query.trim().toLowerCase();
    r = trash.filter((t) => !q || t.paper.meta.title.toLowerCase().includes(q) || t.paper.meta.authors.some((a) => a.toLowerCase().includes(q)))
      .map((t) => ({ paper: t.paper, snippet: '' }));
  } else {
    r = await api.list(source, query, sort).catch((e) => { status(String(e), 'error'); return [] as Row[]; });
  }
  if (serial !== listSerial) return;
  rows = r;
  if (selected && !rows.some((x) => x.paper.id === selected)) selected = null;
  picked = new Set([...picked].filter((id) => rows.some((x) => x.paper.id === id)));
  if (selected && !picked.has(selected)) picked = new Set(picked.size ? picked : [selected]);
  renderList();
  renderDetail();
}

async function after(p: Promise<unknown>, reloadAll = true) {
  try { await p; } catch (e) { status(String(e), 'error'); }
  if (reloadAll) await reload(); else await reloadList();
}

// ---- sidebar ----

function same(a: Source, b: Source) { return a.kind === b.kind && (a.id || '') === (b.id || ''); }

function place(label: string, s: Source, count?: number, icon = '', extra: Partial<{ depth: number; onmenu: (e: MouseEvent) => void }> = {}) {
  const item = h('button.place' + (same(s, source) ? '.on' : ''), {
    onclick: () => { source = s; selected = null; picked.clear(); renderSidebar(); reloadList(); },
    oncontextmenu: extra.onmenu ? (e: MouseEvent) => { e.preventDefault(); extra.onmenu!(e); } : undefined,
    'data-folder': s.kind === 'folder' ? s.id : undefined,
    'data-drag': s.kind === 'folder' ? `folder:${s.id}` : undefined,
    'data-drop': s.kind === 'folder' ? `folder:${s.id}` : s.kind === 'tag' ? `tag:${s.id}`
      : s.kind === 'starred' || s.kind === 'must_read' ? s.kind : undefined,
  }, h('span.icon', { text: icon }), h('span.label', { text: label }), count !== undefined ? h('span.count', { text: String(count) }) : null);
  if (extra.depth) item.style.paddingLeft = `${12 + extra.depth * 14}px`;
  return item;
}

function renderSidebar() {
  if (!side) return;
  const s = side;
  const kids = new Map<string | null, Folder[]>();
  for (const f of s.folders) {
    const p = f.parent && s.folders.some((x) => x.id === f.parent) ? f.parent : null;
    kids.set(p, [...(kids.get(p) || []), f]);
  }
  const tree = (parent: string | null, depth: number): HTMLElement[] =>
    (kids.get(parent) || []).flatMap((f) => [
      place(bibLabel(f.name, f.id), { kind: 'folder', id: f.id }, f.paper_count, '▸', { depth, onmenu: (e) => folderMenu(e, f) }),
      ...tree(f.id, depth + 1),
    ]);
  fill($('#sidebar'),
    h('h4', { text: 'Library' }),
    place(bibLabel('All Papers', '*'), { kind: 'all' }, s.all, '📚', { onmenu: (e) => menu(e.clientX, e.clientY, [
      ...bibItems('*', 'All Papers'), ...notesItems(), folderCheckItem(null, 'All Papers'), outlineItem({ kind: 'all' }, 'all papers'),
      { label: 'Back Up & Restore…', action: () => backupDialog(reload) },
    ]) }),
    place('Starred', { kind: 'starred' }, s.starred, '★'),
    place('Must Read', { kind: 'must_read' }, s.must_read, '🔖'),
    place('Unread', { kind: 'unread' }, s.unread, '●'),
    // only while it has papers (or is shown)
    s.trashed || source.kind === 'trash' ? place('Recently Deleted', { kind: 'trash' }, s.trashed, '🗑', { onmenu: (e) => menu(e.clientX, e.clientY, [
      { label: 'Empty Recently Deleted…', danger: true, disabled: !s.trashed, action: () => emptyTrash() },
    ]) }) : null,
    place('New for You', { kind: 'foryou' }, forYouCount() || undefined, '✦'),
    h('h4', { 'data-drop': 'folders-root' }, 'Folders', h('button.mini', { title: 'New folder', text: '＋', onclick: () => newFolder(null) })),
    ...tree(null, 0),
    s.folders.length ? null : h('p.hint', { text: 'No folders yet' }),
    h('h4', {}, 'Smart Folders', h('button.mini', { title: 'New smart folder', text: '＋', onclick: () => newSmart() })),
    ...s.smart.map(([id, name]) => place(name, { kind: 'smart', id }, undefined, '⚙', { onmenu: (e) => smartMenu(e, id, name) })),
    s.tags.length ? h('h4', { text: 'Tags' }) : null,
    ...s.tags.map((t) => place(t, { kind: 'tag', id: t }, undefined, '#', { onmenu: (e) => menu(e.clientX, e.clientY, [outlineItem({ kind: 'tag', id: t }, `the papers tagged “${t}”`)]) })),
    syncLine(),
    logProblemsLine(),
  );
}

/** The sidebar's foot, when the library's change logs have damaged records: what that means, and
 *  Show Details with each one's file and line. Nothing when all is well. */
function logProblemsLine(): HTMLElement | null {
  const n = logProblems.length;
  if (!n) return null;
  const text = `${n === 1 ? '1 damaged record' : `${n} damaged records`} in the library’s change log. Nothing was lost on this device, but changes in them weren’t applied.`;
  const list = h('ul.log-problems-list', { hidden: true }, logProblems.map((p) => h('li', { text: `ops/${p.log}, line ${p.line}` })));
  const toggle = h('button.link', { text: 'Show Details', onclick: () => {
    list.hidden = !list.hidden;
    toggle.textContent = list.hidden ? 'Show Details' : 'Hide Details';
  } });
  return h('div.log-problems', {}, h('p', { text: `⚠︎ ${text}` }), toggle, list);
}

async function newSmart() {
  const id = await editSmart(blankSmart(), side?.tags || [], side?.folders || []);
  if (!id) return;
  source = { kind: 'smart', id }; selected = null; picked.clear();
  await reload();
}

async function smartMenu(e: MouseEvent, id: string, name: string) {
  menu(e.clientX, e.clientY, [
    outlineItem({ kind: 'smart', id }, `“${name}”`),
    '-',
    { label: 'Edit Smart Folder…', action: async () => {
      const f = (await smartApi.list()).find((x) => x.id === id);
      if (f && await editSmart(f, side?.tags || [], side?.folders || [])) reload();
    } },
    { label: 'Delete Smart Folder', danger: true, action: async () => {
      if (!(await ask(`Delete the smart folder “${name}”? The papers stay in the library.`, { title: 'Delete Smart Folder', kind: 'warning' }))) return;
      if (same(source, { kind: 'smart', id })) source = { kind: 'all' };
      after(smartApi.remove(id));
    } },
  ]);
}

async function newFolder(parent: string | null) {
  const name = await prompt(parent ? 'New subfolder' : 'New folder', '', 'Name', 'Create');
  if (name) after(api.createFolder(name, parent));
}

/** Outline from Highlights… for a place in the sidebar (tidy.ts, outline.ts): its papers' highlights. */
function outlineItem(s: Source, what: string): MenuItem {
  return { label: 'Outline from Highlights…', action: async () => {
    const r = await api.list(s, '', 'added').catch((e) => { status(String(e), 'error'); return null; });
    if (r) outlineDialog(r.map((x) => x.paper.id), what);
  } };
}

function folderMenu(e: MouseEvent, f: Folder) {
  const items: MenuItem[] = [
    { label: 'New Subfolder…', action: () => newFolder(f.id) },
    { label: 'Rename…', action: async () => { const n = await prompt('Rename folder', f.name, '', 'Rename'); if (n) after(api.renameFolder(f.id, n)); } },
  ];
  if (f.parent) items.push({ label: 'Move to Top Level', action: () => after(api.moveFolder(f.id, null)) });
  items.push('-', ...bibItems(f.id, f.name), folderCheckItem(f.id, f.name), outlineItem({ kind: 'folder', id: f.id }, `“${f.name}”`),
    { label: 'Find Missing Papers…', action: () => openMissing(f) });
  const others = side!.folders.filter((x) => x.id !== f.id && x.id !== f.parent);
  if (others.length) items.push('-', ...others.map((o) => ({ label: `Move into “${o.name}”`, action: () => after(api.moveFolder(f.id, o.id)) })));
  items.push('-', {
    label: 'Delete Folder…', danger: true, action: async () => {
      if (await ask(`Delete the folder “${f.name}”? The papers in it stay in the library.`, { title: 'Delete Folder', kind: 'warning' })) {
        if (same(source, { kind: 'folder', id: f.id })) source = { kind: 'all' };
        after(api.deleteFolder(f.id));
      }
    },
  });
  menu(e.clientX, e.clientY, items);
}

// ---- paper list ----

function snippet(s: string) {
  // the core marks the hit as [word]
  const out = h('div.snippet');
  s.split(/(\[[^\]]*\])/).forEach((part) => out.append(part.startsWith('[') && part.endsWith(']') ? h('mark', { text: part.slice(1, -1) }) : part));
  return out;
}

function renderList() {
  const list = $('#list');
  if (source.kind === 'trash') return renderTrashList(list);
  if (!rows.length) {
    list.replaceChildren(h('div.empty', {},
      h('p', { text: query ? `Nothing in this place matches “${query}”.` : 'No papers here yet.' }),
      side?.all ? null : h('button.primary', { text: 'Add a Paper…', onclick: addPaper })));
    return;
  }
  list.replaceChildren(...rows.map(({ paper: p, snippet: sn }) => {
    const m = p.meta;
    return h('div.row' + (picked.has(p.id) ? '.on' : '') + (p.read ? '' : '.unread'), {
      'data-id': p.id,
      'data-drag': 'paper',
      onclick: (e: MouseEvent) => click(e, p.id),
      ondblclick: () => read(p, p.has_epub ? 'reading' : 'pdf'),
      oncontextmenu: (e: MouseEvent) => {
        e.preventDefault();
        if (!picked.has(p.id)) select(p.id);
        if (picked.size > 1) pickedMenu(e); else paperMenu(e, p);
      },
    },
      h('div.marks', {}, h('span.dot', { title: p.read ? '' : 'Unread' }),
        h('span.star' + (p.starred ? '.on' : ''), { text: p.starred ? '★' : '' }),
        h('span.mustread', { text: p.must_read ? '🔖' : '', title: p.must_read ? 'Must Read' : '' }),
        h('span.private', { text: p.keep_from_ai ? '🔒' : '', title: p.keep_from_ai ? 'Kept Away from AI' : '' })),
      h('div.main', {},
        h('div.title', { text: m.title || '(untitled)' }),
        // just added: what is being done for it, in the journal's place until it's in
        h('div.sub', { text: [authorsShort(m.authors), addingLine(p.id) ?? m.journal, p.year].filter(Boolean).join(' · ') }),
        sn ? snippet(sn) : null),
      h('div.files', {},
        updatesBadge(p.id),
        cloudMark(p.id),
        p.has_epub ? h('span.badge', { text: 'Reading view', title: 'Has a reading view' }) : null,
        p.has_pdf ? h('span.badge', { text: 'PDF', title: 'Has a PDF' }) : null,
        p.annotation_count ? h('span.badge.hl', { text: `✎${p.annotation_count}`, title: 'Highlights and notes' }) : null));
  }));
}

function click(e: MouseEvent, id: string) {
  if (e.shiftKey && anchor) {
    const a = rows.findIndex((r) => r.paper.id === anchor), b = rows.findIndex((r) => r.paper.id === id);
    if (a >= 0 && b >= 0) {
      const [lo, hi] = a < b ? [a, b] : [b, a];
      const range = rows.slice(lo, hi + 1).map((r) => r.paper.id);
      picked = e.metaKey || e.ctrlKey ? new Set([...picked, ...range]) : new Set(range);
      selected = id;
      return paintSelection();
    }
  }
  if (e.metaKey || e.ctrlKey) {
    if (picked.has(id)) { picked.delete(id); selected = picked.size ? [...picked][picked.size - 1] : null; }
    else { picked.add(id); selected = id; }
    anchor = id;
    return paintSelection();
  }
  select(id);
}

function select(id: string) {
  selected = id; anchor = id; picked = new Set([id]);
  paintSelection();
}

function paintSelection() {
  document.querySelectorAll('#list .row').forEach((r) => r.classList.toggle('on', picked.has((r as HTMLElement).dataset.id!)));
  document.querySelector(`#list .row[data-id="${selected}"]`)?.scrollIntoView({ block: 'nearest' });
  renderDetail();
}

/** The papers a drag or menu on this selection acts on, in list order. */
function pickedPapers(): Paper[] { return rows.filter((r) => picked.has(r.paper.id)).map((r) => r.paper); }

function pickedMenu(e: MouseEvent) {
  const ps = pickedPapers();
  const n = ps.length;
  const all = (f: (p: Paper) => boolean) => ps.every(f);
  menu(e.clientX, e.clientY, [
    { label: all((p) => p.starred) ? `Unstar ${n} Papers` : `Star ${n} Papers`, action: () => after(Promise.all(ps.map((p) => api.setStarred(p.id, !all((q) => q.starred))))) },
    { label: all((p) => p.must_read) ? `Remove ${n} from Must Read` : `Add ${n} to Must Read`, action: () => after(Promise.all(ps.map((p) => api.setMustRead(p.id, !all((q) => q.must_read))))) },
    { label: all((p) => p.read) ? `Mark ${n} as Unread` : `Mark ${n} as Read`, action: () => after(Promise.all(ps.map((p) => api.setRead(p.id, !all((q) => q.read))))) },
    { label: 'Keep Away from AI', checked: all((p) => p.keep_from_ai), action: () => after(Promise.all(ps.map((p) => api.setKeepFromAi(p.id, !all((q) => q.keep_from_ai))))) },
    '-',
    ...citeItems(ps.map((p) => p.id)),
    '-',
    { label: 'Outline from Highlights…', action: () => outlineDialog(ps.map((p) => p.id), `the ${n} selected papers`) },
    ...paperDriveItems(ps),
    '-',
    { label: `Delete ${n} Papers…`, danger: true, action: () => deletePapers(ps) },
  ]);
}

function paperMenu(e: MouseEvent, p: Paper) {
  menu(e.clientX, e.clientY, [
    { label: 'Read', action: () => read(p, 'reading'), disabled: !p.has_epub },
    { label: 'Edit Details…', action: () => editPaper(p) },
    { label: 'Open PDF', action: () => read(p, 'pdf'), disabled: !p.has_pdf },
    '-',
    { label: p.starred ? 'Unstar' : 'Star', action: () => after(api.setStarred(p.id, !p.starred)) },
    { label: p.must_read ? 'Remove from Must Read' : 'Add to Must Read', action: () => after(api.setMustRead(p.id, !p.must_read)) },
    { label: p.read ? 'Mark as Unread' : 'Mark as Read', action: () => after(api.setRead(p.id, !p.read)) },
    // a confidential paper (a manuscript under review): AI agents (lunta-mcp) don't see it at all
    { label: 'Keep Away from AI', checked: p.keep_from_ai, action: () => after(api.setKeepFromAi(p.id, !p.keep_from_ai)) },
    '-',
    ...citeItems([p.id]),
    '-',
    { label: p.has_pdf ? 'Replace PDF…' : 'Add PDF…', action: () => choosePdf(p) },
    { label: 'Find PDF', action: () => findPdf(p), disabled: p.has_pdf },
    // highlights and notes made in another app that are in the PDF, to choose from (pdfmarks.ts)
    { label: 'Import Highlights from PDF…', action: () => importPdfMarks(p, () => after(Promise.resolve())), disabled: !p.has_pdf },
    // replacing a reading view asks first
    { label: p.has_epub ? 'Remake Reading View…' : 'Make Reading View', action: () => makeReadingView(p) },
    ...(scanned(p) ? [{ label: 'Recognize Text', action: () => recognizeText(p) }] : []),
    '-',
    ...watchItems(p),
    { label: 'Citations & Similar Papers…', action: () => openConnected(p), disabled: !canConnect(p) },
    { label: 'Citation Map…', action: () => openCitationMap(p), disabled: !canMap(p) },
    '-',
    ...paperCheckItems(p),
    { label: 'Check Statistics', action: () => checkStatistics(p, openAtPassage), disabled: !p.has_epub },
    ...paperDriveItems([p]),
    '-',
    { label: 'Delete', danger: true, action: () => deletePaper(p) },
  ]);
}

/** Before copying a citation of a paper the checks found retracted (or with an expression of concern): asked
 *  first, as the add-ins ask before citing it. */
async function citeAnyway(ids: string[]): Promise<boolean> {
  const warn = ids.map((id) => {
    const p = rows.find((r) => r.paper.id === id)?.paper;
    return citeWarning(id, p?.meta.journal || '', p?.year || '');
  }).filter(Boolean);
  if (!warn.length) return true;
  const text = warn.length === 1 ? warn[0] : `${warn.length} of these papers were retracted or have an expression of concern. Cite them anyway?`;
  return ask(text, { title: warn.length === 1 ? 'Cite a retracted paper?' : 'Cite retracted papers?', kind: 'warning', okLabel: 'Cite Anyway', cancelLabel: 'Cancel' });
}

function citeItems(ids: string[]): MenuItem[] {
  const c = (style: CiteStyle, label: string) => ({ label: `Copy ${label}`, action: async () => { if (await citeAnyway(ids)) copy(await api.cite(ids, style), `${label} citation`); } });
  return [c('apa', 'APA'), c('harvard', 'Harvard'), c('chicago', 'Chicago'), c('cell', 'Cell'), c('mla', 'MLA'),
    c('vancouver', 'Vancouver'), c('ieee', 'IEEE'), c('ama', 'AMA'), c('nature', 'Nature'), c('science', 'Science'),
    c('pnas', 'PNAS'), c('acs', 'ACS'), c('bibtex', 'BibTeX'), c('ris', 'RIS'),
    { label: 'Copy \\cite{…}', action: async () => { if (await citeAnyway(ids)) copy(await api.cite(ids, 'latex'), '\\cite'); } },
    // the paper's link in the apps (lunta://open?id=…, as the Mac and the agents give it), to paste into notes
    ...(ids.length === 1 ? ['-' as const, { label: 'Copy Link', action: () => copy(`lunta://open?id=${ids[0]}`, 'link') }] : [])];
}

/** The paper's citation key, editable (Enter or leaving the field saves it). */
function citeKeyField(p: Paper): HTMLElement {
  const input = h('input.citekey', { type: 'text', value: p.cite_key, spellcheck: 'false', title: 'Citation key for LaTeX: \\cite{key}' }) as HTMLInputElement;
  const save = async () => {
    const k = input.value.trim();
    if (k === p.cite_key) return;
    try { p.cite_key = await api.setCiteKey(p.id, k); status(`Citation key: ${p.cite_key}`); await reload(); }
    catch (e) { status(String(e), 'error'); input.value = p.cite_key; }
  };
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') input.blur(); if (e.key === 'Escape') { input.value = p.cite_key; input.blur(); } });
  input.addEventListener('blur', save);
  return h('p.ids', {}, 'Cite key ', input, ' ',
    h('button', { text: 'Copy \\cite', title: `Copy \\cite{${p.cite_key}}`, onclick: async () => { if (await citeAnyway([p.id])) copy(await api.cite([p.id], 'latex'), '\\cite'); } }));
}

// ---- details ----

function renderDetail() {
  if (source.kind === 'foryou') return;
  const box = $('#detail');
  if (source.kind === 'trash') return renderTrashDetail(box);
  const p = rows.find((r) => r.paper.id === selected)?.paper;
  if (p && picked.size > 1) {
    box.replaceChildren(h('div.multi', {}, h('h3', { text: `${picked.size} papers selected` }),
      h('p', { text: 'Drag them onto a folder in the sidebar to add them to it, or onto a tag to tag them.' }),
      h('button.danger', { text: `Delete ${picked.size} Papers…`, onclick: () => deletePapers(pickedPapers()) })));
    return;
  }
  if (!p) {
    box.replaceChildren(h('div.empty', {}, h('p', { text: rows.length ? 'Select a paper' : '' })));
    return;
  }
  checkScanned(p);
  const m = p.meta;
  // the abstract: the list's copy leaves it out, so it comes from the paper whole
  const abstractBox = h('div.abstract-box');
  const showAbstract = (text: string) => abstractBox.replaceChildren(...(text ? [h('h4', { text: 'Abstract' }), h('p.abstract', { text })] : []));
  if (m.abstract_left_out) {
    api.paper(p.id).then((whole) => {
      if (whole && box.querySelector(`.detail[data-id="${CSS.escape(p.id)}"]`)) showAbstract(whole.meta.abstract_text);
    }).catch(() => {});
  } else {
    showAbstract(m.abstract_text);
  }
  const ids = [m.doi && `DOI ${m.doi}`, m.pmid && `PMID ${m.pmid}`, m.pmcid, m.arxiv && `arXiv ${m.arxiv}`].filter(Boolean) as string[];
  const link = m.doi ? `https://doi.org/${m.doi}` : m.url || (m.arxiv ? `https://arxiv.org/abs/${m.arxiv}` : '');
  const folders = side?.folders || [];
  const tagInput = h('input', { type: 'text', placeholder: 'Add tag', spellcheck: 'false' }) as HTMLInputElement;
  tagInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && tagInput.value.trim()) after(api.setTag(p.id, tagInput.value.trim(), true));
  });
  const citeBtn: HTMLElement = h('button', { text: 'Cite ▾', onclick: () => menuBelow(citeBtn, citeItems([p.id])) });
  const pdfBtn: HTMLElement = h('button', {
    text: p.has_pdf ? 'PDF ▾' : 'Add PDF…',
    onclick: () => p.has_pdf
      ? menuBelow(pdfBtn, [{ label: 'Open PDF', action: () => read(p, 'pdf') }, { label: 'Replace PDF…', action: () => choosePdf(p) }])
      : choosePdf(p),
  });
  box.replaceChildren(h('div.detail', { 'data-id': p.id },
    h('div.actions', {},
      p.has_epub ? h('button.primary', { text: 'Read', onclick: () => read(p, 'reading') })
        : scanned(p) ? h('button', { text: 'Recognize Text', onclick: () => recognizeText(p) })
        : h('button', { text: 'Make Reading View', onclick: () => makeReadingView(p) }),
      pdfBtn,
      p.has_pdf ? null : h('button', { text: 'Find PDF', onclick: () => findPdf(p) }),
      citeBtn,
      h('button', { text: 'Edit…', title: 'Edit title, authors, journal, date, DOI, abstract', onclick: () => editPaper(p) }),
      canConnect(p) ? h('button', { text: 'Citations', title: 'Cited By, References and Similar papers, from OpenAlex', onclick: () => openConnected(p) }) : null,
      canMap(p) ? h('button', { text: 'Map', title: 'Citation Map: its references and the works citing it, drawn as a map, from OpenAlex', onclick: () => openCitationMap(p) }) : null,
      h('div.spacer'),
      h('button.icon' + (p.starred ? '.starred' : ''), { text: p.starred ? '★' : '☆', title: p.starred ? 'Unstar' : 'Star', onclick: () => after(api.setStarred(p.id, !p.starred)) }),
      h('button.icon' + (p.must_read ? '.starred' : ''), { text: '🔖', title: p.must_read ? 'Remove from Must Read' : 'Must Read: to read soon', style: p.must_read ? '' : 'opacity:.35', onclick: () => after(api.setMustRead(p.id, !p.must_read)) }),
      h('button.icon', { text: p.read ? '◯' : '●', title: p.read ? 'Mark as unread' : 'Mark as read', onclick: () => after(api.setRead(p.id, !p.read)) }),
      h('button.icon', { text: '🔒', title: p.keep_from_ai ? 'Kept Away from AI: AI agents don\'t see it. Click to stop.' : 'Keep Away from AI: AI agents won\'t see it (for confidential papers)', style: p.keep_from_ai ? '' : 'opacity:.35', onclick: () => after(api.setKeepFromAi(p.id, !p.keep_from_ai)) })),
    updatesBanner(p),
    h('h2', { text: m.title || '(untitled)' }),
    h('p.authors', { text: m.authors.join(', ') }),
    addingStatus(p),
    side?.remakes[p.id] ? h('p.hint', { text: 'An agent asked for this reading view to be remade' }) : null,
    freeToReadNote(p),
    scanned(p) ? h('p.hint', { text: SCANNED }) : null,
    h('p.venue', { text: [m.journal, [m.volume, m.issue && `(${m.issue})`].filter(Boolean).join(''), m.pages, m.date || p.year].filter(Boolean).join(' · ') }),
    ids.length ? h('p.ids', {}, link ? h('a', { href: '#', text: ids.join(' · '), onclick: (e: Event) => { e.preventDefault(); openUrl(link); } }) : ids.join(' · ')) : null,
    citeKeyField(p),
    h('h4', { text: 'Folders' }),
    folders.length
      ? h('div.folders', {}, folders.map((f) => h('label.check', {},
        h('input', { type: 'checkbox', checked: p.collections.includes(f.id), onchange: (e: Event) => after(api.setMembership(f.id, p.id, (e.target as HTMLInputElement).checked)) }),
        folderPath(f, folders))))
      : h('p.hint', {}, 'No folders yet. ', h('a', { href: '#', text: 'New folder…', onclick: (e: Event) => { e.preventDefault(); newFolder(null); } })),
    h('h4', { text: 'Tags' }),
    h('div.tags', {}, p.tags.map((t) => h('span.tag', {}, `#${t}`, h('button', { text: '×', title: 'Remove tag', onclick: () => after(api.setTag(p.id, t, false)) }))), tagInput),
    abstractBox,
    h('p.hint.drop', { text: p.has_pdf ? 'Drop a PDF here to replace this paper’s PDF.' : 'Drop the PDF onto this paper to add it.' }),
    h('button.danger.delete', { text: 'Delete Paper…', onclick: () => deletePaper(p) }),
  ));
}

function folderPath(f: Folder, all: Folder[]): string {
  const names = [f.name];
  let cur = f.parent;
  for (let i = 0; cur && i < 20; i++) { const x = all.find((y) => y.id === cur); if (!x) break; names.unshift(x.name); cur = x.parent; }
  return names.join(' › ');
}

// ---- actions ----

async function work<T>(label: string, p: () => Promise<T>): Promise<T | undefined> {
  busy++;
  status(label, 'busy');
  try { return await p(); }
  catch (e) { status(String(e), 'error'); return undefined; }
  finally { busy--; if (busy === 0 && $('#status').classList.contains('busy')) status(''); }
}

/** A paper being added: what is being done for it, or that its details weren't found. */
function addingLine(id: string): string | undefined {
  const a = addingNow.get(id);
  return a ? (a.error ? 'Details not found' : a.stage) : undefined;
}

/** On a paper's page while it is being added: what is being done, or why its details couldn't be found, with Retry. */
function addingStatus(p: Paper): HTMLElement | null {
  const a = addingNow.get(p.id);
  if (!a) return null;
  if (a.error) {
    const m = p.meta;
    const input = m.doi || (m.arxiv && `arXiv:${m.arxiv}`) || m.pmcid || (m.pmid && `PMID: ${m.pmid}`) || m.url || m.title;
    return h('div.adding-problem', {}, h('p', { text: a.error }),
      h('button', { text: 'Retry', onclick: () => { addingNow.set(p.id, { stage: 'Finding the details…' }); renderAll(); api.retryAdd(p.id, input).catch((e) => status(String(e), 'error')); } }));
  }
  return h('p.adding', {}, h('span.spinner'), a.stage || 'Adding…');
}

function renderAll() { renderList(); renderDetail(); }

/** At start: adds the app was closed in the middle of go on, and papers whose details weren't found keep their Retry. */
async function resumeAdds() {
  const r = await api.resumeAdds().catch(() => null);
  if (!r) return;
  for (const id of r.resumed) if (!addingNow.has(id)) addingNow.set(id, { stage: 'Finding the details…' });
  for (const [id, error] of Object.entries(r.problems)) if (!addingNow.has(id)) addingNow.set(id, { error });
}

// adding in the background (add::finish): rows, the paper's page and its reader follow
listen<{ id: string; stage: string | null; done: boolean; error: string | null; now: string | null; note: string | null }>('adding', async (e) => {
  const a = e.payload;
  if (!a.done) addingNow.set(a.id, { stage: a.stage || undefined });
  else if (a.error) addingNow.set(a.id, { error: a.error });
  else addingNow.delete(a.id);
  if (a.done && a.now && selected === a.id) selected = a.now;
  if (a.done && a.now && picked.delete(a.id)) picked.add(a.now);
  if (!$('#library').hidden) await reload();
  // in the library already by another id: a reader of the one added opens that one
  if (a.done && a.now) await paperMoved(a.id, a.now);
  await paperChanged(a.now || a.id);
});

async function showAdded(id: string) {
  source = { kind: 'all' };
  clearSearch();
  selected = id;
  await reload();
  select(id);
}

async function addPaper() {
  const input = await prompt('Add a paper', '', 'DOI, PMCID, PubMed ID, arXiv id, or a link (articles, web pages, blog posts)', 'Add');
  if (!input) return;
  const r = await work(`Adding ${input}…`, () => api.addPaper(input));
  if (!r) return;
  // in the list at once, its details, PDF and reading view on their way
  if (r.adding && !addingNow.has(r.paper.id)) addingNow.set(r.paper.id, { stage: 'Finding the details…' });
  await showAdded(r.paper.id);
  if (r.existing) status(`“${r.paper.meta.title}” is in your library`);
  else if (r.adding) status(`Added ${input}: finding its details…`);
  else if (r.note) status(`Added “${r.paper.meta.title}”, without a reading view: ${r.note}`, 'error');
  else status(`Added “${r.paper.meta.title}”`);
}

// Add PDF Without Online Lookups… (a manuscript under review): a new paper, kept away from AI,
// nothing about it looked up online, now or later
async function addProtectedPdf() {
  const file = await openDialog({ title: 'Add PDF Without Online Lookups', filters: [{ name: 'PDF', extensions: ['pdf'] }] });
  if (typeof file !== 'string') return;
  const ok = await ask(
    'Nothing about this PDF is looked up online, now or later (no details, PDFs, connected papers, update checks or recommendations), and it is kept away from AI (you can turn that off in its menu). It is saved in this library, and shows on devices with Lunta 1.4.4 or later only.',
    { title: 'Add PDF Without Online Lookups', okLabel: 'Add', cancelLabel: 'Cancel' },
  );
  if (!ok) return;
  const r = await work('Adding the PDF without online lookups…', () => api.addProtectedPdf(file));
  if (!r) return;
  await showAdded(r.paper.id);
  if (r.note) status(`Added “${r.paper.meta.title}” without online lookups, without a reading view: ${r.note}`, 'error');
  else status(`Added “${r.paper.meta.title}” without online lookups`);
}

async function choosePdf(p: Paper) {
  const file = await openDialog({ title: p.has_pdf ? 'Replace PDF' : 'Add PDF', filters: [{ name: 'PDF', extensions: ['pdf'] }] });
  if (typeof file === 'string') attachPdf(p, file);
}

async function attachPdf(p: Paper, path: string) {
  if (p.has_pdf) {
    // what happens to the highlights made in the PDF it has
    const warning = await api.pdfReplaceWarning(p.id, path).catch(() => '');
    if (!(await ask(`Replace the PDF of “${p.meta.title}”?${warning ? `\n\n${warning}` : ''}`, { title: 'Replace PDF', kind: 'warning' }))) return;
  }
  const note = await work('Adding the PDF…', () => api.attachPdf(p.id, path));
  await reload();
  if (note === undefined) return;
  if (note) status(`Added the PDF. No reading view: ${note}`, 'error');
  else status('Added the PDF');
  // highlights made in another app: offered, never imported unasked (pdfmarks.ts)
  await offerPdfMarks(p, () => after(Promise.resolve()));
}

/** Papers whose PDF Find PDF couldn't download but that are free to read on a site (PubMed Central):
 *  the paper's page says so, with the site to open, until it has a PDF. */
const freeToRead = new Map<string, { url: string; label: string; note: string }>();

async function findPdf(p: Paper) {
  const r = await work('Looking for an open-access PDF…', () => api.findPdfOrPage(p.id));
  if (r === undefined) return;
  if (r.readable_at) freeToRead.set(p.id, r.readable_at);
  status(r.source ? `Found the PDF (${r.source})` : r.readable_at ? `Free to read on ${r.readable_at.label}` : 'No open-access PDF found');
  reload();
}

/** "Free to read on PubMed Central, but …" (the core's sentence): the site to open, and how to bring the PDF in. */
function freeToReadNote(p: Paper): HTMLElement | null {
  const r = freeToRead.get(p.id);
  if (!r || p.has_pdf) return null;
  return h('div.free-to-read', {},
    h('p', { text: r.note }),
    h('button', { text: `Open on ${r.label}`, onclick: () => openUrl(r.url) }),
    h('p.hint', { text: 'Download the PDF there, then drop it onto this paper (or use Add PDF…).' }));
}

/** Make Reading View, or Remake Reading View… (asks first: it replaces the one there is; a
 *  conversion that fails leaves it as it was). Highlights are found again by their quoted words. */
async function makeReadingView(p: Paper) {
  if (remaking === p.id) return status('The reading view is being remade…');
  const again = p.has_epub;
  if (again && !(await ask('Lunta makes the reading view again from the best source it can find now (the publisher’s text, arXiv or the PDF). '
    + 'Your highlights and notes are kept and found again in the new text by their words; a few may need checking if the text changed. '
    + 'If no new reading view can be made, the current one stays.',
  { title: 'Remake the reading view?', kind: 'info', okLabel: 'Remake', cancelLabel: 'Cancel' }))) return;
  const ok = await work(again ? 'Remaking the reading view…' : 'Making the reading view…', async () => { await api.makeReadingView(p.id, side?.remakes[p.id]); return true; });
  if (ok) status(again ? 'Remade the reading view' : 'Made the reading view');
  // a PDF that came down from Google Drive to be made: is it a scanned one (no text to make it from)?
  else if (!again && p.has_pdf && (await api.pdfIsScanned(p.id).catch(() => false))) {
    scannedPdf.set(p.id, true);
    status('This PDF is a scanned image with no text. Choose Recognize Text to read its pages on this computer.', 'error');
  }
  reload();
}

const SCANNED = 'This PDF is a scanned image with no text. Recognize Text reads its pages on this computer, then makes the reading view from them; nothing is uploaded.';

/** Papers without a reading view whose PDF is a scanned image with no text layer (checked when the
 *  paper is shown; a PDF only in Google Drive is checked once it is here). */
const scannedPdf = new Map<string, boolean>();
const recognizing = new Set<string>();

function scanned(p: Paper): boolean {
  return !p.has_epub && p.has_pdf && scannedPdf.get(p.id) === true;
}

function checkScanned(p: Paper) {
  if (p.has_epub || !p.has_pdf || scannedPdf.has(p.id)) return;
  scannedPdf.set(p.id, false);
  api.pdfIsScanned(p.id).then((yes) => {
    if (!yes) return;
    scannedPdf.set(p.id, true);
    if (selected === p.id) renderDetail();
  }).catch(() => scannedPdf.delete(p.id));
}

/** Recognize Text: a scanned PDF's pages read on this computer (Windows' own text recognition, or
 *  Tesseract on Linux), page by page in the status line, then its reading view made from the text. */
async function recognizeText(p: Paper) {
  if (recognizing.has(p.id)) return status('Recognizing the text of this PDF…', 'busy');
  recognizing.add(p.id);
  const ok = await work('Recognizing text…', async () => { await api.recognizeText(p.id); return true; });
  recognizing.delete(p.id);
  if (ok) { scannedPdf.delete(p.id); status('Reading view ready, made from the recognized text.'); }
  reload();
}

async function editPaper(p: Paper) {
  // the paper whole: the list's copy has no abstract (saving it would leave it out of the editor)
  const whole = (await api.paper(p.id).catch(() => null)) ?? p;
  if (await editDetails(whole)) { status('Saved the details'); await reload(); }
}

async function deletePapers(ps: Paper[]) {
  if (!(await ask(`Move ${ps.length} papers to Recently Deleted? You can put them back later.`,
    { title: 'Delete Papers', kind: 'warning', okLabel: 'Delete', cancelLabel: 'Cancel' }))) return;
  selected = null; picked.clear();
  after(Promise.all(ps.map((p) => api.deletePaper(p.id))).then(() => status(`Moved ${ps.length} papers to Recently Deleted`)));
}

async function deletePaper(p: Paper) {
  if (!(await ask(`Move “${p.meta.title}” to Recently Deleted? You can put it back later.`,
    { title: 'Delete Paper', kind: 'warning', okLabel: 'Delete', cancelLabel: 'Cancel' }))) return;
  if (selected === p.id) selected = null;
  picked.delete(p.id);
  after(api.deletePaper(p.id).then(() => status('Moved to Recently Deleted')));
}

// ---- Recently Deleted ----

/** "Deleted today", "Deleted 12 days ago", from when the paper was deleted. */
function deletedWhen(t: TrashedPaper): string {
  const day = (ms: number) => { const d = new Date(ms); return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime(); };
  const days = Math.round((day(Date.now()) - day(t.trashed_at)) / 86_400_000);
  if (days <= 0) return 'Deleted today';
  if (days === 1) return 'Deleted yesterday';
  if (days <= 60) return `Deleted ${days} days ago`;
  return 'Deleted ' + new Date(t.trashed_at).toLocaleDateString(undefined, { dateStyle: 'medium' });
}

function trashedOf(id: string): TrashedPaper | undefined { return trash.find((t) => t.paper.id === id); }

function renderTrashList(list: HTMLElement) {
  if (!rows.length) {
    list.replaceChildren(h('div.empty', {},
      h('p', { text: query ? `Nothing in Recently Deleted matches “${query}”.` : 'No recently deleted papers. Papers you delete stay here, so you can put them back.' })));
    return;
  }
  list.replaceChildren(...rows.map(({ paper: p }) => {
    const m = p.meta, t = trashedOf(p.id);
    return h('div.row' + (picked.has(p.id) ? '.on' : ''), {
      'data-id': p.id,
      onclick: (e: MouseEvent) => click(e, p.id),
      oncontextmenu: (e: MouseEvent) => {
        e.preventDefault();
        if (!picked.has(p.id)) select(p.id);
        trashMenu(e);
      },
    },
      h('div.marks', {}),
      h('div.main', {},
        h('div.title', { text: m.title || '(untitled)' }),
        h('div.sub', { text: [authorsShort(m.authors), p.year].filter(Boolean).join(' · ') })),
      h('div.files', {}, t ? h('span.badge', { text: deletedWhen(t) }) : null));
  }));
}

function trashMenu(e: MouseEvent) {
  const ps = pickedPapers();
  const n = ps.length;
  menu(e.clientX, e.clientY, [
    { label: n > 1 ? `Put Back ${n} Papers` : 'Put Back', action: () => putBack(ps) },
    '-',
    { label: n > 1 ? `Delete ${n} Papers Now…` : 'Delete Now…', danger: true, action: () => deleteNow(ps) },
  ]);
}

function renderTrashDetail(box: HTMLElement) {
  const ps = pickedPapers();
  if (!ps.length) {
    box.replaceChildren(h('div.empty', {},
      h('p', { text: trash.length ? 'Select a paper to put it back or delete it now.' : 'Papers you delete stay here, so you can put them back.' }),
      trash.length ? h('button.danger', { text: 'Empty Recently Deleted…', onclick: () => emptyTrash() }) : null));
    return;
  }
  const actions = h('div.actions', {},
    h('button.primary', { text: ps.length > 1 ? `Put Back ${ps.length} Papers` : 'Put Back', onclick: () => putBack(ps) }),
    h('button.danger', { text: ps.length > 1 ? `Delete ${ps.length} Papers Now…` : 'Delete Now…', onclick: () => deleteNow(ps) }));
  if (ps.length > 1) {
    box.replaceChildren(h('div.multi', {}, h('h3', { text: `${ps.length} papers selected` }), actions));
    return;
  }
  const p = ps[0], m = p.meta, t = trashedOf(p.id);
  box.replaceChildren(h('div.detail', {},
    actions,
    h('h2', { text: m.title || '(untitled)' }),
    h('p.authors', { text: m.authors.join(', ') }),
    h('p.venue', { text: [m.journal, m.date || p.year].filter(Boolean).join(' · ') }),
    t ? h('p.hint', { text: `${deletedWhen(t)}. Put Back returns it to your library with its PDF, reading view, highlights and notes, on all your devices.` }) : null));
}

async function putBack(ps: Paper[]) {
  selected = null; picked.clear();
  after(Promise.all(ps.map((p) => api.restorePaper(p.id)))
    .then(() => status(ps.length > 1 ? `Put back ${ps.length} papers` : `Put back “${ps[0].meta.title}”`)));
}

const foreverText = (n: number) => n === 1
  ? 'Its PDF, reading view, highlights and notes are removed from all your devices. This can’t be undone.'
  : 'Their PDFs, reading views, highlights and notes are removed from all your devices. This can’t be undone.';

async function deleteNow(ps: Paper[]) {
  const n = ps.length;
  if (!(await ask(`${n === 1 ? `Delete “${ps[0].meta.title}” permanently?` : `Delete ${n} papers permanently?`} ${foreverText(n)}`,
    { title: 'Delete Permanently', kind: 'warning', okLabel: 'Delete', cancelLabel: 'Cancel' }))) return;
  selected = null; picked.clear();
  after(Promise.all(ps.map((p) => api.deletePaperNow(p.id))));
}

async function emptyTrash() {
  const all = await api.trashedPapers().catch(() => trash);
  if (!all.length) return;
  if (!(await ask(`Empty Recently Deleted? ${foreverText(all.length)}`,
    { title: 'Empty Recently Deleted', kind: 'warning', okLabel: `Delete ${all.length === 1 ? '1 Paper' : `${all.length} Papers`}`, cancelLabel: 'Cancel' }))) return;
  selected = null; picked.clear();
  after(Promise.all(all.map((t) => api.deletePaperNow(t.paper.id))));
}

async function read(p: Paper, mode: 'reading' | 'pdf', highlight = '', find = '') {
  $('#library').hidden = true;
  // the paper whole: its summary is made from the abstract too, which the list's copy leaves out
  const whole = (await api.paper(p.id).catch(() => null)) ?? p;
  await openReader(whole, mode, async () => { $('#library').hidden = false; await reload(); }, highlight, find);
}

// Now Playing's title: the paper being read aloud, at the paragraph being read
setOpenPaper(async (id) => {
  const p = await api.paper(id);
  if (!p || readerPaper() === id) return;
  if (readerPaper()) await closeReader();
  read(p, p.has_epub ? 'reading' : 'pdf');
});

// ---- wiring ----

listen<string>('status', (e) => { if (busy) status(e.payload, 'busy'); });
// the browser extension saved a paper, a PDF or a page's full text: show it
listen<string>('extension', (e) => { if (e.payload) status(e.payload); if (!$('#library').hidden) reload(); });
// the extension's "Open": the paper's reading view (or its PDF)
listen<string>('open', (e) => { if (e.payload) openAtPassage(e.payload); });

$('#add').onclick = addPaper;
// importing a library or a folder of PDFs (importer.ts), as the Mac's File menu has it
const importItems = (): MenuItem[] => [
  { label: 'Import from Zotero…', action: importZotero },
  { label: 'Import Library (Mendeley, ReadCube, EndNote… BibTeX / RIS)…', action: importLibrary },
  { label: 'Import Folder of PDFs…', action: importPdfFolder },
  { label: 'Export Library…', action: () => backupDialog(reload, true) },
  { label: 'Add PDF Without Online Lookups…', action: addProtectedPdf },
  '-',
  { label: 'Resolve Citations in a .tex File…', action: () => resolveTex(null) },
  { label: 'Check Citations in a .tex File…', action: () => checkTexCitations(openAtPassage) },
  '-',
  ...checkMenuItems(),
  '-',
  { label: 'Make Missing Reading Views', action: makeMissingReadingViews },
  { label: 'Tidy Library…', action: openTidy },
  ...(query.trim() && rows.length && source.kind !== 'trash' ? [{ label: `Outline from Highlights of the ${rows.length} Search Results…`, action: () => outlineDialog(rows.map((r) => r.paper.id), `the search results for “${query.trim()}”`) }] : []),
];
$('#add-more').onclick = () => menuBelow($('#add-more'), importItems());
setImportReload(() => { reload(); });
setChecksReload(() => { reload(); });
setTidyReload(() => { reload(); });
setAgentUndoReload(() => { reload(); });
// The extension, Check Citations, outlines and lunta://open all lead to the same reader.
async function openAtPassage(id: string, find = '', highlight = '') {
  const p = await api.paper(id);
  if (!p) { status('This paper isn’t in this library.', 'error'); return; }
  if (readerPaper() === id && !highlight && !find) return;
  if (readerPaper()) await closeReader();
  // A highlight made on the PDF belongs there even when the paper has a reading view.
  const pdfMark = highlight && p.has_pdf && p.has_epub &&
    (await api.annotations(id)).some((a) => a.id === highlight && a.location === 'pdf');
  await read(p, p.has_epub && !pdfMark ? 'reading' : 'pdf', highlight, find);
}
listen<string>('open-passage', (e) => {
  try { const j = JSON.parse(e.payload); if (j.id) openAtPassage(String(j.id), String(j.find || '')); } catch { /* not ours */ }
});
setOutlineOpener((id, highlight) => openAtPassage(id, '', highlight));
// Ask about the library (ai.ts), next to Settings; a paper it cites opens in the reader
$('#settings').before(libraryAskButton());
setAskOpener(async (id) => {
  const p = await api.paper(id);
  if (!p) return;
  if (readerPaper()) await closeReader();
  read(p, p.has_epub ? 'reading' : 'pdf');
});
$<HTMLSelectElement>('#sort').onchange = (e) => { sort = (e.target as HTMLSelectElement).value; localStorage.setItem('sort', sort); reloadList(); };
searchInput.oninput = () => {
  renderSearchProgress();
  clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => {
    searchTimer = undefined;
    query = searchInput.value;
    reloadList();
  }, 150);
};
$('#settings').onclick = async () => {
  const info = await api.info();
  const autoUpdate = await updatesApi.auto().catch(() => true);
  menuBelow($('#settings'), [
    { label: info.storage === 'drive' ? 'Library: Google Drive' : `Library: ${info.library}`, action: () => {}, disabled: true },
    { label: `This device: ${info.device_id}`, action: () => {}, disabled: true },
    '-',
    { label: 'Library Storage…', action: storageDialog },
    { label: 'Back Up & Restore…', action: () => backupDialog(reload) },
    { label: 'Use Another Library Folder…', action: async () => {
      const dir = await openDialog({ directory: true, title: 'Library folder' });
      if (typeof dir !== 'string') return;
      try { await api.chooseLibrary(dir); source = { kind: 'all' }; selected = null; reload(); status(`Library: ${dir}`); }
      catch (e) { status(String(e), 'error'); }
    } },
    '-',
    ...importItems(),
    '-',
    { label: 'Natural Voice for Listening…', action: voiceDialog },
    { label: 'Citations in Word & Google Docs…', action: citationsDialog },
    { label: 'Retraction Checks…', action: updateChecksDialog },
    { label: 'Browser Extension…', action: browserExtensionDialog },
    '-',
    { label: 'On-Device AI…', action: aiSettingsDialog },
    { label: 'Explanations…', action: explanationSettings },
    { label: 'Connect AI Agents…', action: agentsDialog },
    { label: 'Agent Changes…', action: agentChangesDialog },
    { label: 'Check for Updates…', action: checkNow },
    { label: 'Check for Updates Automatically', checked: autoUpdate, action: () => {
      updatesApi.setAuto(!autoUpdate).catch((e) => status(String(e), 'error'));
    } },
  ]);
};

document.addEventListener('keydown', (e) => {
  if (!$('#reader').hidden || document.querySelector('.modal-back')) return;
  const mod = e.metaKey || e.ctrlKey;
  if (mod && e.key === 'n') { e.preventDefault(); addPaper(); return; }
  if (mod && e.shiftKey && e.key.toLowerCase() === 'i') { e.preventDefault(); importLibrary(); return; }
  if (mod && e.key === 'f') { e.preventDefault(); $('#search').focus(); return; }
  if ((e.target as HTMLElement).closest?.('input, textarea, select')) return;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    const i = rows.findIndex((r) => r.paper.id === selected);
    const j = Math.max(0, Math.min(rows.length - 1, i + (e.key === 'ArrowDown' ? 1 : -1)));
    if (!rows[j]) return;
    if (e.shiftKey && anchor) click({ shiftKey: true, metaKey: false, ctrlKey: false } as MouseEvent, rows[j].paper.id);
    else select(rows[j].paper.id);
  } else if (mod && e.key === 'a') {
    e.preventDefault();
    picked = new Set(rows.map((r) => r.paper.id));
    paintSelection();
  } else if (e.key === 'Enter' && selected && source.kind !== 'trash') {
    const p = rows.find((r) => r.paper.id === selected)?.paper;
    if (p) read(p, p.has_epub ? 'reading' : 'pdf');
  }
});

// ---- dragging papers and folders onto the sidebar (LibraryWindow.swift's dropDestination) ----

function descendantOf(folder: string, ancestor: string): boolean {
  for (let cur: string | null | undefined = folder, i = 0; cur && i < 50; i++) {
    if (cur === ancestor) return true;
    cur = side?.folders.find((f) => f.id === cur)?.parent;
  }
  return false;
}

setupDrag({
  begin(el) {
    if (el.dataset.drag === 'paper') {
      const id = el.dataset.id!;
      if (!picked.has(id)) select(id);
      const ps = pickedPapers();
      return { payload: { kind: 'papers', ids: ps.map((p) => p.id) },
        label: ps.length > 1 ? `${ps.length} papers` : ps[0]?.meta.title || '1 paper' };
    }
    const id = el.dataset.drag!.replace(/^folder:/, '');
    return { payload: { kind: 'folder', id }, label: `📁 ${side?.folders.find((f) => f.id === id)?.name || 'Folder'}` };
  },
  accepts(p: Payload, t) {
    const [kind, ...rest] = t.dataset.drop!.split(':');
    const id = rest.join(':');
    if (p.kind === 'papers') return kind === 'folder' || kind === 'tag' || kind === 'starred' || kind === 'must_read';
    // a folder goes into another folder (not itself or its own subfolder), or to the top level
    if (kind === 'folders-root') return !!side?.folders.find((f) => f.id === p.id)?.parent;
    return kind === 'folder' && !descendantOf(id, p.id) && side?.folders.find((f) => f.id === p.id)?.parent !== id;
  },
  drop(p: Payload, t) {
    const [kind, ...rest] = t.dataset.drop!.split(':');
    const id = rest.join(':');
    if (p.kind === 'folder') {
      after(api.moveFolder(p.id, kind === 'folders-root' ? null : id));
      return;
    }
    const n = p.ids.length, what = n === 1 ? '1 paper' : `${n} papers`;
    if (kind === 'starred') {
      after(Promise.all(p.ids.map((pid) => api.setStarred(pid, true))).then(() => status(`Starred ${what}`)));
    } else if (kind === 'must_read') {
      after(Promise.all(p.ids.map((pid) => api.setMustRead(pid, true))).then(() => status(`Added ${what} to Must Read`)));
    } else if (kind === 'folder') {
      const name = side?.folders.find((f) => f.id === id)?.name;
      after(Promise.all(p.ids.map((pid) => api.setMembership(id, pid, true))).then(() => status(`Added ${what} to “${name}”`)));
    } else {
      after(Promise.all(p.ids.map((pid) => api.setTag(pid, id, true))).then(() => status(`Tagged ${what} #${id}`)));
    }
  },
});

// ---- Open with Lunta, links and drops ----

const enqueue = launchQueue(openRequest, (e) => status(String(e), 'error'));

async function takeLaunches() {
  await enqueue(await api.takeLaunches());
}

async function openRequest(request: Launch) {
  if (request.kind === 'open') return openAtPassage(request.id, request.find, request.highlight);
  if (request.kind === 'cite') {
    const r = await work('Finding the cited paper…', () => api.citePaper(request.doi, request.arxiv, request.reference));
    if (!r) return;
    if (r.id) await openAtPassage(r.id);
    status(r.label, r.id ? 'info' : 'error');
    return;
  }
  if (readerPaper()) await closeReader();
  const { path, attachTo } = request;
  if (attachTo) {
    const paper = await api.paper(attachTo);
    if (paper) await attachPdf(paper, path);
    return;
  }
  if (/\.(bib|ris)$/i.test(path)) return importFile(path);
  if (!/\.pdf$/i.test(path)) return;
  const added = await work(`Adding ${path.split(/[\\/]/).pop()}…`, () => api.addPdf(path));
  if (!added) return;
  const { paper, note, kept_other_pdf } = added;
  await showAdded(paper.id);
  if (kept_other_pdf) { status(`“${paper.meta.title}” already has a different PDF. Use Replace PDF… to change it.`); return; }
  if (note) status(`Added “${paper.meta.title}”, without a reading view: ${note}`, 'error');
  else status(`Added “${paper.meta.title}”`);
  await offerPdfMarks(paper, () => after(Promise.resolve()));
}

getCurrentWebview().onDragDropEvent((ev) => {
  const t = ev.payload;
  document.querySelectorAll('.drop-target').forEach((x) => x.classList.remove('drop-target'));
  if (t.type === 'leave' || !$('#welcome').hidden) return;
  const target = (): { el: HTMLElement | null; id: string | null } => {
    if (!('position' in t)) return { el: null, id: null };
    const x = t.position.x / devicePixelRatio, y = t.position.y / devicePixelRatio;
    if (!$('#reader').hidden) return { el: $('#reader'), id: readerPaper() };
    const el = (document.elementFromPoint(x, y) as HTMLElement | null)?.closest('#list .row, #detail .detail') as HTMLElement | null;
    return { el, id: el?.dataset.id || null };
  };
  const { el, id } = target();
  if (t.type === 'over' || t.type === 'enter') { el?.classList.add('drop-target'); return; }
  if (t.type !== 'drop') return;
  const files = dropped(t.paths, id);
  if (!files.length) { status('Drop PDF, BibTeX (.bib) or RIS (.ris) files here.', 'error'); return; }
  enqueue(files);
});

start();
