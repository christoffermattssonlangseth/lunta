// First run and Library Storage's Choose Devices…: which devices Lunta will be used on (step 1),
// where the library should be for them (step 2), and what to do on the other devices (the
// checklist). The decision and the words are in onboarding.ts, shared with the other platforms.
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { h, fill, copy, status } from './ui';
import { api, type Info } from './api';
import { chooseDriveAtStart, driveAvailable, watchDrive, type DriveStatus } from './drive';
import * as ob from './onboarding';
import type { DeviceId, Kind } from './onboarding';

const CURRENT: DeviceId = ob.currentDevice(navigator.userAgent);
const PENDING = 'onboardingDevices';   // the devices chosen at first run, until the checklist is shown

// ---- pieces ----

const ICONS: Record<DeviceId, string> = {
  iphone: '<rect x="7" y="3" width="10" height="18" rx="2"/><path d="M11 18h2"/>',
  mac: '<rect x="4" y="5" width="16" height="11" rx="1.5"/><path d="M2 19h20"/>',
  windows: '<rect x="4" y="4" width="7" height="7"/><rect x="13" y="4" width="7" height="7"/><rect x="4" y="13" width="7" height="7"/><rect x="13" y="13" width="7" height="7"/>',
  linux: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 10l3 2-3 2M12 15h5"/>',
  android: '<rect x="6" y="2" width="12" height="20" rx="2.5"/><path d="M6 18h12"/>',
};

function icon(id: DeviceId): HTMLElement {
  const span = h('span.onb-icon', { 'aria-hidden': 'true' });
  span.innerHTML = `<svg viewBox="0 0 24 24" width="28" height="28" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round">${ICONS[id]}</svg>`;
  return span;
}

/** Step 1's device chips: several can be on; this device's is always on. */
function chips(selected: Set<DeviceId>): HTMLElement {
  const box = h('div.onb-chips', { role: 'group', 'aria-label': ob.STEP1_TITLE });
  for (const d of ob.DEVICES) {
    const here = d.id === CURRENT;
    const b = h('button.onb-chip', {
      type: 'button',
      'aria-pressed': String(selected.has(d.id)),
      'aria-label': here ? `${d.label}, this device` : d.label,
      'aria-disabled': here ? 'true' : null,
      onclick: () => {
        if (here) return;
        if (selected.has(d.id)) selected.delete(d.id); else selected.add(d.id);
        b.setAttribute('aria-pressed', String(selected.has(d.id)));
        b.classList.toggle('on', selected.has(d.id));
      },
    }, icon(d.id), h('span.onb-label', { text: d.label }), here ? h('span.onb-here', { text: ob.THIS_DEVICE }) : null);
    b.classList.toggle('on', selected.has(d.id));
    box.append(b);
  }
  return box;
}

/** The recommendation card: title, why, what each device needs, and its button(s). */
function cardEl(kind: Kind, selected: Set<DeviceId>, ...actions: (HTMLElement | null)[]): HTMLElement {
  const c = ob.card(kind, selected, CURRENT);
  return h('div.onb-card', {},
    h('h2', { text: c.title }),
    h('p', { text: c.why }),
    c.need ? h('p.onb-need', { text: c.need }) : null,
    ...actions);
}

/** The checklist's lines (no title): "On each of them:", a line per other device, the iCloud note. */
function checklistEl(selected: Set<DeviceId>, kind: Kind): HTMLElement {
  const { lines, note } = ob.checklist(selected, CURRENT, kind);
  return h('div.onb-checklist', {},
    h('p', { text: ob.CHECKLIST_SUB }),
    h('ul', {}, lines.map((l) => h('li', {}, icon(l.id), h('div', {}, h('b', { text: l.label }), h('div', { text: l.text }))))),
    note ? h('p.hint', { text: note }) : null);
}

function heading(tag: 'h1' | 'h3', text: string): HTMLElement {
  return h(tag + '.onb-title', { text, tabindex: '-1' });
}

/** Step 1, the same at first run and in Library Storage. */
function step1(selected: Set<DeviceId>, next: () => void, extra: HTMLElement | null): HTMLElement[] {
  return [
    heading('h1', ob.STEP1_TITLE),
    h('p.onb-sub', { text: ob.STEP1_SUB }),
    chips(selected),
    h('div.onb-buttons', {},
      h('button.primary', { type: 'button', text: 'Continue', onclick: next }),
      h('button.link', { type: 'button', text: ob.justThis(CURRENT), onclick: () => {
        selected.clear(); selected.add(CURRENT); next();
      } }),
      extra),
  ];
}

