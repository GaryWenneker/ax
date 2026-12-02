import assert from 'node:assert/strict';
import { test } from 'node:test';
import { layoutDomainGraph, type DomainOverlay } from './domainLayout.ts';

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
