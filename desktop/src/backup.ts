import { Channel, invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { $, fill, h, status } from './ui';

type Snapshot = { path: string; created: number; papers: number; highlights: number };
const reasons = {
  deletedForGood: 'Deleted for good: comes back as a restored copy',
  recentlyDeleted: 'In Recently Deleted: put back',
  missing: 'Missing from the library’s change logs: added again',
};
type Preview = {
  papers: { title: string; reason: keyof typeof reasons; highlights: number }[];
  highlights: number; folders: string[]; tags: string[]; files: number;
};
type Pending = { name: string; source: string; preview: Preview };
type Restored = { name: string; preview: Preview; failed: string[] };
type Progress = { done: number; total: number; step: string };
type Exported = { folder: string; papers: number; notHere: number; failed: number; cancelled: boolean };

let refreshList: (() => Promise<void>) | undefined;

/** Give the initial sync a little time, then check hourly while Lunta stays open. */
export function startSnapshots() {
  async function check() {
    try {
      await invoke('make_snapshot', { daily: true });
      await refreshList?.();
    } catch (e) { console.warn('Couldn’t make a snapshot:', e); }
  }
  window.setTimeout(check, 45_000);
  window.setInterval(check, 3_600_000);
}

const count = (n: number, noun: string) => n === 1 ? '1 ' + noun : n + ' ' + noun + 's';
const highlights = (n: number) => n === 1 ? '1 highlight or note' : n + ' highlights and notes';
const basename = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() || path;

function summary(p: Preview) {
  const parts: string[] = [];
  if (p.papers.length) parts.push(count(p.papers.length, 'paper'));
  if (p.highlights) parts.push(highlights(p.highlights));
  if (p.folders.length) parts.push(count(p.folders.length, 'folder'));
  if (p.tags.length) parts.push(count(p.tags.length, 'tag'));
  if (p.files) parts.push(count(p.files, 'file'));
  return new Intl.ListFormat().format(parts);
}

function exportedText(r: Exported) {
  let text = `Exported ${count(r.papers, 'paper')} to “${basename(r.folder)}”.`;
  if (r.notHere) text += ` ${r.notHere === 1 ? '1 file is' : r.notHere + ' files are'} only in Google Drive and not in it: Download All in Library Storage first to include them.`;
  if (r.failed) text += ` ${r.failed} couldn’t be written.`;
  return text;
}

export function backupDialog(reload: () => Promise<void>, exportNow = false) {
  let snapshots: Snapshot[] = [], all = false;
  let pending: Pending | null = null, last: Restored | null = null;
  let busy = '', problem = '', exported = '';
  const title = h('h3#backup-title'), body = h('div.storage-body'), message = h('div', { role: 'status' }), buttons = h('div.buttons');
  const close = () => {
    if (busy) return;
    if (pending) { pending = null; render(); return; }
    refreshList = undefined;
    $('#library').inert = false;
    back.remove();
  };
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.wide.backup', { role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'backup-title' }, title, body, message, buttons));
  back.addEventListener('keydown', (e: KeyboardEvent) => { if (e.key === 'Escape') close(); });
  $('#library').inert = true;
  document.body.append(back);

  const button = (text: string, onclick: () => void, primary = false) =>
    h(primary ? 'button.primary' : 'button', { text, onclick, disabled: !!busy });
  const hint = (text: string) => h('p.hint', { text });
  const row = (...kids: HTMLElement[]) => h('div.backup-row', {}, kids);

  async function load() {
    snapshots = await invoke<Snapshot[]>('library_snapshots');
    last = await invoke<Restored | null>('last_restore');
  }
  refreshList = async () => { await load(); if (!busy && !pending) render(); };

  async function run(label: string, prefix: string, action: () => Promise<void>, changed = false) {
    if (busy) return;
    busy = label; problem = ''; render();
    try { await action(); }
    catch (e) { problem = prefix + String(e); }
    if (changed) {
      // Even a failed restore may have written some changes.
      try { await load(); await reload(); } catch (e) { problem ||= String(e); }
    }
    busy = ''; render();
  }

  function compare(source: string, name: string) {
    return run('Comparing with your library…', '', async () => {
      const preview = await invoke<Preview>('restore_preview', { source });
      pending = { source, name, preview };
    });
  }

  async function choose(exporting: boolean) {
    try {
      const path = await open({ directory: true, title: exporting ? 'Export Library' : 'Restore from a Folder' });
      if (typeof path !== 'string') return;
      if (!exporting) return compare(path, basename(path));
      exported = '';
      await run('Starting…', 'Couldn’t export the library: ', async () => {
        const bar = h('progress', { max: 1, value: 0 }) as HTMLProgressElement;
        const step = hint('Starting…');
        const cancel = h('button', { text: 'Cancel', onclick: async () => {
          try { await invoke('cancel_export'); cancel.setAttribute('disabled', ''); }
          catch (e) { status(String(e), 'error'); }
        } });
        fill(message, bar, row(step, cancel));
        cancel.focus();
        const updates = new Channel<Progress>();
        updates.onmessage = ({ done, total, step: label }) => {
          bar.max = Math.max(total, 1); bar.value = done; step.textContent = label;
        };
        const report = await invoke<Exported>('export_library', { into: path, updates });
        if (!report.cancelled) exported = exportedText(report);
      });
      if (exported) body.querySelector('.exported')?.scrollIntoView({ block: 'nearest' });
    } catch (e) { problem = String(e); render(); }
  }

  function confirm({ source, name, preview: p }: Pending) {
    const what = summary(p);
    title.textContent = 'Restore';
    fill(buttons, button(what ? 'Cancel' : 'OK', close), what && button('Restore', () => {
      pending = null;
      run('Restoring…', 'Couldn’t restore: ', () => invoke<void>('restore_from', { source, name }), true)
        .then(() => body.querySelector('.restored')?.scrollIntoView({ block: 'nearest' }));
    }, true));
    if (!what) {
      fill(body, `Your library has everything ${name} has: there is nothing to restore.`);
      return;
    }
    fill(body,
      `Restore brings back ${what} that your library no longer has. Nothing in your library is changed or removed: newer edits stay as they are.`,
      p.papers.length ? h('h4', { text: 'Papers' }) : null,
      ...p.papers.map(info => h('div', {}, info.title || 'Untitled',
        hint(reasons[info.reason] + (info.highlights ? ', with ' + highlights(info.highlights) : '')))),
      p.folders.length || p.tags.length ? h('h4', { text: 'Folders and Tags' }) : null,
      p.folders.length ? 'Folders: ' + p.folders.join(', ') : null,
      p.tags.length ? 'Tags: ' + p.tags.join(', ') : null,
      hint('A paper deleted for good comes back as a restored copy, with its highlights, notes, tags and folders; its PDF is in the copy only if it is in the snapshot or export (snapshots keep no PDFs: Find PDF gets it again). You can undo the restore afterwards.'));
  }

  function render() {
    fill(message, busy ? hint(busy) : problem ? h('p.error', { text: problem }) : null);
    if (pending) {
      confirm(pending);
      body.scrollTop = 0;
    } else {
      title.textContent = 'Back Up & Restore';
      fill(buttons, button('Done', close, true));
      const what = last && summary(last.preview);
      fill(body,
        h('h4', { text: 'Daily Snapshots' }),
        !snapshots.length && hint('No snapshot yet: the first is made a minute after the library opens.'),
        ...(all ? snapshots : snapshots.slice(0, 5)).map(s => {
          const when = new Date(s.created).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
          return row(h('div', {}, when, hint(count(s.papers, 'paper') + ', ' + highlights(s.highlights))),
            button('Restore…', () => compare(s.path, 'the snapshot of ' + when)));
        }),
        h('div.buttons.left', {},
          button('Make Snapshot Now', () => run('Making a snapshot…', 'Couldn’t make a snapshot: ', async () => {
            if (await invoke<boolean>('make_snapshot', { daily: false })) problem = 'Nothing has changed since the last snapshot.';
            await load();
          })),
          snapshots.length > 5 && button(all ? 'Show Fewer' : 'Show All ' + snapshots.length, () => { all = !all; render(); })),
        hint('Once a day Lunta keeps a copy of your library’s changes on this device only: papers, details, tags, folders, highlights, notes and drawings (not the PDFs). The last 14 days are kept. Restore brings back what was deleted or damaged since, without changing anything else.'),
        last && (what ? row(h('div.restored', { text: `Restored ${what} from ${last.name}.` }),
          button('Undo Restore', () => run('Undoing the restore…', 'Couldn’t undo the restore: ', () => invoke<void>('undo_restore'), true)))
          : `Nothing to restore from ${last.name}: your library has everything it has.`),
        what && hint('Undo moves the papers it brought back to Recently Deleted and takes out the highlights, folders and tags it added.'),
        last && last.failed.length > 0 && h('p.error', { text: 'Some files couldn’t be copied back: ' + last.failed.slice(0, 3).join(', ') }),
        h('h4', { text: 'Export' }),
        h('div.buttons.left', {}, button('Export Library…', () => choose(true))),
        exported && h('p.exported', { text: exported }),
        hint('A folder with your PDFs in their folders, library.bib and library.ris, a Markdown file of highlights and notes for each paper, and a complete copy of the library, to keep somewhere safe or bring back with Restore from a Folder….'),
        h('div.buttons.left', {}, button('Restore from a Folder…', () => choose(false))),
        hint('A folder made by Export Library…, or a Lunta library folder: what your library no longer has comes back, as from a snapshot.'));
    }
    buttons.querySelector('button')?.focus();
  }

  run('Looking…', '', load).then(() => { if (exportNow) choose(true); });
}
