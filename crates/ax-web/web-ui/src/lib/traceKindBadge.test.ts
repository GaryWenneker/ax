import assert from 'node:assert/strict';
import { test } from 'node:test';
import { classifyTraceBody, traceKindBadge } from './mcpTrace.ts';

test('filter chips show the same short badge the rows use, hooks and agents included', () => {
  assert.equal(traceKindBadge('hook'), 'HOOK');
  assert.equal(traceKindBadge('agent'), 'AGT');
  assert.equal(traceKindBadge('other'), 'LOG');
  for (const body of ['[ax] hook pre-tool', '[ax] agent spawn', '[ax] cli cmd=status', 'inbound tool=ax_node', 'outbound preview x', '[ax] plugin load', 'policy index']) {
    const { kind, badge } = classifyTraceBody(body);
    assert.equal(traceKindBadge(kind), badge, body);
  }
});

test('every trace kind has a label and a badge', async () => {
  const { traceKindLabel } = await import('./mcpTrace.ts');
  const kinds = ['inbound', 'outbound', 'preview', 'error', 'internal', 'enrich', 'plugin', 'lsp', 'ship', 'share', 'workspace', 'embed', 'action', 'memory', 'policy', 'cli', 'hook', 'agent', 'other'] as const;
  for (const kind of kinds) {
    assert.ok(traceKindLabel(kind), kind);
    assert.ok(traceKindBadge(kind), kind);
  }
  assert.equal(traceKindLabel('lsp'), 'LSP');
  assert.equal(traceKindLabel('hook'), 'Hook');
});

test('the filter sheet options come from the loaded entries', async () => {
  const { parseTraceEntry, traceFilterOptions } = await import('./mcpTrace.ts');
  const entries = [
    parseTraceEntry('2026-10-12T11:00:00.000Z [ax-mcp] inbound tool=ax_node args={"id":"a"}'),
    parseTraceEntry('2026-10-11T09:00:00.000Z [ax-mcp] inbound tool=ax_explore args={"query":"how does x work"}'),
    parseTraceEntry('2026-10-12T11:00:01.000Z [ax-mcp] outbound tool=ax_node 12ms'),
  ];
  const options = traceFilterOptions(entries);
  assert.equal(options.kindCounts.inbound, 2);
  assert.equal(options.kindCounts.outbound, 1);
  assert.equal(options.kindCounts.hook, 0);
  assert.deepEqual(options.toolOptions, ['ax_explore', 'ax_node']);
  assert.deepEqual(options.dateOptions, [...new Set(entries.map((e) => e.day).filter(Boolean))].sort((a, b) => b.localeCompare(a)));
  assert.equal(options.textPayloadCount, entries.filter((e) => e.kind === 'inbound' && e.tool === 'ax_explore').length);
});
