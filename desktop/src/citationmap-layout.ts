// Citation Map (citationmap.ts): the pure part, tested in tests/citationmap.test.ts. Where the papers go
// (the seed in the middle, its references to the right, the works citing it to the left, by year top to
// bottom, in columns of at most 12, then a few steps that only tidy that up: papers whose circles or labels
// would touch are pushed apart, long links pull a little, and each is held near where it started), how big
// they are, which are labelled before zooming in, what shows with Show similar papers off, their labels and
// the List view's groups.
// No randomness anywhere: the same map draws the same way.

import type { PaperMeta } from './api';

/** A paper on the map, as src-tauri/src/citationmap.rs sends it (`meta` is sent back for Explore). */
export type MapHit = {
  title: string; authors: string[]; year: string; journal: string; doi: string; pmid: string;
  cited_by: number; open_access: boolean; in_library: string | null; meta?: PaperMeta;
};
export type MapNode = { key: string; hit: MapHit; abstract_checked?: boolean; seed: boolean; explored: boolean; explorable: boolean; only_similar: boolean };
/** `cites`: `from` cites `to` (an arrow from→to). `similar`: no direction, and not a citation. */
export type MapEdge = { from: string; to: string; link: 'cites' | 'similar' };
export type CitationMap = { nodes: MapNode[]; edges: MapEdge[]; notes: string[]; problems: string[] };
export type Point = { x: number; y: number };

export type Tick = { x: number; label: string };

/** Visible papers only. Equal time spans have equal widths. Stagger columns so links between
 *  years with just one paper don't all lie on the same line. */
export function timeline(nodes: MapNode[]): { points: Map<string, Point>; ticks: Tick[] } {
  const years = nodes.map((n) => /^\d{4}$/.test(n.hit.year) ? Number(n.hit.year) : 0);
  const known = years.filter(Boolean);
  const first = known.length ? Math.min(...known) : 0, last = known.length ? Math.max(...known) : 0;
  const span = last - first;
  const step = span <= 8 ? 1 : span <= 16 ? 2 : span <= 40 ? 5 : 10;
  const undated = known.length ? span + step : 0;
  const columns = new Map<number, number[]>();
  years.forEach((y, i) => {
    const column = y ? y - first : undated;
    if (!columns.has(column)) columns.set(column, []);
    columns.get(column)!.push(i);
  });
  const tallest = Math.max(1, ...Array.from(columns.values(), (c) => c.length));
  // at most twice as tall, or the papers of one year sit far apart and their links fan out
  const stretch = Math.min(2, Math.max(1, span / (2 * tallest)));
  const points = new Map<string, Point>();
  for (const [column, indices] of columns) {
    indices.sort((a, b) => nodes[b].hit.cited_by - nodes[a].hit.cited_by || a - b);
    const shift = (column * 2 % 5 - 2) * 20;
    indices.forEach((i, row) => points.set(nodes[i].key, { x: column * 80, y: ((row - (indices.length - 1) / 2) * 76 + shift) * stretch }));
  }
  const ticks: Tick[] = [];
  if (known.length) for (let y = Math.ceil(first / step) * step; y <= last; y += step) {
    ticks.push({ x: (y - first) * 80, label: String(y) });
  }
  if (known.length < nodes.length) ticks.push({ x: undated * 80, label: 'No date' });
  return { points, ticks };
}

/** Distance from the seed to the column of its references (right) and of the works citing it (left). */
export const COLUMN = 280;
/** Vertical space between papers in a column (the label goes below each). */
export const ROW = 44;
/** Space between the columns of one group, and the most papers in a column. */
const COLUMN_GAP = 110, PER_COLUMN = 12;
/** The room a label takes on each side of its paper and below its circle (an estimate). */
const LABEL_HALF_WIDTH = 30, LABEL_HEIGHT = 14;
const SEED_RADIUS = 20;

/** The papers labelled even when the whole map is in view: the seed, the explored papers and the `count`
 *  most cited of the others (ties in map order). The rest are labelled when zoomed in, hovered or selected. */
export function keyLabels(nodes: MapNode[], count = 8): Set<string> {
  const keys = new Set(nodes.filter((n) => n.seed || n.explored).map((n) => n.key));
  nodes.map((n, i) => ({ n, i })).filter(({ n }) => !n.seed && !n.explored)
    .sort((a, b) => (b.n.hit.cited_by || 0) - (a.n.hit.cited_by || 0) || a.i - b.i)
    .slice(0, count).forEach(({ n }) => keys.add(n.key));
  return keys;
}

/** A paper's radius: the seed larger; others by citation count on a log scale, 6 to 15 (a narrow range, so
 *  a few much-cited papers don't crowd the map). */
