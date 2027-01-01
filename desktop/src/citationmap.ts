// Citation Map (issue #3; the Mac's is apple/Shared/CitationMapViews.swift): a paper's references and the works
// citing it drawn as a map (src-tauri/src/citationmap.rs, lunta_core::citation_map), grown by exploring a
// paper on it. SVG drawn here, no graph library; where papers go is in citationmap-layout.ts (pure, tested).
// The List view has every action of the map, for the keyboard and screen readers. A missing abstract is looked
// up on selection, with no need to save the paper.
import { openUrl } from '@tauri-apps/plugin-opener';
import { invoke } from '@tauri-apps/api/core';
import { h, fill, status, authorsShort } from './ui';
import { api, type Paper } from './api';
import { modal, connectedHooks, canConnect } from './connected';
import {
  layout, timeline, visible, keyLabels, nodeRadius, nodeLabel, ariaLabel, listGroups, edgePoint, fitView,
  type CitationMap, type MapNode, type Point, type Tick,
} from './citationmap-layout';

/** Whether the map can be made: OpenAlex can be asked about it and it isn't kept from online lookups. */
export const canMap = (p: Paper) => canConnect(p) && !p.no_lookups;

const SVG = 'http://www.w3.org/2000/svg';
function s(tag: string, attrs: Record<string, string | number> = {}, ...kids: (Node | null)[]): SVGElement {
  const el = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  for (const k of kids) if (k) el.append(k);
  return el;
}

const citedTimes = (n: number) => (n === 1 ? 'Cited once' : `Cited ${n.toLocaleString()} times`);
const canAdd = (n: MapNode) => !n.hit.in_library && !!(n.hit.doi || n.hit.pmid);

