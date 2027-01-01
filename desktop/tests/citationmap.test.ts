// node --test tests/ (Node 22.18+ runs TypeScript as is)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  nodeRadius, visible, nodeLabel, ariaLabel, relation, initialPlacement, layout, timeline, listGroups, edgePoint, fitView, keyLabels, COLUMN,
  type CitationMap, type MapHit, type MapNode,
} from '../src/citationmap-layout.ts';

const hit = (title: string, author: string, year: string, cited = 0, lib: string | null = null): MapHit =>
  ({ title, authors: author ? [author] : [], year, journal: 'J', doi: `10.1/${title}`, pmid: '', cited_by: cited, open_access: false, in_library: lib });
const node = (key: string, h: MapHit, extra: Partial<MapNode> = {}): MapNode =>
  ({ key, hit: h, seed: false, explored: false, explorable: true, only_similar: false, ...extra });

// made-up papers: a seed citing two, cited by two, and one similar paper
function sample(): CitationMap {
  return {
    nodes: [
      node('lib:s', hit('Seed', 'Ek, A.', '2019', 120, 's'), { seed: true, explored: true }),
      node('doi:r1', hit('Ref new', 'B Berg', '2015', 40)),
      node('doi:r0', hit('Ref old', 'C Dahl', '2001', 900)),
      node('lib:c1', hit('Citing', 'D Falk', '2021', 3, 'c1')),
      node('doi:c2', hit('Citing early', 'E Gran', '2020', 0)),
      node('doi:sim', hit('Alike', 'F Holm', '2018', 10), { only_similar: true }),
    ],
    edges: [
      { from: 'lib:s', to: 'doi:r1', link: 'cites' },
      { from: 'lib:s', to: 'doi:r0', link: 'cites' },
      { from: 'lib:c1', to: 'lib:s', link: 'cites' },
      { from: 'doi:c2', to: 'lib:s', link: 'cites' },
      { from: 'lib:s', to: 'doi:sim', link: 'similar' },
    ],
    notes: [], problems: [],
  };
}

test('node size: the seed larger, others by citations on a log scale, clamped', () => {
  assert.equal(nodeRadius(5, true), 20);
  assert.equal(nodeRadius(0), 6);
  assert.equal(nodeRadius(-3), 6);
  assert.ok(nodeRadius(100) > nodeRadius(10));
  assert.equal(nodeRadius(1e7), 15);
});

test('show similar papers off hides similar links and papers only they reach', () => {
  const m = sample();
  const off = visible(m, false);
  assert.deepEqual(off.nodes.map((n) => n.key), ['lib:s', 'doi:r1', 'doi:r0', 'lib:c1', 'doi:c2']);
  assert.ok(off.edges.every((e) => e.link === 'cites'));
  const on = visible(m, true);
  assert.equal(on.nodes.length, 6);
  assert.equal(on.edges.length, 5);
});

test('labels and accessible labels', () => {
  const m = sample();
  assert.equal(nodeLabel(hit('X', 'Jäkel, Sarah', '2019')), 'Jäkel 2019');
  assert.equal(nodeLabel(hit('X', 'Sarah Jäkel', '2019')), 'Jäkel 2019');
  assert.equal(nodeLabel(hit('A rather long title of a paper', '', '')), 'A rather long title of…');
  assert.equal(ariaLabel(m, m.nodes[3]), 'Falk 2021, in your library, cites the paper');
  assert.equal(ariaLabel(m, m.nodes[1]), 'Berg 2015, not in your library, cited by the paper');
  assert.equal(relation(m, 'doi:sim'), 'similar to the paper');
  assert.equal(relation(m, 'lib:s'), 'the paper the map started from');
});

test('initial placement: seed in the middle, references right, citing left, by year', () => {
  const p = initialPlacement(sample());
  assert.deepEqual(p.get('lib:s'), { x: 0, y: 0 });
  assert.equal(p.get('doi:r1')!.x, COLUMN);
  assert.equal(p.get('doi:c2')!.x, -COLUMN);
  assert.ok(p.get('doi:r0')!.y < p.get('doi:r1')!.y, 'older reference above');
  assert.ok(p.get('doi:c2')!.y < p.get('lib:c1')!.y, 'older citing work above');
  assert.ok(p.get('doi:sim')!.y > 0, 'similar below');
});

test('the layout is deterministic, and an explore keeps drawn papers where they were', () => {
  const m = sample();
  const a = layout(m), b = layout(sample());
  assert.deepEqual([...a.entries()], [...b.entries()]);
  assert.deepEqual(a.get('lib:s'), { x: 0, y: 0 });
  for (const [, v] of a) assert.ok(Number.isFinite(v.x) && Number.isFinite(v.y));
  // explore the reference r1: two papers it cites and one citing it
  const grown = sample();
  grown.nodes[1].explored = true;
  grown.nodes.push(node('doi:x1', hit('Deeper', 'G Ivar', '2010')), node('doi:x2', hit('Deeper 2', 'H Jon', '2012')), node('doi:x3', hit('Later', 'I Kim', '2016')));
  grown.edges.push({ from: 'doi:r1', to: 'doi:x1', link: 'cites' }, { from: 'doi:r1', to: 'doi:x2', link: 'cites' }, { from: 'doi:x3', to: 'doi:r1', link: 'cites' });
  const after = layout(grown, a);
  for (const k of a.keys()) assert.deepEqual(after.get(k), a.get(k), `${k} stays`);
  const r1 = a.get('doi:r1')!;
  for (const k of ['doi:x1', 'doi:x2', 'doi:x3']) {
    const q = after.get(k)!;
    assert.ok(Math.hypot(q.x - r1.x, q.y - r1.y) < COLUMN, `${k} near the explored paper`);
  }
  assert.ok(after.get('doi:x1')!.x > r1.x, 'what it cites to its right');
  assert.ok(after.get('doi:x3')!.x < r1.x + 40, 'what cites it not far right');
  assert.deepEqual([...layout(grown, a).entries()], [...after.entries()]);
});