export function nodeRadius(citedBy: number, seed = false): number {
  if (seed) return SEED_RADIUS;
  const r = 6 + 2.5 * Math.log10(1 + Math.max(0, citedBy || 0));
  return Math.min(15, Math.max(6, r));
}

/** What shows: with similar papers off, no Similar links and no papers only they reach. */
export function visible(map: CitationMap, showSimilar: boolean): { nodes: MapNode[]; edges: MapEdge[] } {
  const nodes = map.nodes.filter((n) => n.seed || showSimilar || !n.only_similar);
  const keys = new Set(nodes.map((n) => n.key));
  const edges = map.edges.filter((e) => (showSimilar || e.link === 'cites') && keys.has(e.from) && keys.has(e.to));
  return { nodes, edges };
}

const lastName = (n: string) => (n.includes(',') ? n.split(',')[0] : n.trim().split(/\s+/).slice(-1)[0] || '').trim();

/** "Jäkel 2019": the first author's last name and the year (the title's start without authors). */
export function nodeLabel(x: Pick<MapHit, 'title' | 'authors' | 'year'>): string {
  let who = x.authors.length ? lastName(x.authors[0]) : '';
  if (!who) {
    const t = x.title.trim();
    who = t.length > 24 ? t.slice(0, 23).trimEnd() + '…' : t || 'Untitled';
  }
  return [who, x.year].filter(Boolean).join(' ');
}

/** How the paper is linked: to the seed if it is, else to a paper on the map it is linked to. */
export function relation(map: CitationMap, key: string): string {
  const n = map.nodes.find((m) => m.key === key);
  if (!n) return '';
  if (n.seed) return 'the paper the map started from';
  const seed = map.nodes.find((m) => m.seed)?.key;
  const of = (k: string) => (k === seed ? 'the paper' : nodeLabel(map.nodes.find((m) => m.key === k)?.hit ?? { title: '', authors: [], year: '' }));
  const order = [...map.edges].sort((a, b) => Number(b.from === seed || b.to === seed) - Number(a.from === seed || a.to === seed));
  for (const e of order) {
    if (e.link === 'cites' && e.from === key) return `cites ${of(e.to)}`;
    if (e.link === 'cites' && e.to === key) return `cited by ${of(e.from)}`;
  }
  for (const e of order) {
    if (e.link === 'similar' && (e.from === key || e.to === key)) return `similar to ${of(e.from === key ? e.to : e.from)}`;
  }
  return '';
}

/** The accessible label of a paper on the map: "Jäkel 2019, in your library, cites the paper". */
export function ariaLabel(map: CitationMap, n: MapNode): string {
  return [nodeLabel(n.hit), n.hit.in_library ? 'in your library' : 'not in your library', relation(map, n.key),
    n.explored && !n.seed ? 'its connections shown' : ''].filter(Boolean).join(', ');
}

const yearNum = (n: MapNode) => parseInt(n.hit.year, 10) || 9999;

/** Where the papers start: the seed at 0,0, its references at the right and the works citing it at the
 *  left (by year, oldest at the top), similar papers below it; papers added by exploring a paper next to
 *  it (the ones it cites to its right, the ones citing it to its left). Papers in `prev` stay where they were. */
