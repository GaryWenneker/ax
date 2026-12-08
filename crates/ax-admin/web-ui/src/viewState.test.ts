// SPEC-07 U1-U3 (scenarios 1-3, 14): a failed request is never an empty
// result, the seven application states are told apart, and an action runs once.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Result } from './store/queryStore.ts';
import { createLatest, createOnce, failureOf, keptViewOf, nextKept, staleNote, stateOf, type QueryLike } from './viewState.ts';

const ok = (structuredContent: unknown, text = 'done'): Result => ({ text, structuredContent, isError: false });
const refused = (text: string): Result => ({ text, structuredContent: null, isError: true });
const query = (over: Partial<QueryLike>): QueryLike => ({ result: null, error: null, loading: false, ...over });
const runs = (data: unknown) => !Array.isArray((data as { runs?: unknown[] } | null)?.runs) || (data as { runs: unknown[] }).runs.length === 0;

test('a refused call is a failure with the server text, never empty', () => {
  const q = query({ result: refused('orchestration: the client role cannot approve runs') });
  assert.equal(failureOf(q), 'orchestration: the client role cannot approve runs');
  assert.deepEqual(stateOf(q, { isEmpty: runs }), { state: 'failed', message: 'orchestration: the client role cannot approve runs' });
  // A refusal without a text still says that it failed.
  assert.equal(stateOf(query({ result: refused('') }), { isEmpty: runs }).state, 'failed');
  assert.match(stateOf(query({ result: refused('') }), { isEmpty: runs }).message ?? '', /refused|failed/);
});

test('no answer at all is unavailable, also with an older result on screen', () => {
  assert.deepEqual(stateOf(query({ error: 'Failed to fetch' }), {}), { state: 'unavailable', message: 'Failed to fetch' });
  const stale = query({ error: 'Failed to fetch', result: ok({ runs: [{ id: 'r' }] }) });
  assert.equal(stateOf(stale, { isEmpty: runs }).state, 'unavailable');
  assert.equal(failureOf(stale), 'Failed to fetch');
});

test('the seven states each have their input', () => {
  assert.equal(stateOf(query({ loading: true }), {}).state, 'loading');
  // Not asked yet (no arguments) is still loading, not empty.
  assert.equal(stateOf(query({}), {}).state, 'loading');
  assert.equal(stateOf(query({ result: ok({ runs: [] }) }), { isEmpty: runs }).state, 'empty');
  assert.equal(stateOf(query({ result: ok({ runs: [{ id: 'r' }] }) }), { isEmpty: runs }).state, 'ready');
  // The server's module-off answer, and a stored project read while off.
  // Review 4: the server's real off answer; its text repeats "turn it on", which the panel says itself.
  const off = ok({ module: { enabled: false, reason: 'agent orchestration is off on this machine' }, empty: true },
    'agent orchestration is off on this machine; turn it on under Settings > Optional modules. Nothing is stored for it in this project.');
  assert.deepEqual(stateOf(query({ result: off }), { isEmpty: runs }), { state: 'disabled', message: 'Agent orchestration is off on this machine. Nothing is stored for it in this project.' });
  const stored = ok({ runs: [{ id: 'r' }], module: { enabled: false } }, 'runs');
  assert.equal(stateOf(query({ result: stored }), { isEmpty: runs }).state, 'disabled');
  // Review 2: a stored read says why the module is off, not the action's summary.
  // Review 3: the server's reason is a fragment; the panel makes it a sentence.
  const why = ok({ runs: [{ id: 'r' }], module: { enabled: false, reason: 'agent orchestration is off on this machine' } }, '1 runs');
  assert.deepEqual(stateOf(query({ result: why }), { isEmpty: runs }), { state: 'disabled', message: 'Agent orchestration is off on this machine.' });
  assert.deepEqual(stateOf(query({ result: stored }), { isEmpty: runs }), { state: 'disabled', message: 'Agent orchestration is off.' });
  // A warning on the answer, or what the caller calls degraded.
  const warned = ok({ runs: [{ id: 'r' }], warning: 'the agents could not be refreshed' });
  assert.deepEqual(stateOf(query({ result: warned }), { isEmpty: runs }), { state: 'degraded', message: 'the agents could not be refreshed' });
  const noHost = ok({ runs: [{ id: 'r' }] });
  assert.deepEqual(stateOf(query({ result: noHost }), { isEmpty: runs, degraded: () => 'no service holds the lease' }), { state: 'degraded', message: 'no service holds the lease' });
  assert.equal(stateOf(query({ result: refused('no') }), {}).state, 'failed');
  assert.equal(stateOf(query({ error: 'offline' }), {}).state, 'unavailable');
});