test('papers do not sit on top of each other after the force steps', () => {
  const m = sample();
  // two papers placed at the same spot (same year in one column) end up apart
  m.nodes.push(node('doi:r2', hit('Twin', 'J Lund', '2015', 40)));
  m.edges.push({ from: 'lib:s', to: 'doi:r2', link: 'cites' });
  const p = layout(m);
  const a = p.get('doi:r1')!, b = p.get('doi:r2')!;
  assert.ok(Math.hypot(a.x - b.x, a.y - b.y) > 20);
});

test('a long list in tidy columns, years from the top, and only the key papers labelled at first', () => {
  const m = sample();
  for (let i = 0; i < 30; i++) {
    m.nodes.push(node(`doi:m${i}`, hit(`Many ${i}`, 'K Lo', String(1980 + i), i)));
    m.edges.push({ from: 'lib:s', to: `doi:m${i}`, link: 'cites' });
  }
  const p = layout(m);
  const xs = new Set(Array.from({ length: 30 }, (_, i) => Math.round(p.get(`doi:m${i}`)!.x / 55)));
  assert.ok(xs.size <= 4, 'a few columns');
  assert.ok(Array.from({ length: 30 }, (_, i) => p.get(`doi:m${i}`)!).every((q) => q.x > 150), 'all on the right');
  assert.ok(p.get('doi:m0')!.y < p.get('doi:m29')!.y, 'oldest at the top');
  assert.deepEqual([...keyLabels(sample().nodes, 2)].sort(), ['doi:r0', 'doi:r1', 'lib:s']);
});

test('the List view groups by explored paper', () => {
  const m = sample();
  assert.deepEqual(listGroups(m, false).map((g) => [g.title, g.keys]), [
    ['References of this paper', ['doi:r1', 'doi:r0']],
    ['Cited by this paper', ['lib:c1', 'doi:c2']],
  ]);
  assert.deepEqual(listGroups(m, true).map((g) => g.title), ['References of this paper', 'Cited by this paper', 'Similar to this paper']);
  m.nodes[1].explored = true;
  m.nodes.push(node('doi:x1', hit('Deeper', 'G Ivar', '2010')));
  m.edges.push({ from: 'doi:r1', to: 'doi:x1', link: 'cites' });
  const g = listGroups(m, false).filter((x) => x.of === 'doi:r1');
  assert.deepEqual(g, [{ title: 'References of Berg 2015', of: 'doi:r1', keys: ['doi:x1'] }, { title: 'Cited by Berg 2015', of: 'doi:r1', keys: ['lib:s'] }]);
});

test('edge ends and fitting the view', () => {
  assert.deepEqual(edgePoint({ x: 0, y: 0 }, { x: 10, y: 0 }, 3), { x: 3, y: 0 });
  const v = fitView([{ x: -100, y: -50 }, { x: 100, y: 50 }], 600, 400);
  assert.ok(v.k > 0 && v.k <= 1.5);
  assert.ok(Math.abs(v.x - 300) < 1e-9 && Math.abs(v.y - 200) < 1e-9, 'centred');
});

test('timeline spaces years evenly, stacks by citations then map order and puts undated papers last', () => {
  const m = sample();
  m.nodes.push(node('twin', hit('Twin', '', '2019', 999)), node('tie', hit('Tie', '', '2019', 120)), node('unknown', hit('X', '', '')));
  const t = timeline(visible(m, false).nodes);
  const at = (key: string) => t.points.get(key)!;
  assert.ok(!t.points.has('doi:sim'));
  assert.equal(at('lib:s').x - at('doi:r1').x, 4 * (at('doi:c2').x - at('lib:s').x));
  assert.equal(at('twin').x, at('lib:s').x);
  assert.ok(at('twin').y + 60 < at('lib:s').y && at('lib:s').y + 60 < at('tie').y);
  assert.ok(at('unknown').x > at('lib:c1').x);
  assert.deepEqual(t.ticks.map((t) => t.label), ['2005', '2010', '2015', '2020', 'No date']);
  assert.deepEqual(t, timeline(visible(m, false).nodes));
  assert.deepEqual(timeline([]).ticks, []);
  assert.deepEqual(timeline([node('a', hit('A', '', 'n.d.'))]).ticks, [{ x: 0, label: 'No date' }]);
  for (const [span, step] of [[8, 1], [9, 2], [17, 5], [41, 10]]) {
    const pair = [node('a', hit('A', '', '2000')), node('b', hit('B', '', String(2000 + span)))];
    assert.equal(timeline(pair).ticks[1].label, String(2000 + step));
  }
});
