import assert from 'node:assert/strict';
import { test } from 'node:test';
import { bytes, cacheStatusFrom, freshness, indexAge, indexStatsFrom, lastKnownCurrent, outcomeLine, rowsFrom, runOutcomeFrom, toMillis, topRows } from './statsModel.ts';

test('ax_status reads the nested stats, pending files, policy and integrity', () => {
  const s = indexStatsFrom({
    text: '## ax Status',
    stats: {
      nodeCount: 17040, edgeCount: 69144, fileCount: 1786, dbSizeBytes: 850247680, lastUpdated: 1795782382936,
      filesByLanguage: { rust: 659, typescript: 385, go: 1, junk: 'x' },
      nodesByKind: { method: 9332, function: 2412 },
      edgesByKind: { calls: 48103, contains: 16170 },
      docsByExtension: { md: 534 },
      unresolvedRefCount: 86646, resolutionTotal: 10, resolutionResolved: 7,
      sourceStoredFiles: 1400, sourceExpectedFiles: 1445,
    },
    lastIndexedAt: 1,
    pendingFiles: [{ path: 'a.rs', firstSeenMs: 1795782382000, lastSeenMs: 1795782383000, indexing: true }, { nope: 1 }],
    integrity: { ok: false, message: 'malformed page' },
    policy: { indexed: true, rules: 69, skills: 38, mode: 'files' },
  });
  assert.ok(s);
  assert.equal(s.files, 1786);
  assert.equal(s.lastUpdated, 1795782382936);
  assert.deepEqual(s.languages.map((r) => r.label), ['rust', 'typescript', 'go']);
  assert.deepEqual(s.resolution, { total: 10, resolved: 7, unresolved: 3 });
  assert.deepEqual(s.source, { stored: 1400, expected: 1445 });
  assert.equal(s.pending.length, 1);
  assert.equal(s.pending[0]?.indexing, true);
  assert.deepEqual(s.policy, { indexed: true, rules: 69, skills: 38, mode: 'files' });
  assert.deepEqual(s.integrity, { ok: false, message: 'malformed page' });
});

test('ax_status falls back to flat stats, seconds and the text', () => {
  const flat = indexStatsFrom({ node_count: 3, edge_count: 2, file_count: 1, last_updated: 1_700_000_000 });
  assert.equal(flat?.nodes, 3);
  assert.equal(flat?.lastUpdated, 1_700_000_000_000);
  assert.equal(flat?.resolution, null);
  const fromText = indexStatsFrom(null, 'Nodes: 1,200 | Edges: 30 | Code files: 4\n');
  assert.equal(fromText?.nodes, 1200);
  assert.equal(fromText?.files, 4);
  assert.equal(indexStatsFrom(null, 'nothing'), null);
});

test('rows are sorted and the tail is folded into other', () => {
  const rows = rowsFrom({ b: 2, a: 2, c: 9, zero: 0 });
  assert.deepEqual(rows.map((r) => r.label), ['c', 'a', 'b']);
  assert.deepEqual(topRows(rows, 2), [{ label: 'c', value: 9 }, { label: 'other', value: 4 }]);
  assert.equal(topRows(rows, 5).length, 3);
});

test('ax_cache_status gives counts and a hit rate', () => {
  const c = cacheStatusFrom({ group: 'g', context: { enabled: true, rows: 4, storedTokens: 900 }, tokenCache: { entries: 10, capacity: 100, hits: 3, misses: 1, lockOk: true } });
  assert.ok(c);
  assert.equal(c.context.rows, 4);
  assert.equal(c.tokens.hitRate, 75);
  assert.equal(cacheStatusFrom({ tokenCache: { hits: 0, misses: 0 } })?.tokens.hitRate, null);
  assert.equal(cacheStatusFrom({}), null);
});

