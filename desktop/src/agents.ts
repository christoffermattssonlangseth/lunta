// Connect AI Agents… (Windows, Linux), as on the Mac (apple/Mac/AgentConnect.swift): adds Lunta's MCP
// server (lunta-mcp, shipped beside the app) to Claude Code, Claude Desktop, Codex or Cursor, so an
// agent can search, read, cite, add and annotate papers. Backend: src-tauri/src/agents.rs.
import { invoke } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { h, fill, copy } from './ui';

interface Client { id: string; name: string; connected: boolean; missing: string | null }
interface Status { server: string; serverFound: boolean; clients: Client[]; configJson: string; cli: boolean | null }

export async function agentsDialog() {
  let st: Status | null = null;
  let folders: string[] = [];
  let message = '', isError = false, working: string | null = null;
  const body = h('div.citations-body');
  const close = () => back.remove();
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.citations', {},
      h('h3', { text: 'Connect AI Agents' }),
      body,
      h('div.buttons', {},
        h('button', { text: 'Agent Changes…', onclick: () => { close(); agentChangesDialog(); } }),
        h('span', { style: 'flex:1' }),
        h('button.primary', { text: 'Done', onclick: () => close() }))));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);

  async function refresh() {
    try { st = await invoke<Status>('agents_status'); } catch (e) { message = String(e); isError = true; }
    try { folders = await invoke<string[]>('agents_folders'); } catch { folders = []; }
    render();
  }

  async function set(c: Client, on: boolean) {
    working = c.id; message = ''; isError = false; render();
    try { message = await invoke<string>('agents_set', { id: c.id, on }); }
    catch (e) { message = String(e); isError = true; }
    working = null;
    await refresh();
  }

  async function installCli() {
    try { message = await invoke<string>('agents_install_cli'); isError = false; }
    catch (e) { message = String(e); isError = true; }
    await refresh();
  }

  // Manuscript Folders: where Lunta reads a manuscript file for an agent (core/src/agent_folders.rs)
  async function addFolder() {
    const dir = await openDialog({ directory: true, title: 'Approve a folder for AI agents' });
    if (typeof dir !== 'string') return;
    try { folders = await invoke<string[]>('agents_add_folder', { dir }); message = ''; isError = false; }
    catch (e) { message = String(e); isError = true; }
    render();
  }

  async function removeFolder(dir: string) {
    try { folders = await invoke<string[]>('agents_remove_folder', { dir }); message = ''; isError = false; }
    catch (e) { message = String(e); isError = true; }
    render();
  }

  function foldersSection() {
    return h('div', {},
      h('div.cite-step', {},
        h('div.cite-text', {},
          h('strong', { text: 'Manuscript Folders' }),
          h('div', { style: 'color:var(--dim)', text: folders.length
            ? 'Lunta reads manuscript files for agents only from these folders, never from the library folder.'
            : 'No folder yet: agents can pass a manuscript’s text, but Lunta reads no files for them.' })),
        h('div.cite-actions', {}, h('button', { text: 'Add Folder…', onclick: addFolder }))),
      ...folders.map((f) => h('div.cite-step', {},
        h('div.cite-text.zotero-path', { text: f }),
        h('div.cite-actions', {}, h('button', { text: 'Remove', onclick: () => removeFolder(f) })))),
      h('p.cite-text', { style: 'color:var(--dim);font-size:12px', text: 'This limits what Lunta reads for an agent. An agent with its own shell or file access reads files without Lunta.' }));
  }

  function row(c: Client) {
    const right = working === c.id
      ? h('span.spinner')
      : c.connected
        ? h('span', {}, h('span', { text: '✓ Connected ' }), h('button', { text: 'Remove', onclick: () => set(c, false) }))
        : h('button.primary', { text: 'Connect', disabled: !!c.missing || !st?.serverFound, title: c.missing ?? '', onclick: () => set(c, true) });
    return h('div.cite-step', {},
      h('div.cite-text', {}, h('strong', { text: c.name }), c.missing ? h('div.cite-problem', { text: c.missing }) : ''),
      h('div.cite-actions', {}, right));
  }

  function render() {
    if (!st) { fill(body, h('p', { text: 'Looking…' })); return; }
    fill(body,
      h('p.cite-text', { text: 'Give an AI agent access to your papers: it can search and read them, cite them, add new papers, and tag, collect or annotate them. Its changes show up here and on your other devices.' }),
      st.serverFound ? '' : h('p.cite-problem', { text: `The agent server isn't where it should be (${st.server}). Reinstall Lunta.` }),
      ...st.clients.map(row),
      foldersSection(),
      st.cli === null ? '' : h('div.cite-step', {},
        h('div.cite-text', {}, h('strong', { text: 'Command-line tool' }), h('div', { text: 'lunta search … · lunta read <id> … · lunta cite <id>' })),
        h('div.cite-actions', {}, st.cli ? h('span', { text: '✓ Installed' }) : h('button.primary', { text: 'Install', disabled: !st.serverFound, onclick: installCli }))),
      h('details', {},
        h('summary', { text: 'Other apps (any MCP client)' }),
        h('p.cite-text', { text: 'Add this server to the app’s MCP settings:' }),
        h('pre', { text: st.configJson }),
        h('div', {}, h('button', { text: 'Copy Configuration', onclick: () => copy(st!.configJson, 'the configuration') }))),
      message ? h(isError ? 'p.cite-problem' : 'p.cite-message', { text: message }) : '',
      h('p.cite-text', { style: 'color:var(--dim)', text: 'Agents run on this computer and reach the library only through Lunta’s server. What they read is sent to the AI service you use, as with anything you share with it.' }));
  }

  render();
  await refresh();
}

