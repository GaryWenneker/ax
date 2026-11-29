import assert from 'node:assert/strict';
import { test } from 'node:test';
import { QueryStore, queryKey, type Result, type SnapshotStorage } from './queryStore.ts';

const ok = (text: string, structuredContent: unknown = null): Result => ({ text, structuredContent, isError: false });

function memoryStorage(): SnapshotStorage & { data: Map<string, string> } {
  const data = new Map<string, string>();
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => { data.set(k, v); }, removeItem: (k) => { data.delete(k); } };
}

test('keys ignore argument order and undefined values', () => {
  assert.equal(queryKey('t', { b: 1, a: { d: 2, c: undefined } }), queryKey('t', { a: { d: 2 }, b: 1 }));
  assert.notEqual(queryKey('t', { a: 1 }), queryKey('u', { a: 1 }));
});

test('identical calls in flight are shared, and a fresh result is not fetched again', async () => {
  let calls = 0;
  const store = new QueryStore(async () => { calls += 1; return ok(`r${calls}`); });
  const [a, b] = await Promise.all([store.fetch('ax_rules'), store.fetch('ax_rules')]);
  assert.equal(calls, 1);
  assert.equal(a?.text, 'r1');
  assert.equal(b?.text, 'r1');
  await store.fetch('ax_rules');
  assert.equal(calls, 1, 'young result reused');
  await store.fetch('ax_rules', {}, { force: true });
  assert.equal(calls, 2);
});

test('a failed refresh keeps the last good result and reports the error', async () => {
  let fail = false;
  const store = new QueryStore(async () => { if (fail) throw new Error('down'); return ok('good'); });
  await store.fetch('ax_status');
  fail = true;
  await assert.rejects(store.fetch('ax_status', {}, { force: true }));
  const entry = store.get(queryKey('ax_status'));
  assert.equal(entry.result?.text, 'good');
  assert.equal(entry.error, 'down');
});

test('an optimistic change shows at once, is not overwritten by an older answer, and can be rolled back', async () => {
  let release: (r: Result) => void = () => {};
  let first = true;
  const store = new QueryStore(() => (first ? (first = false, Promise.resolve(ok('v1'))) : new Promise<Result>((r) => { release = r; })));
  await store.fetch('ax_rules');
  const slow = store.fetch('ax_rules', {}, { force: true });
  const rollback = store.optimistic('ax_rules', {}, (r) => ({ ...r, text: 'optimistic' }));
  release(ok('stale answer'));
  await slow;
  assert.equal(store.get(queryKey('ax_rules')).result?.text, 'optimistic');
  rollback();
  assert.equal(store.get(queryKey('ax_rules')).result?.text, 'v1');
});

test('invalidate reloads only watched results of the named tools', async () => {
  const seen: string[] = [];
  const store = new QueryStore(async (tool) => { seen.push(tool); return ok(tool); });
  await store.fetch('ax_rules');
  await store.fetch('ax_status');
  const stop = store.subscribe(queryKey('ax_rules'), () => {});
  store.invalidate(['ax_rules', 'ax_status']);
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(seen, ['ax_rules', 'ax_status', 'ax_rules']);
  assert.equal(store.get(queryKey('ax_status')).at, 0, 'unwatched result is marked old');
  stop();
});

test('a snapshot survives a restart, counts as old, and is removed by clear', async () => {
  const storage = memoryStorage();
  const first = new QueryStore(async () => ok('saved', { n: 1 }), storage, 'snap');
  await first.fetch('ax_rules', { prompt: 'x' });
  const second = new QueryStore(async () => ok('new'), storage, 'snap');
  const entry = second.get(queryKey('ax_rules', { prompt: 'x' }));
  assert.equal(entry.result?.text, 'saved');
  assert.equal(entry.at, 0);
  second.clear();
  assert.equal(storage.data.has('snap'), false);
});

test('error results and huge results are not written to the snapshot', async () => {
  const storage = memoryStorage();
  const store = new QueryStore(async (tool) => (tool === 'big' ? ok('x'.repeat(200_000)) : { text: 'no', structuredContent: null, isError: true }), storage, 'snap');
  await store.fetch('big');
  await store.fetch('bad');
  const saved = JSON.parse(storage.data.get('snap') ?? '{"rows":[]}') as { rows: unknown[] };
  assert.equal(saved.rows.length, 0);
});

test('broken storage does not break the cache', async () => {
  const broken: SnapshotStorage = { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('full'); }, removeItem: () => { throw new Error('denied'); } };
  const store = new QueryStore(async () => ok('fine'), broken, 'snap');
  assert.equal((await store.fetch('ax_rules'))?.text, 'fine');
  store.clear();
});