test('sizes, times and freshness', () => {
  assert.equal(bytes(512), '512 B');
  assert.equal(bytes(850247680), '811 MB');
  assert.equal(bytes(1536), '1.5 KB');
  assert.equal(bytes(null), '–');
  assert.equal(toMillis(0), null);
  assert.equal(toMillis('2026-01-01T00:00:00Z'), Date.parse('2026-01-01T00:00:00Z'));
  const now = 10 * 86_400_000;
  assert.equal(freshness(now - 60_000, now), 'fresh');
  assert.equal(freshness(now - 7_200_000, now), 'recent');
  assert.equal(freshness(now - 3 * 86_400_000, now), 'stale');
  assert.equal(freshness(null, now), 'unknown');
});

test('operation outcomes come from the data or the text', () => {
  const sync = runOutcomeFrom({ filesIndexed: 1, durationMs: 42 }, 'Synced 1 file(s) in 42ms');
  assert.equal(outcomeLine(sync), '1 file in 42 ms');
  const rebuild = runOutcomeFrom(null, 'Indexed 120 files in 2300ms (force)');
  assert.equal(rebuild.filesIndexed, 120);
  assert.equal(rebuild.force, true);
  assert.equal(outcomeLine(rebuild), '120 files in 2.3 s');
  const policy = runOutcomeFrom(null, 'Policy indexed: 3 rules, 1 skills (force=false)');
  assert.equal(outcomeLine(policy), '3 rules, 1 skill');
});

test('an index a sync just confirmed is fresh, however old its last change', () => {
  const now = 1_800_000_000_000;
  const twoDaysAgo = now - 2 * 86_400_000;
  const s = indexStatsFrom({ stats: { nodeCount: 1, edgeCount: 1, fileCount: 1, lastUpdated: twoDaysAgo, lastChecked: now - 60_000 } });
  assert.equal(s?.lastUpdated, twoDaysAgo);
  assert.equal(s?.lastChecked, now - 60_000);
  assert.equal(freshness(s ? lastKnownCurrent(s) : null, now), 'fresh');
  // A server too old to report the check still goes by the last change.
  const old = indexStatsFrom({ stats: { nodeCount: 1, edgeCount: 1, fileCount: 1, lastUpdated: twoDaysAgo } });
  assert.equal(old?.lastChecked, null);
  assert.equal(freshness(old ? lastKnownCurrent(old) : null, now), 'stale');
});

test('the index age a page shows is the last check, not the last file indexed', () => {
  const now = 1_800_000_000_000;
  const threeDaysAgo = now - 3 * 86_400_000;
  // ax_status of a checkout nobody edited: the newest file was indexed days ago,
  // a document was rewritten two hours ago, and a sync confirmed it a minute ago.
  const s = indexStatsFrom({ lastIndexedAt: threeDaysAgo, stats: { nodeCount: 1, edgeCount: 1, fileCount: 1, lastUpdated: now - 7_200_000, lastChecked: now - 60_000 } });
  assert.deepEqual(s ? indexAge(s) : null, { at: now - 60_000, checked: true });
  // A change written after the last check is the newer fact: "updated", not "checked".
  const written = indexStatsFrom({ stats: { nodeCount: 1, edgeCount: 1, fileCount: 1, lastUpdated: now - 30_000, lastChecked: now - 60_000 } });
  assert.deepEqual(written ? indexAge(written) : null, { at: now - 30_000, checked: false });
  // A server too old to report the check: the last change, or the newest file when that is all it gives.
  const old = indexStatsFrom({ lastIndexedAt: threeDaysAgo, stats: { nodeCount: 1, edgeCount: 1, fileCount: 1 } });
  assert.deepEqual(old ? indexAge(old) : null, { at: threeDaysAgo, checked: false });
  // Never indexed: no age at all.
  assert.equal(indexAge({ lastUpdated: null, lastChecked: null }), null);
  assert.equal(indexAge({ lastUpdated: 0, lastChecked: 0 }), null);
});