test('a refresh that is loading keeps the shown state', () => {
  const q = query({ loading: false, result: ok({ runs: [{ id: 'r' }] }) });
  assert.equal(stateOf(q, { isEmpty: runs }).state, 'ready');
});

test('an action runs once while it is in flight', async () => {
  const once = createOnce();
  let calls = 0;
  let release: () => void = () => {};
  const slow = () => new Promise<string>((resolve) => { calls += 1; release = () => resolve('ok'); });
  const first = once.run(slow);
  assert.equal(once.busy(), true);
  const second = await once.run(slow);
  assert.equal(second, undefined, 'the second click is ignored');
  release();
  assert.equal(await first, 'ok');
  assert.equal(calls, 1);
  assert.equal(once.busy(), false);
  // After it finished, the next click runs again; a throw also frees it.
  await once.run(async () => { calls += 1; });
  await assert.rejects(once.run(async () => { throw new Error('boom'); }));
  assert.equal(once.busy(), false);
  assert.equal(calls, 2);
});

test('busy listeners hear the start and the end', async () => {
  const once = createOnce();
  const seen: boolean[] = [];
  once.subscribe(() => seen.push(once.busy()));
  await once.run(async () => 'x');
  assert.deepEqual(seen, [true, false]);
});

test('only the answer of the last call begun counts; a drop makes every call in flight stale (review 10-R4 A3)', () => {
  const latest = createLatest();
  assert.equal(latest.busy(), false);
  const first = latest.begin();
  assert.equal(latest.busy(), true);
  assert.equal(latest.current(first), true);
  // A second call supersedes the first: the first answer is stale, the second is not.
  const second = latest.begin();
  assert.equal(latest.current(first), false);
  assert.equal(latest.current(second), true);
  // The first one ending does not end the second.
  latest.end(first);
  assert.equal(latest.busy(), true);
  latest.end(second);
  assert.equal(latest.busy(), false);
  // An edit drops the call in flight: its answer is stale and nothing is busy any more.
  const third = latest.begin();
  latest.drop();
  assert.equal(latest.current(third), false);
  assert.equal(latest.busy(), false);
  latest.end(third);
  assert.equal(latest.busy(), false);
  // Listeners hear each change of busy.
  let heard = 0;
  const stop = latest.subscribe(() => { heard += 1; });
  const fourth = latest.begin();
  latest.end(fourth);
  stop();
  latest.begin();
  assert.equal(heard, 2);
});

// Review 10-R10 A1: a poll that fails after a good read keeps the last good read on screen, with an alert.
test('a good read is kept; a refusal or no answer keeps the one before (review 10-R10 A1)', () => {
  const good = ok({ runs: [{ id: 'r' }] });
  const first = nextKept(null, { ...query({ result: good }), at: 1_000 });
  assert.deepEqual(first, { result: good, at: 1_000 });
  // The same result again keeps its time; no answer keeps the read and its time.
  assert.equal(nextKept(first, { ...query({ result: good }), at: 1_000 }), first);
  assert.equal(nextKept(first, { ...query({ result: good, error: 'Failed to fetch' }), at: 1_000 }), first);
  // A refusal replaces the result in the store, never the kept read.
  assert.equal(nextKept(first, { ...query({ result: refused('no') }), at: 9_000 }), first);
  // A newer good read replaces it.
  const newer = ok({ runs: [{ id: 's' }] });
  assert.deepEqual(nextKept(first, { ...query({ result: newer }), at: 7_000 }), { result: newer, at: 7_000 });
  assert.equal(nextKept(null, { ...query({ error: 'Failed to fetch' }), at: 0 }), null);
});

