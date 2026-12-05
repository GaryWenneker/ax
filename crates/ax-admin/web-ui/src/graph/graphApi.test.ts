import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  EDGE_BATCH,
  NODE_BATCH,
  fetchGraphAsOf,
  fetchGraphExport,
  fetchNodeDetail,
  fetchRecentGraph,
  fetchSource,
  setGraphCaller,
  streamEvents,
  type GraphEdge,
  type GraphNode,
  type GraphPayload,
} from './graphApi.ts';

function payload(nodes: number, edges: number): GraphPayload {
  const ns: GraphNode[] = Array.from({ length: nodes }, (_, i) => ({ id: `n${i}`, name: `n${i}`, kind: 'function', file_path: 'a.rs', community_id: i % 3, degree: 1 }));
  const es: GraphEdge[] = Array.from({ length: edges }, (_, i) => ({ source: `n${i % nodes}`, target: `n${(i + 1) % nodes}`, kind: 'calls' }));
  return { nodes: ns, edges: es, total_nodes: nodes * 2, truncated: true, systems: [{ origin: '', node_count: nodes * 2 }] };
}

test('A1: one answer is replayed as the original stream: meta, node batches of 200, edge batches of 800, done', () => {
  const events = streamEvents(payload(450, 1700));
  assert.equal(events[0]?.type, 'meta');
  const meta = events[0]?.type === 'meta' ? events[0].meta : null;
  assert.deepEqual(meta, { total_nodes: 900, truncated: true, node_count: 450, edge_count: 1700, palette: null, systems: [{ origin: '', node_count: 900 }] });
  const nodeBatches = events.filter((e) => e.type === 'nodes').map((e) => (e.type === 'nodes' ? e.nodes.length : 0));
  const edgeBatches = events.filter((e) => e.type === 'edges').map((e) => (e.type === 'edges' ? e.edges.length : 0));
  assert.deepEqual(nodeBatches, [NODE_BATCH, NODE_BATCH, 50]);
  assert.deepEqual(edgeBatches, [EDGE_BATCH, EDGE_BATCH, 100]);
  // Nodes come before edges, so every edge finds both ends.
  const firstEdge = events.findIndex((e) => e.type === 'edges');
  const lastNodes = events.map((e) => e.type).lastIndexOf('nodes');
  assert.ok(lastNodes < firstEdge);
  assert.equal(events.at(-1)?.type, 'done');
});

test('A2: an empty graph still sends meta and done', () => {
  assert.deepEqual(streamEvents(payload(0, 0)).map((e) => e.type), ['meta', 'done']);
});

test('A3: the original endpoints map onto ax_graph actions with the same parameters', async () => {
  const calls: [string, Record<string, unknown>][] = [];
  setGraphCaller(async (tool, args) => {
    calls.push([tool, args]);
    return { nodes: [], edges: [], total_nodes: 0, truncated: false };
  });
  await fetchGraphAsOf(1700000000000, 150);
  await fetchRecentGraph(42);
  await fetchGraphExport({ format: 'mermaid', limit: 100, origin: 'sys-1' });
  assert.deepEqual(calls, [
    ['ax_graph', { action: 'as_of', at: 1700000000000, limit: 150 }],
    ['ax_graph', { action: 'recent', since: 42 }],
    ['ax_graph', { action: 'export', format: 'mermaid', limit: 100, origin: 'sys-1' }],
  ]);
  setGraphCaller(null);
});

test('A4: node detail and its source arrive in one call; the source is served to the detail panel', async () => {
  const node = { id: 'x', kind: 'function', name: 'f', qualified_name: 'm::f', file_path: 'src/m.rs', language: 'rust', start_line: 10, end_line: 12, signature: null, docstring: null, visibility: null, is_exported: 0, is_async: 0 };
  const source = { path: 'src/m.rs', from: 7, to: 15, total_lines: 40, lines: [{ no: 7, text: '' }] };
  setGraphCaller(async () => ({ node, callers: [], callees: [], source }));
  const d = await fetchNodeDetail('x');
  assert.equal(d.node.name, 'f');
  assert.deepEqual(await fetchSource({ path: 'src/m.rs', start: 10, end: 12 }), source);
  setGraphCaller(async () => ({ node: { ...node, id: 'y', file_path: 'big.rs' }, callers: [], callees: [], source: { error: '(source not stored: big.rs exceeds the cap)' } }));
  await fetchNodeDetail('y');
  await assert.rejects(fetchSource({ path: 'big.rs', start: 10 }), /exceeds the cap/);
  setGraphCaller(null);
});

test('A5: without a connection every call fails instead of hanging', async () => {
  setGraphCaller(null);
  await assert.rejects(fetchRecentGraph(0), /Not connected/);
});
