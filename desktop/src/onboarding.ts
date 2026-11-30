// Device-first onboarding: which devices Lunta will be used on decides where the library should be.
// The decision and the words are the same on every platform (the shared onboarding spec); this
// module is pure (no DOM, no Tauri) so that tests/onboarding.test.ts can run it with node.

export type DeviceId = 'iphone' | 'mac' | 'windows' | 'linux' | 'android';
export type Kind = 'this' | 'drive' | 'icloud';

/** The devices, in the order they are shown. */
export const DEVICES: { id: DeviceId; label: string }[] = [
  { id: 'iphone', label: 'iPhone or iPad' },
  { id: 'mac', label: 'Mac' },
  { id: 'windows', label: 'Windows' },
  { id: 'linux', label: 'Linux' },
  { id: 'android', label: 'Android' },
];

export function label(id: DeviceId): string {
  return DEVICES.find((d) => d.id === id)!.label;
}

/** This app's device, from the web view's user agent: "Windows" or "Linux". */
export function currentDevice(userAgent: string): DeviceId {
  return /windows/i.test(userAgent) ? 'windows' : 'linux';
}

/** "this computer" (Windows, Linux), "this Mac", "this iPhone", "this phone" (Android). */
export function thisDevice(current: DeviceId): string {
  switch (current) {
    case 'mac': return 'this Mac';
    case 'iphone': return 'this iPhone';
    case 'android': return 'this phone';
    default: return 'this computer';
  }
}

const capital = (s: string) => s.replace(/\b\w/g, (c) => c.toUpperCase());

/** "Just This Computer", "Just This Mac", "Just This Phone". */
export function justThis(current: DeviceId): string {
  return `Just ${capital(thisDevice(current))}`;
}

/** The chosen devices in the shown order, always with the current one. */
export function normalize(selected: Iterable<DeviceId>, current: DeviceId): DeviceId[] {
  const set = new Set<DeviceId>(selected);
  set.add(current);
  return DEVICES.map((d) => d.id).filter((id) => set.has(id));
}

/** Where the library should be: only this device, Google Drive, or iCloud Drive (Apple devices only). */
export function recommend(selected: Iterable<DeviceId>, current: DeviceId): Kind {
  const all = normalize(selected, current);
  if (all.length === 1) return 'this';
  if (all.some((id) => id === 'windows' || id === 'linux' || id === 'android')) return 'drive';
  return 'icloud';
}

/** The devices other than this one. */
export function others(selected: Iterable<DeviceId>, current: DeviceId): DeviceId[] {
  return normalize(selected, current).filter((id) => id !== current);
}

/** "A", "A and B", "A, B and C". */
export function joinList(items: string[]): string {
  if (items.length <= 1) return items.join('');
  return `${items.slice(0, -1).join(', ')} and ${items[items.length - 1]}`;
}

const isApple = (id: DeviceId) => id === 'iphone' || id === 'mac';

export const STEP1_TITLE = 'Which devices will you use Lunta on?';
export const STEP1_SUB = 'Choose all that apply. Lunta then suggests where to keep your library so that all of them see it.';
export const THIS_DEVICE = 'This device';
export const FOOTER = 'Lunta has no server and no account: your papers, highlights and notes go only to the place you choose.';

export interface Card { title: string; why: string; need: string | null; button: string }

/** The recommendation card's words. */
export function card(kind: Kind, selected: Iterable<DeviceId>, current: DeviceId): Card {
  const all = normalize(selected, current);
  if (kind === 'icloud') return {
    title: 'Use iCloud Drive',
    why: 'All your devices are Apple’s, so iCloud Drive keeps them in sync by itself.',
    need: 'On each device, be signed in to iCloud with iCloud Drive turned on.',
    button: 'Use iCloud Drive',
  };
  if (kind === 'drive') {
    const notApple = all.filter((id) => !isApple(id)).map(label);
    return {
      title: 'Use Google Drive on every device',
      why: all.some(isApple)
        ? `iCloud doesn’t reach ${joinList(notApple)}, so all your devices use Google Drive.`
        : `Google Drive keeps ${joinList(all.map(label))} in sync.`,
      need: 'Sign in with the same Google account on each device. Lunta keeps your library in a “Lunta” folder in your Drive and sees only its own files.',
      button: 'Sign In with Google…',
    };
  }
  const later = isApple(current) ? 'iCloud or Google Drive' : 'Google Drive';
  return {
    title: `Keep it on ${thisDevice(current)}`,
    why: `With one device there’s nothing to sync. You can move the library to ${later} later, in Library Storage.`,
    need: null,
    button: 'Continue',
  };
}

/** What to choose on the other devices. */
export function choiceWords(kind: Kind): string {
  return kind === 'icloud'
    ? 'iCloud Drive (it finds your library by itself)'
    : 'Google Drive, signed in with the same Google account';
}

export const CHECKLIST_TITLE = 'On your other devices';
export const CHECKLIST_SUB = 'On each of them:';
export const ALREADY_ICLOUD = 'Already using Lunta there with iCloud? Move it: on the Mac, Lunta › Library Storage… › Move to Google Drive…; on iPhone or iPad, Library Storage… at the end of the library’s list › Move to Google Drive…';

/** One checklist line for another device. */
export function checklistLine(id: DeviceId, kind: Kind): string {
  const get = id === 'iphone'
    ? 'Install Lunta from the App Store'
    : 'Download Lunta from getlunta.app/download.html';
  return `${get}, open it and choose ${choiceWords(kind)}.`;
}

/** The checklist: a line per other device, and the iCloud note when Apple devices move to Google Drive. */
export function checklist(selected: Iterable<DeviceId>, current: DeviceId, kind: Kind):
  { lines: { id: DeviceId; label: string; text: string }[]; note: string | null } {
  const rest = others(selected, current);
  return {
    lines: rest.map((id) => ({ id, label: label(id), text: checklistLine(id, kind) })),
    note: kind === 'drive' && rest.some(isApple) ? ALREADY_ICLOUD : null,
  };
}

/** The text Copy puts on the clipboard. */
export function shareText(selected: Iterable<DeviceId>, current: DeviceId, kind: Kind): string {
  const { lines, note } = checklist(selected, current, kind);
  return ['Setting up Lunta on my other devices:', ...lines.map((l) => `• ${l.label}: ${l.text}`), ...(note ? [note] : [])].join('\n');
}

export const LOOKING = 'Looking for your library in Google Drive…';
export function found(papers: number): string {
  return `Found your library in Google Drive: ${papers} paper${papers === 1 ? '' : 's'}.`;
}

export const HELPER_TITLE = 'Using Lunta on more devices?';
export const HELPER_TEXT = 'Tell Lunta which devices you use and it says where your library should be, and how to move it.';
export const HELPER_BUTTON = 'Choose Devices…';

/** "Your library is already in <place>." */
export function alreadyIn(kind: Kind, current: DeviceId): string {
  const place = kind === 'drive' ? 'Google Drive' : kind === 'icloud' ? 'iCloud Drive' : `a folder on ${thisDevice(current)}`;
  return `Your library is already in ${place}.`;
}
