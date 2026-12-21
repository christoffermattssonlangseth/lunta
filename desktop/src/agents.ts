// Connect AI Agents… (Windows, Linux), as on the Mac (apple/Mac/AgentConnect.swift): adds Lunta's MCP
// server (lunta-mcp, shipped beside the app) to Claude Code, Claude Desktop, Codex or Cursor, so an
// agent can search, read, cite, add and annotate papers. Backend: src-tauri/src/agents.rs.
import { invoke } from '@tauri-apps/api/core';
import { h, fill, copy } from './ui';

interface Client { id: string; name: string; connected: boolean; missing: string | null }
interface Status { server: string; serverFound: boolean; clients: Client[]; configJson: string; cli: boolean | null }

export async function agentsDialog() {
  let st: Status | null = null;
  let message = '', isError = false, working: string | null = null;
  const body = h('div.citations-body');
  const close = () => back.remove();
  const back = h('div.modal-back', { onmousedown: (e: MouseEvent) => { if (e.target === back) close(); } },
    h('div.modal.citations', {},
      h('h3', { text: 'Connect AI Agents' }),
      body,
      h('div.buttons', {},
        h('span', { style: 'flex:1' }),
        h('button.primary', { text: 'Done', onclick: () => close() }))));
  back.addEventListener('keydown', (e) => { if ((e as KeyboardEvent).key === 'Escape') close(); });
  document.body.append(back);

  async function refresh() {
    try { st = await invoke<Status>('agents_status'); } catch (e) { message = String(e); isError = true; }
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