// Agent Changes… (as on the Mac, apple/Shared/AgentChanges.swift): what agents changed, from their
// own change logs, in runs, with Undo for one change or a run (core/src/agent_changes.rs). Undo
// writes what was before as this computer; what was changed again since is left, and said so.
interface AgentChange {
  id: string; at: number; paper_id: string; paper_title: string; kind: string;
  summary: string; before: string; after: string; state: 'can_undo' | 'undone' | 'changed_since' | 'cant_undo';
}
interface AgentRun { id: string; agent: string; start: number; end: number; summary: string; changes: AgentChange[]; can_undo: boolean }
interface AgentUndo { undone: string[]; skipped: [string, string][] }

let onAgentUndo: () => void = () => {};
/** Called after an undo (the library list reloads). */
export function setAgentUndoReload(f: () => void) { onAgentUndo = f; }

export async function agentChangesDialog() {
  let runs: AgentRun[] | null = null;
  let message = '', isError = false, working: string | null = null;
  const body = h('div.agent-changes');
  const close = () => back.remove();
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.citations', { style: 'width:620px' },
      h('h3', { text: 'Agent Changes' }),
      body,
      h('div.buttons', {},
        h('span', { style: 'flex:1' }),
        h('button.primary', { text: 'Done', onclick: () => close() }))));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);

  async function load() {
    try { runs = await invoke<AgentRun[]>('agent_changes'); } catch (e) { message = String(e); isError = true; runs = []; }
    render();
  }

  async function undo(cmd: string, args: Record<string, unknown>, key: string) {
    working = key; message = ''; isError = false; render();
    try {
      const r = await invoke<AgentUndo>(cmd, args);
      const n = r.undone.length;
      message = (n ? `${n} change${n === 1 ? '' : 's'} undone.` : 'Nothing was undone.')
        + (r.skipped.length ? ' Left as they are: ' + r.skipped.map(([s, why]) => (s ? `${s} (${why.toLowerCase()})` : why)).join('; ') + '.' : '');
      if (n) onAgentUndo();
    } catch (e) { message = String(e); isError = true; }
    working = null;
    await load();
  }

  const time = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const day = (ms: number) => new Date(ms).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });

  function change(c: AgentChange) {
    const ba = !c.before && !c.after ? ''
      : !c.before ? c.after
      : !c.after ? `Was: ${c.before}`
      : (c.before.includes('\n') || c.after.includes('\n')) ? `Before: ${c.before}\nAfter: ${c.after}`
      : `${c.before} → ${c.after}`;
    const right = c.state === 'can_undo'
      ? (working === c.id ? h('span.spinner') : h('button', { text: 'Undo', disabled: !!working, onclick: () => undo('undo_agent_changes', { ids: [c.id] }, c.id) }))
      : h('span', { style: 'color:var(--dim)', text: c.state === 'undone' ? 'Undone' : c.state === 'changed_since' ? 'Changed since' : 'Can’t be undone',
          title: c.state === 'changed_since' ? 'This was changed again after the agent changed it, so Undo leaves it as it is.' : '' });
    return h('div.cite-step', {},
      h('div.cite-text', {},
        h('div', { text: c.summary, style: c.state === 'undone' ? 'text-decoration:line-through' : '' }),
        ba ? h('div', { style: 'color:var(--dim);font-size:12px;white-space:pre-wrap', text: ba }) : '',
        h('div', { style: 'color:var(--dim);font-size:11px', text: time(c.at) })),
      h('div.cite-actions', {}, right));
  }

  function render() {
    if (!runs) { fill(body, h('p', { text: 'Looking…' })); return; }
    fill(body,
      runs.length ? '' : h('p.cite-text', { text: 'No agent has changed this library yet. Changes an agent makes (tags, folders, notes, details, papers added) are listed here, with Undo.' }),
      h('div', { style: 'max-height:60vh;overflow:auto' }, ...runs.map((r) =>
        h('div', { style: 'margin-bottom:14px' },
          h('div', { style: 'display:flex;align-items:baseline;gap:8px' },
            h('strong', { text: day(r.start) + (r.end - r.start >= 60000 ? ` – ${time(r.end)}` : '') }),
            h('span', { style: 'flex:1;color:var(--dim);font-size:12px', text: r.summary }),
            r.changes.length > 1
              ? (working === r.id ? h('span.spinner') : h('button', { text: 'Undo All', disabled: !r.can_undo || !!working, onclick: () => undo('undo_agent_run', { id: r.id }, r.id) }))
              : ''),
          ...r.changes.map(change)))),
      message ? h(isError ? 'p.cite-problem' : 'p.cite-message', { text: message }) : '');
  }

  render();
  await load();
}