test('a result of unknown time (at 0) is never kept: a reload or invalidate shows a failed read as an error (review 10-R11 A1)', () => {
  const good = ok({ runs: [{ id: 'r' }] });
  // After a reload the store restores the saved result with at 0; the first fetch then fails.
  const restored = nextKept(null, { ...query({ result: good, error: 'Failed to fetch' }), at: 0 });
  assert.equal(restored, null);
  assert.deepEqual(keptViewOf(query({ result: good, error: 'Failed to fetch' }), restored, { isEmpty: runs }),
    { view: { state: 'unavailable', message: 'Failed to fetch' }, data: good.structuredContent, stale: null });
  // The restored result before its fetch answers is not kept either, so a refusal after it is an error.
  const shown = nextKept(null, { ...query({ result: good }), at: 0 });
  assert.equal(shown, null);
  assert.equal(keptViewOf(query({ result: refused('orchestration is busy') }), shown, { isEmpty: runs }).view.state, 'failed');
  // A view that mounts after invalidate() (at 0 again) keeps nothing; one that kept the read before keeps it.
  assert.equal(nextKept(null, { ...query({ result: good }), at: 0 }), null);
  const before = { result: good, at: 1_000 };
  assert.equal(nextKept(before, { ...query({ result: good }), at: 0 }), before);
  // A newer result of unknown time does not replace the kept read with a made-up time.
  const other = ok({ runs: [{ id: 's' }] });
  assert.equal(nextKept(before, { ...query({ result: other }), at: 0 }), before);
});

test('a failed poll after a good read shows the last read and why; the first failure stays an error (review 10-R10 A1)', () => {
  const good = ok({ runs: [{ id: 'r' }] });
  const kept = { result: good, at: 1_000 };
  // No answer: the store keeps the old result but sets error.
  const lost = keptViewOf(query({ result: good, error: 'Failed to fetch' }), kept, { isEmpty: runs });
  assert.deepEqual(lost.view, { state: 'ready', message: null });
  assert.equal(lost.data, good.structuredContent);
  assert.deepEqual(lost.stale, { message: 'Failed to fetch', at: 1_000 });
  // A refusal: the store holds the refusal, the view the kept read.
  const said = keptViewOf(query({ result: refused('orchestration is busy') }), kept, { isEmpty: runs });
  assert.equal(said.view.state, 'ready');
  assert.equal(said.data, good.structuredContent);
  assert.deepEqual(said.stale, { message: 'orchestration is busy', at: 1_000 });
  // A degraded read stays degraded with its reason.
  const warned = { result: ok({ runs: [{ id: 'r' }], warning: 'No service holds the lease.' }), at: 2_000 };
  assert.deepEqual(keptViewOf(query({ error: 'Failed to fetch', result: warned.result }), warned, { isEmpty: runs }).view, { state: 'degraded', message: 'No service holds the lease.' });
  // The first read failing has nothing kept: an error, never an empty list.
  assert.deepEqual(keptViewOf(query({ error: 'Failed to fetch' }), null, { isEmpty: runs }), { view: { state: 'unavailable', message: 'Failed to fetch' }, data: null, stale: null });
  assert.equal(keptViewOf(query({ result: refused('no') }), null, { isEmpty: runs }).view.state, 'failed');
  // A kept read that was empty or off is not shown in place of the failure.
  const none = { result: ok({ runs: [] }), at: 1_000 };
  assert.equal(keptViewOf(query({ result: refused('no') }), none, { isEmpty: runs }).view.state, 'failed');
  // Without a failure the view is the query's own.
  const fresh = keptViewOf(query({ result: good }), kept, { isEmpty: runs });
  assert.deepEqual(fresh, { view: { state: 'ready', message: null }, data: good.structuredContent, stale: null });
});

test('the alert over a kept read names what, why and when (review 10-R10 A1)', () => {
  assert.equal(staleNote('the workflow run', 'Failed to fetch', '14:03:05'),
    'The workflow run could not be read again: Failed to fetch. This is the last read, from 14:03:05.');
  assert.equal(staleNote('the workflow runs', 'orchestration is busy.  ', '09:00:00'),
    'The workflow runs could not be read again: orchestration is busy. This is the last read, from 09:00:00.');
});
