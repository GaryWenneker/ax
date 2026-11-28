import assert from 'node:assert/strict';
import { test } from 'node:test';
import { blend, bounds, easeOutCubic, fitView, layout, MAX_ZOOM, seedPositions, zoomAt, type LayoutNode } from './forceLayout.ts';

const NODES: LayoutNode[] = Array.from({ length: 24 }, (_, i) => ({ id: `n${i}`, r: 6 + (i % 5) * 6 }));
const LINKS = [
  { source: 'n0', target: 'n1' },
  { source: 'n1', target: 'n2' },
  { source: 'n0', target: 'n2' },
  { source: 'n5', target: 'n6' },
  { source: 'n0', target: 'missing' },
];

test('the layout is deterministic', () => {
  const a = layout(NODES, LINKS);
  const b = layout(NODES, LINKS);
  assert.deepEqual([...a.entries()], [...b.entries()]);
});

test('circles do not overlap after the layout', () => {
  const pos = layout(NODES, LINKS, { padding: 4 });
  for (let i = 0; i < NODES.length; i++) {
    for (let j = i + 1; j < NODES.length; j++) {
      const a = NODES[i] as LayoutNode;
      const b = NODES[j] as LayoutNode;
      const pa = pos.get(a.id);
      const pb = pos.get(b.id);
      assert.ok(pa && pb);
      const d = Math.hypot(pa.x - pb.x, pa.y - pb.y);
      assert.ok(d >= a.r + b.r + 4 - 0.5, `${a.id} and ${b.id} overlap: ${d}`);
      assert.ok(Number.isFinite(d));
    }
  }
});

test('linked nodes end up closer than the average pair', () => {
  const pos = layout(NODES, LINKS);
  const dist = (x: string, y: string) => {
    const a = pos.get(x);
    const b = pos.get(y);
    assert.ok(a && b);
    return Math.hypot(a.x - b.x, a.y - b.y);
  };
  let sum = 0;
  let count = 0;
  for (const a of NODES) for (const b of NODES) if (a.id < b.id) { sum += dist(a.id, b.id); count++; }
  assert.ok(dist('n0', 'n1') < sum / count);
  assert.ok(dist('n5', 'n6') < sum / count);
});

test('single and empty graphs are fine', () => {
  assert.equal(layout([], []).size, 0);
  const one = layout([{ id: 'a', r: 10 }], []);
  assert.ok(Math.abs(one.get('a')?.x ?? 99) < 1);
  assert.equal(seedPositions([{ id: 'a', r: 1 }, { id: 'b', r: 9 }]).size, 2);
});

test('fit, zoom and blend', () => {
  const b = bounds([{ id: 'a', r: 10 }, { id: 'b', r: 10 }], new Map([['a', { x: -100, y: 0 }], ['b', { x: 100, y: 0 }]]));
  assert.deepEqual(b, { minX: -110, minY: -10, maxX: 110, maxY: 10 });
  const v = fitView(b, 500, 300, 20);
  // The centre of the graph lands in the centre of the viewport.
  assert.ok(Math.abs(v.x - 250) < 1e-9 && Math.abs(v.y - 150) < 1e-9);
  assert.ok(220 * v.k <= 460 + 1e-9);
  const z = zoomAt({ x: 0, y: 0, k: 1 }, 2, 100, 50);
  // The point under the pointer stays put: (100 - z.x) / z.k is still 100.
  assert.equal((100 - z.x) / z.k, 100);
  assert.equal((50 - z.y) / z.k, 50);
  assert.equal(zoomAt({ x: 0, y: 0, k: 3 }, 10, 0, 0).k, MAX_ZOOM);
  const mid = blend(new Map([['a', { x: 0, y: 0 }]]), new Map([['a', { x: 10, y: -10 }]]), 0.5);
  assert.deepEqual(mid.get('a'), { x: 5, y: -5 });
  assert.equal(easeOutCubic(1), 1);
  assert.equal(easeOutCubic(0), 0);
});