/** Citation Map… for a library paper. */
export async function openCitationMap(p: Paper) {
  let map: CitationMap | null = null;
  let pos = new Map<string, Point>();
  let showSimilar = false;
  type View = 'network' | 'timeline' | 'list';
  let view: View = localStorage.getItem('citationMap.timeline') === '1' ? 'timeline' : 'network';
  let network = new Map<string, Point>();
  let ticks: Tick[] = [];
  const looking = new Set<string>();
  let selected: string | null = null;
  let view0 = { x: 0, y: 0, k: 1 };
  const busy = new Set<string>();
  const errors = new Map<string, string>();
  const nodeEls = new Map<string, SVGElement>();

  const bar = h('div.citemap-bar');
  const stage = h('div.citemap-stage', {}, h('p.hint', { text: 'Asking OpenAlex…' }));
  const foot = h('div.citemap-foot');
  const { back, close } = modal('Citation Map', h('div', {}, bar, stage), foot);
  back.querySelector('.modal')?.classList.add('citemap-modal');

  const svg = s('svg', { class: 'citemap-svg', role: 'group', 'aria-label': `Citation map of ${p.meta.title}` }) as SVGSVGElement;
  const world = s('g');
  const axis = s('svg', { class: 'citemap-axis', height: 28, width: '100%' });
  const canvas = h('div.citemap-canvas', {}, svg, axis);
  const panel = h('div.citemap-panel', { 'aria-live': 'polite' });
  const list = h('div.citemap-list.connected-list');
  const node = (k: string | null) => (k && map ? map.nodes.find((n) => n.key === k) ?? null : null);

  // ---- pan and zoom (scroll or pinch to zoom, drag the background to pan) ----
  const apply = () => {
    world.setAttribute('transform', `translate(${view0.x} ${view0.y}) scale(${view0.k})`);
    // zoomed in: every paper's label (until then only the key ones, style.css)
    svg.classList.toggle('zoomed', view0.k >= (view === 'timeline' ? 1.1 : 0.9));
    if (view !== 'timeline') return;
    const marks = [s('line', { x1: 0, x2: '100%', y1: 0, y2: 0 })];
    let next = svg.clientWidth + 50;
    for (let i = ticks.length - 1; i >= 0; i--) {
      const x = view0.x + ticks[i].x * view0.k;
      if (x < 0 || x > svg.clientWidth) continue;
      marks.push(s('line', { x1: x, x2: x, y1: 0, y2: 5 }));
      if (next - x < 48) continue;
      const label = s('text', { x, y: 20, 'text-anchor': 'middle' });
      label.textContent = ticks[i].label;
      marks.push(label);
      next = x;
    }
    axis.replaceChildren(...marks);
  };
  const zoomAt = (f: number, cx: number, cy: number) => {
    const k = Math.min(4, Math.max(Math.min(view0.k, 0.15), view0.k * f));
    view0 = { x: cx - (cx - view0.x) * (k / view0.k), y: cy - (cy - view0.y) * (k / view0.k), k };
    apply();
  };
  const fit = () => {
    if (!map) return;
    const shown = visible(map, showSimilar).nodes.map((n) => pos.get(n.key)!).filter(Boolean);
    const pad = view === 'timeline' ? 30 : 0;
    view0 = fitView(shown, Math.max(1, (svg.clientWidth || 640) - pad * 2), Math.max(1, (svg.clientHeight || 440) - pad * 2));
    view0.x += pad; view0.y += pad;
    apply();
  };
  svg.addEventListener('wheel', (e) => {
    e.preventDefault();
    const r = svg.getBoundingClientRect();
    zoomAt(Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0015)), e.clientX - r.left, e.clientY - r.top);
  }, { passive: false });
  let drag: { id: number; x: number; y: number; ox: number; oy: number } | null = null;
  svg.addEventListener('pointerdown', (e) => {
    if ((e.target as Element).closest('.citemap-node') || e.button !== 0) return;
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY, ox: view0.x, oy: view0.y };
    svg.setPointerCapture(e.pointerId); svg.classList.add('panning');
  });
  svg.addEventListener('pointermove', (e) => {
    if (!drag || e.pointerId !== drag.id) return;
    view0 = { ...view0, x: drag.ox + e.clientX - drag.x, y: drag.oy + e.clientY - drag.y }; apply();
  });
  const endDrag = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.id) return;
    const moved = Math.hypot(e.clientX - drag.x, e.clientY - drag.y) > 3;
    drag = null; svg.classList.remove('panning');
    if (!moved && e.type === 'pointerup') select(null); // a click on the background
  };
  svg.addEventListener('pointerup', endDrag);
  svg.addEventListener('pointercancel', endDrag);

  // ---- the map ----
  const drawMap = () => {
    if (!map) return;
    const m = map;
    const { nodes, edges } = visible(m, showSimilar);
    axis.style.display = view === 'timeline' ? 'block' : 'none';
    if (view === 'timeline') {
      ({ points: pos, ticks } = timeline(nodes));
    } else pos = network;
    const r = (n: MapNode) => nodeRadius(n.hit.cited_by, n.seed);
    const byKey = new Map(nodes.map((n) => [n.key, n]));
    const lines = edges.map((e) => {
      const a = pos.get(e.from)!, b = pos.get(e.to)!;
      const p0 = edgePoint(a, b, r(byKey.get(e.from)!) + 1), p1 = edgePoint(b, a, r(byKey.get(e.to)!) + (e.link === 'cites' ? 3 : 1));
      return s('line', {
        class: `citemap-edge ${e.link}`, 'data-from': e.from, 'data-to': e.to,
        x1: p0.x.toFixed(1), y1: p0.y.toFixed(1), x2: p1.x.toFixed(1), y2: p1.y.toFixed(1),
        ...(e.link === 'cites' ? { 'marker-end': 'url(#citemap-arrow)' } : {}),
      });
    });
    nodeEls.clear();
    // the seed first, so Tab starts there
    const order = [...nodes].sort((a, b) => Number(b.seed) - Number(a.seed));
    const keyed = keyLabels(nodes);
    const circles = order.map((n) => {
      const q = pos.get(n.key)!, rad = r(n);
      const label = s('text', { x: q.x, y: q.y + rad + 13, 'text-anchor': 'middle' });
      const name = nodeLabel(n.hit);
      label.textContent = name.length > 16 ? name.slice(0, 15) + '…' : name;
      const tip = s('title'); tip.textContent = n.hit.title;
      const g = s('g', {
        class: `citemap-node ${n.hit.in_library ? 'lib' : 'out'}${n.seed ? ' seed' : ''}${keyed.has(n.key) ? '' : ' minor'}`, tabindex: 0, role: 'button',
        'aria-label': ariaLabel(m, n), 'data-key': n.key,
      }, tip, s('circle', { class: 'ring', cx: q.x, cy: q.y, r: rad + 4 }), s('circle', { class: 'dot', cx: q.x, cy: q.y, r: rad }), label);
      g.addEventListener('click', () => select(n.key));
      g.addEventListener('keydown', (e) => {
        const k = (e as KeyboardEvent).key;
        if (k === 'Enter' || k === ' ') { e.preventDefault(); select(n.key); }
      });
      nodeEls.set(n.key, g);
      return g;
    });
    const defs = s('defs', {}, s('marker', { id: 'citemap-arrow', viewBox: '0 0 10 10', refX: 9, refY: 5, markerWidth: 5, markerHeight: 5, orient: 'auto-start-reverse', markerUnits: 'userSpaceOnUse' },
      s('path', { d: 'M0,0 L10,5 L0,10 z', class: 'citemap-arrowhead' })));
    world.replaceChildren(...lines, ...circles);
    svg.replaceChildren(defs, world);
    apply();
    mark();
  };

  /** Selection, busy and highlighted links, without redrawing. */
  const mark = () => {
    for (const [k, g] of nodeEls) {
      g.classList.toggle('selected', k === selected);
      g.classList.toggle('busy', busy.has(k));
      g.setAttribute('aria-pressed', String(k === selected));
    }
    // the selected paper's links over the others (still under the papers), the others fainter
    svg.classList.toggle('has-selection', !!selected);
    const first = world.querySelector('.citemap-node');
    world.querySelectorAll('.citemap-edge').forEach((l) => {
      const hi = !!selected && (l.getAttribute('data-from') === selected || l.getAttribute('data-to') === selected);
      l.classList.toggle('hi', hi);
      if (hi && first) world.insertBefore(l, first);
    });
  };

  // ---- actions (the panel and the List view share them) ----
  const actions = (n: MapNode, after: () => void): HTMLElement[] => {
    const out: HTMLElement[] = [];
    if (n.hit.in_library) {
      out.push(h('button', { type: 'button', text: 'Open', onclick: () => { close(); connectedHooks()?.openPaper(n.hit.in_library!); } }));
    } else if (canAdd(n)) {
      const add = h('button', { type: 'button', text: 'Add to Library', onclick: async () => {
        (add as HTMLButtonElement).disabled = true; add.textContent = 'Adding…';
        try {
          const r = await api.addPaper(n.hit.doi || n.hit.pmid);
          const current = node(n.key) ?? n;
          current.hit.in_library = r.paper.id;
          if (current.hit.meta && r.paper.meta.abstract_text.trim()) {
            current.hit.meta.abstract_text = r.paper.meta.abstract_text;
            current.abstract_checked = true;
          }
          connectedHooks()?.libraryChanged();
          drawMap(); after();
        } catch (e) { (add as HTMLButtonElement).disabled = false; add.textContent = 'Add to Library'; status(String(e), 'error'); }
      } });
      out.push(add);
    }
    if (n.explorable && !n.explored) {
      out.push(h('button', { type: 'button', text: busy.has(n.key) ? 'Exploring…' : 'Explore Connections', disabled: busy.has(n.key),
        title: 'Adds its references and the works citing it to the map (asks OpenAlex)', onclick: () => explore(n.key) }));
    }
    return out;
  };

  const explore = async (key: string) => {
    if (!map || busy.has(key)) return;
    busy.add(key); errors.delete(key);
    redraw();
    try {
      const next = await invoke<CitationMap>('citation_map_explore', { map, key, refresh: false });
      // papers added meanwhile (Add to Library while it was exploring) stay marked
      for (const n of next.nodes) {
        const was = map.nodes.find((o) => o.key === n.key);
        if (was?.hit.in_library && !n.hit.in_library) n.hit.in_library = was.hit.in_library;
        if (was?.abstract_checked && !n.abstract_checked && n.hit.meta && was.hit.meta) {
          n.hit.meta.abstract_text = was.hit.meta.abstract_text;
          n.abstract_checked = true;
        }
      }
      network = layout(next, network);
      map = next;
    } catch (e) {
      errors.set(key, `Couldn’t explore it: ${e}`);
    }
    busy.delete(key);
    redraw(true);
  };

  const abstract = h('div.citemap-abstract');
  const drawAbstract = (n: MapNode) => {
    const meta = n.hit.meta;
    if (meta?.abstract_text.trim()) {
      abstract.textContent = meta.abstract_text;
    } else if (n.abstract_checked || !meta) {
      const url = n.hit.doi ? 'https://doi.org/' + encodeURIComponent(n.hit.doi).replaceAll('%2F', '/') : meta?.url.trim();
      fill(abstract, h('p.hint', { text: 'No abstract available' }),
        url && /^https?:\/\//i.test(url) ? h('a', { href: '#', text: 'Open Paper Page', onclick: (e: Event) => {
          e.preventDefault(); void openUrl(url).catch((err) => status(String(err), 'error'));
        } }) : null);
    } else {
      abstract.textContent = 'Looking for the abstract…';
      if (looking.has(n.key)) return;
      looking.add(n.key);
      void invoke<string>('map_abstract', { meta }).catch(() => '').then((text) => {
        looking.delete(n.key);
        const current = node(n.key);
        if (!current?.hit.meta || current.abstract_checked) return;
        current.hit.meta.abstract_text = text;
        current.abstract_checked = true;
        if (selected === n.key) drawAbstract(current);
      });
    }
  };

  const drawPanel = () => {
    const n = node(selected);
    if (!n) {
      panel.replaceChildren(h('p.hint', { text: 'Select a paper to see its details. Arrows point from the citing paper to the cited one.' }));
      return;
    }
    const authors = n.hit.authors.length > 12 ? n.hit.authors.slice(0, 12).join(', ') + ' et al.' : n.hit.authors.join(', ');
    const err = errors.get(n.key);
    fill(panel,
      h('div.connected-title', { text: n.hit.title || 'Untitled' }),
      authors ? h('div.citemap-authors', { text: authors }) : null,
      h('div.hint', { text: [n.hit.journal, n.hit.year].filter(Boolean).join(' · ') }),
      h('div.hint', { text: [citedTimes(n.hit.cited_by), n.hit.open_access ? 'Open access' : ''].filter(Boolean).join(' · ') }),
      h('div.hint', { text: n.seed ? 'The paper this map started from.' : n.hit.in_library ? 'In your library.' : 'Not in your library.' }),
      h('div.citemap-actions', {}, ...actions(n, drawPanel)),
      !n.hit.in_library && !canAdd(n) ? h('p.hint', { text: 'It has no DOI or PubMed ID, so it can’t be added from here.' }) : null,
      n.explored && !n.seed ? h('p.hint', { text: 'Its references and the works citing it are on the map.' }) : null,
      !n.explorable && !n.explored ? h('p.hint', { text: 'It can’t be looked up on OpenAlex (no DOI, PubMed ID or arXiv id).' }) : null,
      err ? h('p.citemap-problem', { role: 'alert', text: err }) : null, abstract);
    drawAbstract(n);
  };

  const drawList = () => {
    if (!map) return;
    const m = map;
    const groups = listGroups(m, showSimilar);
    list.replaceChildren(...(groups.length ? groups.flatMap((g) => [
      h('h4.citemap-group', { text: g.title }),
      ...g.keys.map((k) => {
        const n = node(k)!;
        const line = [authorsShort(n.hit.authors), n.hit.journal, n.hit.year].filter(Boolean).join(' · ');
        const extra = [n.hit.cited_by ? citedTimes(n.hit.cited_by) : '', n.hit.in_library ? 'In your library' : '', n.explored ? 'Explored' : ''].filter(Boolean).join(' · ');
        const err = errors.get(k);
        return h('div.connected-row', {},
          h('div.connected-text', {}, h('div.connected-title', { text: n.hit.title || 'Untitled' }), h('div.hint', { text: line }),
            extra ? h('div.hint', { text: extra }) : null, err ? h('div.citemap-problem', { role: 'alert', text: err }) : null),
          h('div.citemap-actions', {}, h('button', { type: 'button', text: 'Show Details', onclick: () => {
            selected = n.key; view = localStorage.getItem('citationMap.timeline') === '1' ? 'timeline' : 'network'; redraw();
          } }), ...actions(n, drawList)));
      }),
    ]) : [h('p.hint', { text: 'OpenAlex lists no references or citing papers for this paper.' })]));
  };

  const drawBar = () => {
    const seg = (v: View, label: string) => h('button' + (view === v ? '.primary' : ''), { type: 'button', text: label, 'aria-pressed': String(view === v),
      onclick: () => {
        if (view === v) return;
        view = v;
        if (v !== 'list') localStorage.setItem('citationMap.timeline', v === 'timeline' ? '1' : '0');
        redraw();
      } });
    const box = h('input', { type: 'checkbox', checked: showSimilar, onchange: (e: Event) => { showSimilar = (e.target as HTMLInputElement).checked; if (selected && node(selected)?.only_similar && !showSimilar) selected = null; redraw(); } });
    bar.replaceChildren(h('div.citemap-seg', { role: 'group', 'aria-label': 'View' }, seg('network', 'Network'), seg('timeline', 'Timeline'), seg('list', 'List')),
      h('label.citemap-similar', {}, box, ' Show similar papers'),
      h('div.spacer'),
      ...(view !== 'list' ? [
        h('button.icon', { type: 'button', text: '−', title: 'Zoom out', 'aria-label': 'Zoom out', onclick: () => zoomAt(1 / 1.25, (svg.clientWidth || 640) / 2, (svg.clientHeight || 440) / 2) }),
        h('button.icon', { type: 'button', text: '+', title: 'Zoom in', 'aria-label': 'Zoom in', onclick: () => zoomAt(1.25, (svg.clientWidth || 640) / 2, (svg.clientHeight || 440) / 2) }),
        h('button', { type: 'button', text: 'Fit', title: 'Show the whole map', onclick: fit })] : []));
  };

  const drawFoot = () => {
    if (!map) { foot.replaceChildren(); return; }
    const legend = h('div.citemap-legend', { 'aria-hidden': 'true' },
      h('span', {}, h('span.citemap-key.lib'), 'In your library'),
      h('span', {}, h('span.citemap-key.out'), 'Not in your library'),
      h('span', {}, h('span.citemap-line'), 'cites'),
      h('span', {}, h('span.citemap-line.similar'), 'similar (not a citation)'));
    const hidden = showSimilar ? 0 : map.nodes.filter((n) => n.only_similar && !n.seed).length;
    fill(foot,
      ...map.problems.map((t) => h('p.citemap-problem', { role: 'status', text: t })),
      view !== 'list' ? legend : null,
      ...map.notes.map((t) => h('p.hint', { text: t })),
      hidden ? h('p.hint', { text: `${hidden} similar ${hidden === 1 ? 'paper is' : 'papers are'} hidden: turn on Show similar papers to see ${hidden === 1 ? 'it' : 'them'}.` }) : null);
  };

  /** Draws what changed; `full` also redraws the map (after Explore). */
  let drawn: View | null = null;
  let similarDrawn = showSimilar;
  const redraw = (full = false) => {
    if (!map) return;
    const focusedKey = (document.activeElement as Element | null)?.closest?.('.citemap-node')?.getAttribute('data-key') ?? null;
    drawBar(); drawFoot();
    if (view !== 'list') {
      if (!drawn || drawn === 'list') stage.replaceChildren(h('div.citemap-split', {}, canvas, panel));
      const changed = full || drawn !== view || similarDrawn !== showSimilar;
      if (changed) drawMap(); else mark();
      if (drawn !== view || (changed && view === 'timeline')) fit();
      drawPanel();
      if (focusedKey) (nodeEls.get(focusedKey) as unknown as HTMLElement | undefined)?.focus();
    } else {
      if (drawn !== 'list') stage.replaceChildren(list);
      drawList();
    }
    drawn = view; similarDrawn = showSimilar;
  };

  function select(key: string | null) {
    if (selected !== key) panel.scrollTop = 0;
    selected = key;
    mark(); drawPanel();
  }

  try {
    map = await invoke<CitationMap>('citation_map', { id: p.id, refresh: false });
  } catch (e) {
    stage.replaceChildren(h('p.hint', { text: `Couldn’t make the map: ${e}` }));
    return;
  }
  network = layout(map);
  selected = map.nodes.find((n) => n.seed)?.key ?? null;
  redraw();
  if (map.nodes.length <= 1) stage.append(h('p.hint', { text: 'OpenAlex lists no references or citing papers for this paper.' }));
  (nodeEls.get(selected ?? '') as unknown as HTMLElement | undefined)?.focus();
}
