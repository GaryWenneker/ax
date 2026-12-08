import assert from 'node:assert/strict';
import { test } from 'node:test';
import { autoLayout, crossings, labelWidth, layeredOrder, longestPathLayers, nodeSize, placeNodes, routeEdge, routePath, type LayoutEdge, type LayoutNodeIn } from './workflowLayout.ts';

const node = (id: string, label = id): LayoutNodeIn => ({ id, label, sub: 'agent' });
const edge = (from: string, to: string): LayoutEdge => ({ from, to });

test('layers: a node sits one layer after the last node it needs (longest path)', () => {
  const layers = longestPathLayers(['a', 'b', 'c', 'd'], [edge('a', 'b'), edge('b', 'c'), edge('a', 'c'), edge('a', 'd')]);
  assert.ok(layers);
  assert.deepEqual(Object.fromEntries(layers), { a: 0, b: 1, c: 2, d: 1 });
});

test('layers: a cycle gives no layering', () => {
  assert.equal(longestPathLayers(['a', 'b'], [edge('a', 'b'), edge('b', 'a')]), null);
});

test('layers: an edge to a node that does not exist is ignored', () => {
  assert.deepEqual(Object.fromEntries(longestPathLayers(['a'], [edge('ghost', 'a')]) ?? []), { a: 0 });
});

// a, b, c in the first layer; x, y, z in the second, written in the order that crosses most.
const CROSSED_NODES = ['a', 'b', 'c', 'x', 'y', 'z'].map((id) => node(id));
const CROSSED_EDGES = [edge('a', 'z'), edge('b', 'y'), edge('c', 'x')];

test('crossings: counted between adjacent layers', () => {
  assert.equal(crossings([['a', 'b', 'c'], ['x', 'y', 'z']], CROSSED_EDGES), 3);
  assert.equal(crossings([['a', 'b', 'c'], ['z', 'y', 'x']], CROSSED_EDGES), 0);
});

test('barycenter ordering beats insertion order on a known graph', () => {
  const plain = layeredOrder(CROSSED_NODES, CROSSED_EDGES, { reduce: false });
  const reduced = layeredOrder(CROSSED_NODES, CROSSED_EDGES, { reduce: true });
  assert.equal(plain.crossings, 3);
  assert.equal(reduced.crossings, 0);
  assert.ok(reduced.crossings < plain.crossings);
});

test('barycenter ordering: a long edge passes through placeholder slots and is counted', () => {
  // a -> b -> c, and a -> c skips a layer; d -> e sits beside it.
  const nodes = ['a', 'b', 'c', 'd', 'e'].map((id) => node(id));
  const edges = [edge('a', 'b'), edge('b', 'c'), edge('a', 'c'), edge('d', 'e')];
  const reduced = layeredOrder(nodes, edges, { reduce: true });
  assert.equal(reduced.layers.length, 3);
  assert.equal(reduced.layers[1]!.filter((id) => !id.startsWith('~')).length, 2);
  assert.equal(reduced.layers[1]!.filter((id) => id.startsWith('~')).length, 1);
  assert.equal(reduced.crossings, 0);
});

test('node size follows the label width, within bounds', () => {
  const short = nodeSize('a', 'wait');
  const long = nodeSize('a-much-longer-node-identifier', 'agent');
  assert.ok(long.w > short.w);
  assert.ok(short.w >= 120);
  assert.ok(nodeSize('x'.repeat(400), 'agent').w <= 280);
  assert.equal(short.h, long.h);
});

test('auto layout: deterministic, layers left to right, no two boxes overlap', () => {
  const nodes = ['plan', 'write', 'review', 'gate', 'ship', 'notify'].map((id) => node(id));
  const edges = [edge('plan', 'write'), edge('plan', 'review'), edge('write', 'gate'), edge('review', 'gate'), edge('gate', 'ship'), edge('plan', 'notify')];
  const one = autoLayout(nodes, edges);
  const two = autoLayout(nodes, edges);
  assert.deepEqual([...one.boxes.entries()], [...two.boxes.entries()]);
  const box = (id: string) => one.boxes.get(id)!;
  assert.ok(box('plan').x + box('plan').w < box('write').x);
  assert.ok(box('gate').x + box('gate').w < box('ship').x);
  const all = [...one.boxes.values()];
  for (let i = 0; i < all.length; i += 1) {
    for (let j = i + 1; j < all.length; j += 1) {
      const p = all[i]!; const q = all[j]!;
      const apart = p.x + p.w <= q.x || q.x + q.w <= p.x || p.y + p.h <= q.y || q.y + q.h <= p.y;
      assert.ok(apart, `boxes ${i} and ${j} overlap`);
    }
  }
  assert.ok(one.width > 0 && one.height > 0);
});