function focusTitle(root: HTMLElement) { root.querySelector<HTMLElement>('.onb-title')?.focus(); }

// ---- first run ----

/** The first-run card in #welcome. `opened` shows the library once it is open. */
export async function showWelcome(root: HTMLElement, info: Info, opened: () => void) {
  const selected = new Set<DeviceId>([CURRENT]);
  const drive = await driveAvailable();
  let path = info.library ?? '';
  let error = info.error ? `Couldn't open the library: ${info.error}` : '';
  let folderOpen = false;   // "Use a Folder on This Computer" under a Google Drive recommendation

  const logo = () => h('img', { src: '/logo.png', alt: '', width: '72', height: '72' });
  const errorEl = () => error ? h('p.error', { role: 'alert', text: error }) : null;

  function done() {
    if (ob.others(selected, CURRENT).length) localStorage.setItem(PENDING, JSON.stringify([...selected]));
    else localStorage.removeItem(PENDING);
    opened();
  }

  function folderPart(primary: boolean): HTMLElement[] {
    const input = h('input', { type: 'text', value: path, placeholder: 'Library folder', spellcheck: 'false', 'aria-label': 'Library folder',
      oninput: (e: Event) => { path = (e.target as HTMLInputElement).value; } }) as HTMLInputElement;
    return [
      h('div.row', {}, input, h('button', { type: 'button', text: 'Choose…', onclick: async () => {
        const dir = await openDialog({ directory: true, title: 'Library folder' });
        if (typeof dir === 'string') { path = dir; input.value = dir; }
      } })),
      h(primary ? 'button.primary' : 'button', { type: 'button', text: 'Use This Folder', onclick: async () => {
        try { await api.chooseLibrary(path); done(); }
        catch (e) { error = String(e); render2(); }
      } }),
    ];
  }

  const unavailable = () => drive ? null : h('p.hint', { text: 'Google sign-in isn’t built into this copy of Lunta.' });
  const signIn = async () => { if (await chooseDriveAtStart()) done(); };

  function render1() {
    fill(root, logo(), ...step1(selected, () => { folderOpen = false; render2(); }, null), errorEl());
    focusTitle(root);
  }

  function render2() {
    const kind = ob.recommend(selected, CURRENT);
    const card = kind === 'drive'
      ? cardEl(kind, selected, unavailable(), h('button.primary', { type: 'button', text: ob.card(kind, selected, CURRENT).button, disabled: !drive, onclick: signIn }))
      : cardEl(kind, selected, ...folderPart(true));
    const other = kind === 'drive'
      ? [h('button.link', { type: 'button', text: 'Use a Folder on This Computer', 'aria-expanded': String(folderOpen),
          onclick: () => { folderOpen = !folderOpen; render2(); } }),
         folderOpen ? h('div.onb-folder', {},
           h('p.hint', { text: 'Any folder. To share it with other computers, pick one that syncs: in Google Drive for desktop, Dropbox or OneDrive. Each computer writes only its own change log in it, so syncing never conflicts.' }),
           ...folderPart(false)) : null]
      : [h('button.link', { type: 'button', text: 'Use Google Drive Instead', disabled: !drive, onclick: signIn }), unavailable()];
    fill(root,
      logo(),
      card,
      h('div.onb-other', {}, h('h4', { text: 'Other choices' }), ...other),
      errorEl(),
      h('p.onb-foot', { text: ob.FOOTER }),
      h('div.onb-buttons', {}, h('button', { type: 'button', text: 'Back', onclick: render1 })));
    root.querySelector<HTMLElement>('.onb-card h2')?.setAttribute('tabindex', '-1');
    root.querySelector<HTMLElement>('.onb-card h2')?.focus();
  }

  render1();
}

// ---- after the library opened: the checklist ----

/** "Looking for your library in Google Drive…", then "Found your library in Google Drive: N papers."
 *  while a library in Google Drive has its first sync. */
function foundLine(): HTMLElement {
  const line = h('p.onb-found', { role: 'status' });
  let settled = false;
  const stop = watchDrive(async (s: DriveStatus) => {
    if (settled || s.storage !== 'drive') return;
    if (s.syncing || !s.last_sync_ms) { line.textContent = ob.LOOKING; return; }
    settled = true; stop();
    const n = await api.sidebar().then((x) => x.all).catch(() => 0);
    line.textContent = n ? ob.found(n) : '';
  });
  return line;
}

