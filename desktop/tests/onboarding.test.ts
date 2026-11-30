// node --test tests/ (Node 22.18+ runs TypeScript as is)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { recommend, card, checklist, shareText, currentDevice, justThis, joinList, normalize, found, alreadyIn } from '../src/onboarding.ts';

test('the current device', () => {
  assert.equal(currentDevice('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Edg/120'), 'windows');
  assert.equal(currentDevice('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15'), 'linux');
  assert.equal(justThis('windows'), 'Just This Computer');
  assert.equal(justThis('android'), 'Just This Phone');
  assert.equal(justThis('mac'), 'Just This Mac');
});

test('the decision', () => {
  assert.equal(recommend([], 'windows'), 'this');
  assert.equal(recommend(['windows'], 'windows'), 'this');
  assert.equal(recommend(['linux'], 'windows'), 'drive');
  assert.equal(recommend(['iphone'], 'linux'), 'drive');
  assert.equal(recommend(['iphone'], 'mac'), 'icloud');
  assert.equal(recommend(['mac', 'android'], 'iphone'), 'drive');
  assert.deepEqual(normalize(['android', 'iphone'], 'linux'), ['iphone', 'linux', 'android']);
});

test('the card', () => {
  assert.equal(joinList(['A', 'B', 'C']), 'A, B and C');
  assert.equal(card('drive', ['iphone', 'mac'], 'windows').why, 'iCloud doesn’t reach Windows, so all your devices use Google Drive.');
  assert.equal(card('drive', ['iphone', 'linux', 'android'], 'windows').why, 'iCloud doesn’t reach Windows, Linux and Android, so all your devices use Google Drive.');
  assert.equal(card('drive', ['android'], 'linux').why, 'Google Drive keeps Linux and Android in sync.');
  assert.equal(card('drive', ['android'], 'linux').button, 'Sign In with Google…');
  const one = card('this', [], 'windows');
  assert.equal(one.title, 'Keep it on this computer');
  assert.equal(one.why, 'With one device there’s nothing to sync. You can move the library to Google Drive later, in Library Storage.');
  assert.equal(card('this', [], 'mac').why, 'With one device there’s nothing to sync. You can move the library to iCloud or Google Drive later, in Library Storage.');
});

test('the checklist and its text', () => {
  const c = checklist(['iphone', 'android'], 'windows', 'drive');
  assert.deepEqual(c.lines.map((l) => l.id), ['iphone', 'android']);
  assert.equal(c.lines[0].text, 'Install Lunta from the App Store, open it and choose Google Drive, signed in with the same Google account.');
  assert.equal(c.lines[1].text, 'Download Lunta from getlunta.app/download.html, open it and choose Google Drive, signed in with the same Google account.');
  assert.ok(c.note?.startsWith('Already using Lunta there with iCloud?'));
  assert.equal(checklist(['android'], 'linux', 'drive').note, null);
  assert.equal(checklist([], 'linux', 'this').lines.length, 0);
  assert.equal(shareText(['linux'], 'windows', 'drive'),
    'Setting up Lunta on my other devices:\n• Linux: Download Lunta from getlunta.app/download.html, open it and choose Google Drive, signed in with the same Google account.');
  assert.equal(found(412), 'Found your library in Google Drive: 412 papers.');
  assert.equal(alreadyIn('this', 'windows'), 'Your library is already in a folder on this computer.');
});