test('auto layout: the order of the input does not change the result for the same graph and order', () => {
  const nodes = CROSSED_NODES;
  const first = autoLayout(nodes, CROSSED_EDGES);
  const again = autoLayout([...nodes], [...CROSSED_EDGES]);
  assert.deepEqual([...first.boxes.entries()], [...again.boxes.entries()]);
});

test('stored layout positions are respected; nodes without one get the automatic place', () => {
  const nodes = [node('a'), node('b'), node('c')];
  const edges = [edge('a', 'b'), edge('b', 'c')];
  const auto = autoLayout(nodes, edges);
  const placed = placeNodes(nodes, edges, { a: { x: 500, y: -40 }, ghost: { x: 1, y: 1 } });
  assert.deepEqual({ x: placed.get('a')!.x, y: placed.get('a')!.y }, { x: 500, y: -40 });
  assert.deepEqual(placed.get('b'), auto.boxes.get('b'));
  assert.equal(placed.has('ghost'), false);
});

test('a cycle still places every node (in a row), so the canvas can show it', () => {
  const placed = placeNodes([node('a'), node('b')], [edge('a', 'b'), edge('b', 'a')], {});
  assert.equal(placed.size, 2);
});

test('edge routes are orthogonal: every segment is horizontal or vertical', () => {
  const from = { x: 0, y: 0, w: 120, h: 56 };
  for (const to of [{ x: 300, y: 200, w: 140, h: 56 }, { x: 300, y: 0, w: 140, h: 56 }, { x: -200, y: 120, w: 120, h: 56 }]) {
    const points = routeEdge(from, to);
    assert.deepEqual(points[0], { x: 120, y: 28 });
    assert.deepEqual(points[points.length - 1], { x: to.x, y: to.y + 28 });
    for (let i = 1; i < points.length; i += 1) {
      const a = points[i - 1]!; const b = points[i]!;
      assert.ok(a.x === b.x || a.y === b.y, `segment ${i} is diagonal`);
    }
  }
  assert.match(routePath(routeEdge(from, { x: 300, y: 200, w: 140, h: 56 })), /^M120 28( L-?\d+(\.\d+)? -?\d+(\.\d+)?)+$/);
});

test('an edge routes around a box that lies in its way', () => {
  const a = { x: 0, y: 0, w: 120, h: 56 };
  const b = { x: 210, y: 0, w: 120, h: 56 };
  const c = { x: 420, y: 0, w: 120, h: 56 };
  const crosses = (points: { x: number; y: number }[], box: typeof b) => points.slice(1).some((p, i) => {
    const q = points[i]!;
    const minX = Math.min(p.x, q.x); const maxX = Math.max(p.x, q.x);
    const minY = Math.min(p.y, q.y); const maxY = Math.max(p.y, q.y);
    return maxX > box.x && minX < box.x + box.w && maxY > box.y && minY < box.y + box.h;
  });
  assert.equal(crosses(routeEdge(a, c), b), true, 'without obstacles the route goes straight through');
  const around = routeEdge(a, c, [a, b, c]);
  assert.equal(crosses(around, b), false);
  assert.deepEqual(around[0], { x: 120, y: 28 });
  assert.deepEqual(around[around.length - 1], { x: 420, y: 28 });
  for (let i = 1; i < around.length; i += 1) assert.ok(around[i - 1]!.x === around[i]!.x || around[i - 1]!.y === around[i]!.y);
  // Nothing in the way: the same route as without obstacles.
  assert.deepEqual(routeEdge(a, b, [a, b, c]), routeEdge(a, b));
});

test('auto layout: the gap after a layer is wide enough for the labels of the edges that leave it', () => {
  const nodes = [node('a'), node('b')];
  const label = 'if a.status = "a long value"';
  const plain = autoLayout(nodes, [edge('a', 'b')]);
  const labelled = autoLayout(nodes, [{ from: 'a', to: 'b', label }]);
  const gap = (boxes: typeof plain.boxes) => boxes.get('b')!.x - (boxes.get('a')!.x + boxes.get('a')!.w);
  assert.ok(gap(labelled.boxes) >= labelWidth(label) + 24, `gap ${gap(labelled.boxes)} for a label of ${labelWidth(label)}`);
  assert.ok(gap(labelled.boxes) > gap(plain.boxes));
});