export function initialPlacement(map: CitationMap, prev?: Map<string, Point>): Map<string, Point> {
  const pos = new Map<string, Point>();
  for (const n of map.nodes) { const p = prev?.get(n.key); if (p) pos.set(n.key, { ...p }); }
  const index = new Map(map.nodes.map((n, i) => [n.key, i]));
  const seed = map.nodes.find((n) => n.seed) ?? map.nodes[0];
  if (!seed) return pos;
  if (!pos.has(seed.key)) pos.set(seed.key, { x: 0, y: 0 });
  // each unplaced paper hangs off the first placed paper it is linked to (an explored one first)
  for (let pass = 0; pass < map.nodes.length && pos.size < map.nodes.length; pass++) {
    const groups = new Map<string, { anchor: string; dir: number; keys: string[] }>();
    for (const n of map.nodes) {
      if (pos.has(n.key)) continue;
      let best: { anchor: string; dir: number; rank: number } | null = null;
      for (let i = 0; i < map.edges.length; i++) {
        const e = map.edges[i];
        const other = e.from === n.key ? e.to : e.to === n.key ? e.from : null;
        if (!other || !pos.has(other)) continue;
        const on = map.nodes[index.get(other)!];
        const rank = (on.seed ? 0 : on.explored ? 1 : 2) * 1e6 + i;
        if (best && best.rank <= rank) continue;
        const dir = e.link === 'similar' ? 0 : e.from === other ? 1 : -1; // the anchor cites it: to its right
        best = { anchor: other, dir, rank };
      }
      if (!best) continue;
      const b = best;
      const g = `${b.anchor} ${b.dir}`;
      if (!groups.has(g)) groups.set(g, { anchor: b.anchor, dir: b.dir, keys: [] });
      groups.get(g)!.keys.push(n.key);
    }
    if (!groups.size) break;
    for (const { anchor, dir, keys } of groups.values()) {
      const a = pos.get(anchor)!;
      const nodes = keys.map((k) => map.nodes[index.get(k)!])
        .sort((x, y) => yearNum(x) - yearNum(y) || index.get(x.key)! - index.get(y.key)!);
      const fromSeed = anchor === seed.key;
      const m = nodes.length;
      // columns of at most 12 going away from the anchor, filled row by row so the years run from the top
      // down across them; every other column half a row lower, so a link to the outer one passes between
      // the inner. A group going outwards starts beyond the papers already on that side.
      const count = Math.ceil(m / PER_COLUMN), rows = Math.ceil(m / count);
      const side = a.x < 0 ? -1 : 1;
      let outer = 0;
      for (const q of pos.values()) outer = Math.max(outer, q.x * side);
      const from = fromSeed ? COLUMN : dir === side ? Math.max(COLUMN * 0.6, outer + 150 - a.x * side) : COLUMN * 0.6;
      nodes.forEach((n, i) => {
        const c = i % count, row = Math.floor(i / count);
        if (dir === 0) {
          // similar papers: rows below the anchor
          const perRow = 6, row = Math.floor(i / perRow), inRow = Math.min(perRow, m - row * perRow);
          const below = fromSeed ? 7 * ROW : 3 * ROW;
          pos.set(n.key, { x: a.x + (i % perRow - (inRow - 1) / 2) * 90, y: a.y + below + row * 50 });
        } else {
          pos.set(n.key, { x: a.x + dir * (from + c * COLUMN_GAP), y: a.y + (row - (rows - 1) / 2) * ROW + (c % 2 ? ROW / 2 : 0) });
        }
      });
    }
  }
  // anything linked to nothing placed (not expected): a row at the bottom
  let i = 0;
  for (const n of map.nodes) if (!pos.has(n.key)) pos.set(n.key, { x: (i++ - 4) * 60, y: 14 * ROW });
  return pos;
}

/** One step that tidies the placement: papers whose circles (with a gap) or label boxes overlap are pushed
 *  apart, links longer than their rest length pull a little, and each paper is held toward where it started
 *  (`home`) so the sides and the year order stay. `pinned` papers don't move; `limit` caps a move. */
export function forceStep(keys: string[], pos: Map<string, Point>, home: Map<string, Point>, edges: MapEdge[], pinned: Set<string>, radius: (k: string) => number, limit = 12): Map<string, Point> {
  const f = keys.map(() => ({ x: 0, y: 0 }));
  const p = keys.map((k) => pos.get(k)!);
  const r = keys.map((k) => radius(k));
  const half = r.map((v) => Math.max(v, LABEL_HALF_WIDTH));
  const at = new Map(keys.map((k, i) => [k, i]));
  for (let i = 0; i < keys.length; i++) {
    for (let j = i + 1; j < keys.length; j++) {
      let dx = p[i].x - p[j].x, dy = p[i].y - p[j].y;
      if (Math.abs(dx) > 200 || Math.abs(dy) > 200) continue;
      let d = Math.hypot(dx, dy);
      if (d < 0.01) { const a = (i * 2.399 + j * 0.7) % (2 * Math.PI); dx = Math.cos(a); dy = Math.sin(a); d = 1; }
      const gap = r[i] + r[j] + 14;
      const push = (d < gap ? (gap - d) * 0.5 : 0) + 500 / (d * d);
      let fx = (dx / d) * push, fy = (dy / d) * push;
      // labels: the box of each paper and the label below it, apart along the shorter way out
      const ox = half[i] + half[j] + 6 - Math.abs(dx), oy = r[i] + r[j] + LABEL_HEIGHT + 2 - Math.abs(dy);
      if (ox > 0 && oy > 0) {
        if (ox * 0.6 < oy) fx += (dx >= 0 ? 1 : -1) * ox * 0.3;
        else fy += (dy >= 0 ? 1 : -1) * oy * 0.3;
      }
      f[i].x += fx; f[i].y += fy;
      f[j].x -= fx; f[j].y -= fy;
    }
  }
  for (const e of edges) {
    const i = at.get(e.from), j = at.get(e.to);
    if (i === undefined || j === undefined) continue;
    const dx = p[j].x - p[i].x, dy = p[j].y - p[i].y, d = Math.hypot(dx, dy) || 1;
    const pull = (d - COLUMN * 0.6) * 0.003;
    if (pull <= 0) continue;
    f[i].x += (dx / d) * pull; f[i].y += (dy / d) * pull;
    f[j].x -= (dx / d) * pull; f[j].y -= (dy / d) * pull;
  }
  const out = new Map<string, Point>();
  keys.forEach((k, i) => {
    if (pinned.has(k)) { out.set(k, { ...p[i] }); return; }
    const h = home.get(k) ?? p[i];
    let mx = f[i].x + (h.x - p[i].x) * 0.12, my = f[i].y + (h.y - p[i].y) * 0.12;
    const m = Math.hypot(mx, my);
    if (m > limit) { mx = (mx / m) * limit; my = (my / m) * limit; }
    out.set(k, { x: p[i].x + mx, y: p[i].y + my });
  });
  return out;
}

