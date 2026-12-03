import assert from 'node:assert/strict';
import { test } from 'node:test';
import { domainDisplayEdges, layoutDomainGraph, type DomainOverlay } from './domainLayout.ts';

test('a flow and its steps share one row, steps left to right in order', () => {
  const g: DomainOverlay = {
    version: 1,
    nodes: [
      { id: 'd', kind: 'domain', name: 'billing' },
      { id: 'f1', kind: 'flow', name: 'pay' },
      { id: 'f2', kind: 'flow', name: 'refund' },
      { id: 's2', kind: 'step', name: 'charge' },
      { id: 's1', kind: 'step', name: 'validate' },
    ],
    edges: [
      { source: 'd', target: 'f1', kind: 'contains_flow' },
      { source: 'd', target: 'f2', kind: 'contains_flow' },
      { source: 'f1', target: 's2', kind: 'flow_step', order: 2 },
      { source: 'f1', target: 's1', kind: 'flow_step', order: 1 },
    ],
  };
  const at = new Map(layoutDomainGraph(g).map((n) => [n.id, n]));
  const [f1, f2, s1, s2] = ['f1', 'f2', 's1', 's2'].map((id) => at.get(id)!);
  assert.equal(s1!.y, f1!.y);
  assert.equal(s2!.y, f1!.y);
  assert.ok(f1!.x < s1!.x && s1!.x < s2!.x, 'validate comes before charge');
  assert.ok(f2!.y > f1!.y, 'the next flow is the next row');
});

test('flows sit below their domain, step columns are as wide as their longest label', () => {
  const g: DomainOverlay = {
    version: 1,
    nodes: [
      { id: 'd', kind: 'domain', name: 'billing' },
      { id: 'f1', kind: 'flow', name: 'pay' },
      { id: 'f2', kind: 'flow', name: 'refund' },
      { id: 'a', kind: 'step', name: 'a_very_long_step_name_here' },
      { id: 'b', kind: 'step', name: 'b' },
      { id: 'c', kind: 'step', name: 'c' },
    ],
    edges: [
      { source: 'd', target: 'f1', kind: 'contains_flow' },
      { source: 'd', target: 'f2', kind: 'contains_flow' },
      { source: 'f1', target: 'a', kind: 'flow_step', order: 1 },
      { source: 'f1', target: 'b', kind: 'flow_step', order: 2 },
      { source: 'f2', target: 'c', kind: 'flow_step', order: 2 },
    ],
  };
  const width = (name: string) => name.length * 10;
  const at = new Map(layoutDomainGraph(g, width).map((n) => [n.id, n]));
  const [d, f1, a, b] = ['d', 'f1', 'a', 'b'].map((id) => at.get(id)!);
  assert.ok(f1!.y > d!.y, 'the first flow is on the row below its domain');
  assert.ok(f1!.x > d!.x, 'flows are indented under the domain');
  assert.ok(b!.x - a!.x >= (width(a!.name) + width(b!.name)) / 2, 'labels of neighbouring steps do not overlap');
  assert.equal(at.get('c')!.x, a!.x, 'the first step of every flow shares a column');
});

test('steps are drawn as a chain and cross-domain links are left out', () => {
  const g: DomainOverlay = {
    version: 1,
    nodes: [
      { id: 'd', kind: 'domain', name: 'd' },
      { id: 'e', kind: 'domain', name: 'e' },
      { id: 'f', kind: 'flow', name: 'f' },
      { id: 's1', kind: 'step', name: 's1' },
      { id: 's2', kind: 'step', name: 's2' },
    ],
    edges: [
      { source: 'd', target: 'f', kind: 'contains_flow' },
      { source: 'f', target: 's2', kind: 'flow_step', order: 2 },
      { source: 'f', target: 's1', kind: 'flow_step', order: 1 },
      { source: 'd', target: 'e', kind: 'cross_domain' },
    ],
  };
  const pairs = domainDisplayEdges(g).map((e) => `${e.source}>${e.target}`);
  assert.deepEqual(pairs, ['d>f', 'f>s1', 's1>s2']);
});