/** At first run, once the library is open: what to do on the other devices chosen in step 1. */
export function checklistAfterStart(storage: 'drive' | 'folder') {
  const saved = localStorage.getItem(PENDING);
  localStorage.removeItem(PENDING);
  if (storage !== 'drive') return;   // the checklist's words are for Google Drive; a folder is shared by the user's own means
  const selected = new Set<DeviceId>(saved ? JSON.parse(saved) : [CURRENT]);
  if (!ob.others(selected, CURRENT).length) {
    // no checklist: the first sync's progress, then what it found, in the status bar
    let looking = false;
    const stop = watchDrive(async (s) => {
      if (s.syncing || !s.last_sync_ms) { if (!looking) status(ob.LOOKING, 'busy', true); looking = true; return; }
      stop();
      const n = await api.sidebar().then((x) => x.all).catch(() => 0);
      if (n) status(ob.found(n)); else if (looking) status('');
    });
    return;
  }
  const close = () => back.remove();
  const back = h('div.modal-back', {},
    h('div.modal.onb-modal', { role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'onb-checklist-title' },
      h('h3#onb-checklist-title', { text: ob.CHECKLIST_TITLE, tabindex: '-1' }),
      foundLine(),
      checklistEl(selected, 'drive'),
      h('div.buttons', {},
        h('button', { type: 'button', text: 'Copy', onclick: () => copy(ob.shareText(selected, CURRENT, 'drive'), 'the steps') }),
        h('button.primary', { type: 'button', text: 'Done', onclick: close }))));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);
  back.querySelector<HTMLElement>('h3')?.focus();
}

// ---- Library Storage › Choose Devices… ----

export interface StorageActions {
  storage: 'drive' | 'folder';
  driveAvailable: boolean;
  moveToDrive: () => void;
  moveToFolder: () => void;
}

/** Steps 1 and 2 over Library Storage: where the library should be for the chosen devices, the
 *  move there when it isn't, and the checklist. */
export function chooseDevicesDialog(a: StorageActions) {
  const selected = new Set<DeviceId>([CURRENT]);
  const body = h('div.onb-dialog');
  const close = () => back.remove();
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.onb-modal', { role: 'dialog', 'aria-modal': 'true', 'aria-label': ob.HELPER_TITLE }, body));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);

  function render1() {
    fill(body, ...step1(selected, render2, h('button', { type: 'button', text: 'Cancel', onclick: close })));
    focusTitle(body);
  }

  function render2() {
    const kind = ob.recommend(selected, CURRENT);
    const here = (kind === 'drive' && a.storage === 'drive') || (kind === 'this' && a.storage === 'folder');
    const hasOthers = ob.others(selected, CURRENT).length > 0;
    const move = kind === 'drive'
      ? h('button.primary', { type: 'button', text: 'Move to Google Drive…', disabled: !a.driveAvailable, onclick: () => { close(); a.moveToDrive(); } })
      : h('button.primary', { type: 'button', text: 'Move to a Folder on This Computer…', onclick: () => { close(); a.moveToFolder(); } });
    fill(body,
      here
        ? h('h3.onb-title', { text: ob.alreadyIn(kind, CURRENT), tabindex: '-1' })
        : cardEl(kind, selected, kind === 'drive' && !a.driveAvailable ? h('p.hint', { text: 'Google sign-in isn’t built into this copy of Lunta.' }) : null, move),
      hasOthers ? h('h4', { text: ob.CHECKLIST_TITLE }) : null,
      hasOthers ? checklistEl(selected, kind) : null,
      h('div.buttons', {},
        h('button', { type: 'button', text: 'Back', onclick: render1 }),
        h('span', { style: 'flex:1' }),
        hasOthers ? h('button', { type: 'button', text: 'Copy', onclick: () => copy(ob.shareText(selected, CURRENT, kind), 'the steps') }) : null,
        h('button' + (here ? '.primary' : ''), { type: 'button', text: 'Done', onclick: close })));
    const t = body.querySelector<HTMLElement>('.onb-title, .onb-card h2');
    t?.setAttribute('tabindex', '-1'); t?.focus();
  }

  render1();
}