/** Where every paper on the map goes (the hidden similar ones too, so the toggle doesn't move the rest).
 *  With `prev` (the map before an Explore), papers already drawn stay put and only the new ones settle. */
export function layout(map: CitationMap, prev?: Map<string, Point>, steps = 80): Map<string, Point> {
  const home = initialPlacement(map, prev);
  const keys = map.nodes.map((n) => n.key);
  const pinned = new Set(map.nodes.filter((n) => n.seed || prev?.has(n.key)).map((n) => n.key));
  const r = new Map(map.nodes.map((n) => [n.key, nodeRadius(n.hit.cited_by, n.seed)]));
  const radius = (k: string) => r.get(k) ?? 6;
  let pos = home;
  // the moves shrink as it goes, so it settles
  if (pinned.size < keys.length) for (let s = 0; s < steps; s++) pos = forceStep(keys, pos, home, map.edges, pinned, radius, 12 * (1 - s / steps) + 0.5);
  return pos;
}

/** The List view: the connections grouped by explored paper ("References of …", "Cited by …", and
 *  "Similar to …" when similar papers are shown), each a list of keys in map order. */
export function listGroups(map: CitationMap, showSimilar: boolean): { title: string; of: string; keys: string[] }[] {
  const { nodes, edges } = visible(map, showSimilar);
  const shown = new Set(nodes.map((n) => n.key));
  const order = new Map(map.nodes.map((n, i) => [n.key, i]));
  const sorted = (ks: string[]) => [...new Set(ks)].filter((k) => shown.has(k)).sort((a, b) => order.get(a)! - order.get(b)!);
  const out: { title: string; of: string; keys: string[] }[] = [];
  for (const n of nodes.filter((m) => m.explored)) {
    const name = n.seed ? 'this paper' : nodeLabel(n.hit);
    const refs = sorted(edges.filter((e) => e.link === 'cites' && e.from === n.key).map((e) => e.to));
    const citing = sorted(edges.filter((e) => e.link === 'cites' && e.to === n.key).map((e) => e.from));
    const similar = sorted(edges.filter((e) => e.link === 'similar' && (e.from === n.key || e.to === n.key)).map((e) => (e.from === n.key ? e.to : e.from)));
    if (refs.length) out.push({ title: `References of ${name}`, of: n.key, keys: refs });
    if (citing.length) out.push({ title: `Cited by ${name}`, of: n.key, keys: citing });
    if (showSimilar && similar.length) out.push({ title: `Similar to ${name}`, of: n.key, keys: similar });
  }
  return out;
}

/** The point where the line from `a` to `b` leaves a circle of radius `r` around `a`. */
export function edgePoint(a: Point, b: Point, r: number): Point {
  const dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy) || 1;
  return { x: a.x + (dx / d) * r, y: a.y + (dy / d) * r };
}

/** The scale and offset that fit the points (with room for labels) into a w×h box, at most 1.5×. */
export function fitView(points: Point[], w: number, h: number, margin = 90): { x: number; y: number; k: number } {
  if (!points.length) return { x: w / 2, y: h / 2, k: 1 };
  const xs = points.map((p) => p.x), ys = points.map((p) => p.y);
  const x0 = Math.min(...xs) - margin, x1 = Math.max(...xs) + margin, y0 = Math.min(...ys) - 40, y1 = Math.max(...ys) + 40;
  const k = Math.min(1.5, w / (x1 - x0), h / (y1 - y0));
  return { x: w / 2 - ((x0 + x1) / 2) * k, y: h / 2 - ((y0 + y1) / 2) * k, k };
}
