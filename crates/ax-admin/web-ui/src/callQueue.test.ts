import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createLimiter, retryWhenBusy } from './callQueue.ts';

test('the limiter never runs more than its maximum and keeps the order', async () => {
  const run = createLimiter(2);
  let active = 0;
  let peak = 0;
  const started: number[] = [];
  const tasks = [0, 1, 2, 3, 4].map((i) => run(async () => {
    started.push(i);
    active++;
    peak = Math.max(peak, active);
    await new Promise((r) => setTimeout(r, 5));
    active--;
    return i;
  }));
  assert.deepEqual(await Promise.all(tasks), [0, 1, 2, 3, 4]);
  assert.equal(peak, 2);
  assert.deepEqual(started, [0, 1, 2, 3, 4]);
});

test('a failing task frees its place', async () => {
  const run = createLimiter(1);
  await assert.rejects(run(async () => { throw new Error('boom'); }));
  assert.equal(await run(async () => 'next'), 'next');
});

test('busy answers are tried again, other errors are not', async () => {
  const slept: number[] = [];
  const sleep = async (ms: number) => { slept.push(ms); };
  let calls = 0;
  const value = await retryWhenBusy(async () => {
    calls++;
    if (calls < 3) throw new Error('busy');
    return 'ok';
  }, (e) => e instanceof Error && e.message === 'busy', [10, 20, 30], sleep);
  assert.equal(value, 'ok');
  assert.deepEqual(slept, [10, 20]);

  let other = 0;
  await assert.rejects(retryWhenBusy(async () => { other++; throw new Error('nope'); }, () => false, [10], sleep));
  assert.equal(other, 1);

  let always = 0;
  await assert.rejects(retryWhenBusy(async () => { always++; throw new Error('busy'); }, () => true, [1, 2], sleep));
  assert.equal(always, 3);
});
