// Explain with the reader's API key. The key field is write-only. The Rust side selects the
// account and checks permission for the saved service again before asking it.
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import type { Annotation, PageSelection } from './api';
import { h, status } from './ui';

interface Preferences {
  provider: string; chatgpt_model: string; custom_name: string; custom_url: string;
  custom_model: string; custom_format: string; about_me: string;
}
interface Service {
  service: string; name: string; recipient: string; saved: boolean; unavailable: boolean; problem: string | null;
  consent: boolean | null; has_choices: boolean;
}

export const explanationStatus = (paper: string | null, prefs: Preferences | null = null) =>
  invoke<Service>('explanation_status', { paper, prefs });

export const explainPassage = (paper: string, selection: PageSelection, equation: string, service: string) =>
  invoke<Annotation>('explain_passage', { paper, selection, equation, service });

export async function explanationSettings() {
  let prefs: Preferences;
  try { prefs = await invoke<Preferences>('explanation_settings'); }
  catch (e) { status(String(e), 'error'); return; }
  const field = (label: string, control: HTMLElement) => h('label.f', {}, label, control);
  const input = (value: string, placeholder: string) => h('input', { type: 'text', value, placeholder, spellcheck: 'false' }) as HTMLInputElement;
  const select = (value: string, choices: string[][]) => h('select', {},
    choices.map(([v, text]) => h('option', { value: v, text, selected: v === value }))) as HTMLSelectElement;
  const provider = select(prefs.provider, [['claude', 'Claude Opus 5.6'], ['chatgpt', 'ChatGPT'], ['custom', 'Another Service']]);
  const chatgpt = input(prefs.chatgpt_model, 'gpt-6.2-astra');
  const chatgptField = field('OpenAI model', chatgpt);
  const name = input(prefs.custom_name, 'e.g. Codon');
  const url = input(prefs.custom_url, 'https://…/v1');
  const format = select(prefs.custom_format, [['openai', 'OpenAI-compatible'], ['anthropic', 'Anthropic-compatible']]);
  const model = input(prefs.custom_model, 'Model name at the service');
  const custom = h('div.ex-custom', {},
    h('div.cols', {}, field('Name', name), field('API format', format)),
    field('API address', url), field('Model', model));
  const about = h('textarea', { rows: 2, placeholder: 'e.g. Neuroscientist, little statistics' }, prefs.about_me) as HTMLTextAreaElement;
  const key = h('input', { type: 'password', autocomplete: 'new-password', spellcheck: 'false' }) as HTMLInputElement;
  const keyHint = h('span.hint', { role: 'status' });
  const remove = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const removeField = h('label.chk', {}, remove, 'Remove saved key');
  remove.onchange = () => { key.disabled = remove.checked; if (remove.checked) key.value = ''; };
  const getKey = h('button.link', { type: 'button', text: 'Get a key', onclick: () =>
    openUrl(provider.value === 'claude' ? 'https://console.anthropic.com/settings/keys' : 'https://platform.openai.com/api-keys')
      .catch((e) => { error.textContent = String(e); }) });
  const forget = h('input', { type: 'checkbox' }) as HTMLInputElement;
  const forgetField = h('label.chk', {}, forget, 'Ask again for all papers with this service');
  const error = h('div.ex-error', { role: 'alert' });
  const values = (): Preferences => ({
    provider: provider.value, chatgpt_model: chatgpt.value.trim(), custom_name: name.value.trim(), custom_url: url.value.trim(),
    custom_format: format.value, custom_model: model.value.trim(), about_me: about.value.trim(),
  });

  // A key typed for one service must never follow a change of address or provider.
  let revision = 0, timer: number | undefined;
  function changed() {
    const current = ++revision;
    const other = provider.value === 'custom';
    custom.hidden = !other;
    chatgptField.hidden = provider.value !== 'chatgpt';
    getKey.hidden = other;
    key.value = '';
    key.disabled = remove.checked = forget.checked = false;
    removeField.hidden = forgetField.hidden = true;
    keyHint.textContent = error.textContent = '';
    key.placeholder = other ? 'If the service needs one' : provider.value === 'claude' ? 'sk-ant-…' : 'sk-…';
    clearTimeout(timer);
    timer = window.setTimeout(async () => {
      try {
        const s = await explanationStatus(null, values());
        if (revision !== current) return;
        keyHint.textContent = s.unavailable ? 'The secret store is locked or unavailable.' : s.saved ? 'A key is saved on this computer.' : 'No key saved.';
        removeField.hidden = !s.saved;
        forgetField.hidden = !s.has_choices;
        if (s.saved) key.placeholder = 'Leave blank to keep the saved key';
      } catch (e) { if (revision === current) error.textContent = String(e); }
    }, other ? 300 : 0);
  }
  provider.onchange = url.oninput = changed;
  const save = h('button.primary', { type: 'submit', text: 'Save' }) as HTMLButtonElement;
  const close = () => { clearTimeout(timer); key.value = ''; back.remove(); };
  async function submit(e: Event) {
    e.preventDefault();
    if (save.disabled) return;
    save.disabled = true;
    try {
      await invoke('save_explanation_settings', { prefs: values(), key: remove.checked ? '' : key.value.trim() || null, forget: forget.checked });
      close();
    } catch (e) { error.textContent = String(e); save.disabled = false; }
  }
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('form.modal.editor.ex-settings', { onsubmit: submit },
      h('h3', { text: 'Explanations' }),
      h('p.hint', { text: 'Select a passage in the reading view and choose Explain. Lunta asks before sharing a paper. Your service may charge your account.' }),
      field('Explain with', provider), chatgptField, custom,
      field('API key', key), h('div.ex-key', {}, keyHint, removeField, h('div.spacer'), getKey),
      field('About me', about),
      h('p.hint', { text: 'The service gets this description with the passage so it can tailor the explanation to you.' }),
      forgetField, error,
      h('div.buttons', {}, h('button', { type: 'button', text: 'Cancel', onclick: close }), save)));
  back.onkeydown = (e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } };
  document.body.append(back);
  changed();
  provider.focus();
}

/** Escape and clicking outside leave this paper undecided. Both button choices are remembered. */
export async function explanationConsent(paper: string, s: Service): Promise<boolean> {
  if (s.consent !== null) return s.consent;
  const allow = await new Promise<boolean | null>((resolve) => {
    const done = (answer: boolean | null) => { back.remove(); resolve(answer); };
    const yes = h('button.primary', { text: 'Explain', onclick: () => done(true) });
    const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) done(null); } },
      h('div.modal.ex-consent', { role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'ex-ask' },
        h('h3#ex-ask', { text: `Explain with ${s.name}?` }),
        h('div', { text: `The passage, the text around it and the paper's title and abstract go to ${s.recipient}.` }),
        h('div.hint', { text: 'If you filled in About me, that goes too. You can reset this choice in Settings › Explanations.' }),
        h('div.buttons', {}, h('button', { text: 'Not for This Paper', onclick: () => done(false) }), yes)));
    back.onkeydown = (e) => { if (e.key === 'Escape') { e.stopPropagation(); done(null); } };
    document.body.append(back);
    yes.focus();
  });
  if (allow === null) return false;
  await invoke('set_explanation_consent', { paper, service: s.service, allow });
  return allow;
}
