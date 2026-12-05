import assert from 'node:assert/strict';
import { test } from 'node:test';
import { bulkMessage, confirmList, countOf, needing, runBulk } from './bulkModel.ts';

const item = (id: string, enabled = true) => ({ id, enabled });

test('B4: only rows that are not yet in the wanted state are sent', () => {
  const rows = [item('a', true), item('b', false), item('c', true)];
  assert.deepEqual(needing(rows, false).map((r) => r.id), ['a', 'c']);
  assert.deepEqual(needing(rows, true).map((r) => r.id), ['b']);
  assert.deepEqual(needing([item('a', true)], true), []);
});

test('O1: every item is sent once, in order, and all come back done', async () => {
  const seen: string[] = [];
  const outcome = await runBulk([item('a'), item('b'), item('c')], async (it) => { seen.push(it.id); });
  assert.deepEqual(seen, ['a', 'b', 'c']);
  assert.deepEqual(outcome.done.map((d) => d.id), ['a', 'b', 'c']);
  assert.deepEqual(outcome.failed, []);
});

test('O3: a failing item does not stop the run, and its reason is kept', async () => {
  const seen: string[] = [];
  const outcome = await runBulk([item('a'), item('b'), item('c')], async (it) => {
    seen.push(it.id);
    if (it.id === 'b') throw new Error('locked');
  });
  assert.deepEqual(seen, ['a', 'b', 'c']);
  assert.deepEqual(outcome.done.map((d) => d.id), ['a', 'c']);
  assert.deepEqual(outcome.failed.map((f) => [f.item.id, f.error]), [['b', 'locked']]);
});

test('O3: a failure that is not an Error still gets a reason', async () => {
  const outcome = await runBulk([item('a')], () => Promise.reject('nope'));
  assert.deepEqual(outcome.failed.map((f) => f.error), ['The change was refused']);
});

test('B6: one call runs at a time', async () => {
  let running = 0;
  let most = 0;
  await runBulk([item('a'), item('b'), item('c')], async () => {
    running += 1;
    most = Math.max(most, running);
    await new Promise((resolve) => setTimeout(resolve, 2));
    running -= 1;
  });
  assert.equal(most, 1);
});

test('B6: progress counts every finished item, failed ones too', async () => {
  const steps: [number, number][] = [];
  await runBulk([item('a'), item('b')], async (it) => { if (it.id === 'a') throw new Error('x'); }, (k, n) => steps.push([k, n]));
  assert.deepEqual(steps, [[1, 2], [2, 2]]);
});

test('an empty run does nothing', async () => {
  const outcome = await runBulk([], async () => { throw new Error('never'); });
  assert.deepEqual(outcome, { done: [], failed: [] });
});

test('counts read as a person would say them', () => {
  assert.equal(countOf(1, 'rule'), '1 rule');
  assert.equal(countOf(9, 'rule'), '9 rules');
  assert.equal(countOf(0, 'skill'), '0 skills');
  assert.equal(countOf(2, 'memory', 'memories'), '2 memories');
  assert.equal(countOf(1, 'memory', 'memories'), '1 memory');
});

test('O1: all done gives one ok message', () => {
  assert.deepEqual(
    bulkMessage(9, [], { all: (n) => `${n} rules are off.`, verb: 'switched off' }),
    { tone: 'ok', text: '9 rules are off.' },
  );
});

test('O2: a partial run names the counts and the first reason', () => {
  const failed = [{ label: 'old-coder-mandatory', error: 'locked' }, { label: 'other', error: 'gone' }];
  assert.deepEqual(
    bulkMessage(7, failed, { all: () => 'unused', verb: 'switched off' }),
    { tone: 'err', text: '7 of 9 switched off. 2 failed: old-coder-mandatory (locked)' },
  );
});

test('O2: a run where everything failed is an error too', () => {
  assert.deepEqual(
    bulkMessage(0, [{ label: 'a', error: 'no' }], { all: () => 'unused', verb: 'deleted' }),
    { tone: 'err', text: '0 of 1 deleted. 1 failed: a (no)' },
  );
});

test('B5: a short list is named in full', () => {
  assert.equal(confirmList(['a']), 'a');
  assert.equal(confirmList(['a', 'b', 'c']), 'a, b, c');
});

test('B5: ten items still fit, the eleventh becomes "and 1 more"', () => {
  const ten = Array.from({ length: 10 }, (_, i) => `r${i}`);
  assert.equal(confirmList(ten), ten.join(', '));
  assert.equal(confirmList([...ten, 'r10']), `${ten.join(', ')} and 1 more`);
  assert.equal(confirmList([...ten, 'r10', 'r11', 'r12']), `${ten.join(', ')} and 3 more`);
});
