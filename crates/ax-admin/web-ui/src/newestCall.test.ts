import assert from 'node:assert/strict';
import { test } from 'node:test';
import { newestOnly } from './newestCall.ts';

/** A piece of work that ends when the test says so, and notes whether it was still the newest then. */
function work(log: string[], name: string) {
  let finish!: () => void;
  const answered = new Promise<void>((done) => { finish = done; });
  return {
    finish,
    run: async (current: () => boolean) => {
      await answered;
      log.push(`${name}:${current() ? 'shown' : 'dropped'}`);
    },
  };
}

/** Whether `promise` has ended once everything that is ready to run has run. */
async function ended(promise: Promise<void>): Promise<boolean> {
  let done = false;
  void promise.then(() => { done = true; });
  await new Promise((r) => setTimeout(r, 0));
  return done;
}

test('a call that nothing overtakes is shown and ends with its work', async () => {
  const calls = newestOnly();
  const log: string[] = [];
  const only = work(log, 'only');
  const call = calls.run(only.run);
  assert.equal(await ended(call), false);
  only.finish();
  await call;
  assert.deepEqual(log, ['only:shown']);
});

test('an overtaken call is dropped and ends when the newest call has ended, not before', async () => {
  const calls = newestOnly();
  const log: string[] = [];
  const first = work(log, 'first');
  const second = work(log, 'second');
  const waitedFor = calls.run(first.run);
  const newer = calls.run(second.run);
  // The older answer comes first. Whoever waits for that call does not go on yet: what is shown
  // is still what it was before either call.
  first.finish();
  assert.equal(await ended(waitedFor), false);
  assert.deepEqual(log, ['first:dropped']);
  second.finish();
  await waitedFor;
  await newer;
  assert.deepEqual(log, ['first:dropped', 'second:shown']);
});

test('the newest answer first: the older call still ends, without changing what is shown', async () => {
  const calls = newestOnly();
  const log: string[] = [];
  const first = work(log, 'first');
  const second = work(log, 'second');
  const older = calls.run(first.run);
  const newer = calls.run(second.run);
  second.finish();
  await newer;
  assert.equal(await ended(older), false);
  first.finish();
  await older;
  assert.deepEqual(log, ['second:shown', 'first:dropped']);
});

test('overtaken more than once, a call ends with the last of them', async () => {
  const calls = newestOnly();
  const log: string[] = [];
  const first = work(log, 'first');
  const second = work(log, 'second');
  const waitedFor = calls.run(first.run);
  const middle = calls.run(second.run);
  first.finish();
  assert.equal(await ended(waitedFor), false);
  // A third call starts while the second is on its way.
  const third = work(log, 'third');
  const last = calls.run(third.run);
  second.finish();
  assert.equal(await ended(middle), false);
  assert.equal(await ended(waitedFor), false);
  third.finish();
  await Promise.all([waitedFor, middle, last]);
  assert.deepEqual(log, ['first:dropped', 'second:dropped', 'third:shown']);
});

test('a call after the others have ended stands on its own', async () => {
  const calls = newestOnly();
  const log: string[] = [];
  const first = work(log, 'first');
  const done = calls.run(first.run);
  first.finish();
  await done;
  const second = work(log, 'second');
  const later = calls.run(second.run);
  assert.equal(await ended(later), false);
  second.finish();
  await later;
  assert.deepEqual(log, ['first:shown', 'second:shown']);
});

test('after drop no call is shown, and each still ends', async () => {
  const calls = newestOnly();
  const log: string[] = [];
  const first = work(log, 'first');
  const second = work(log, 'second');
  const a = calls.run(first.run);
  const b = calls.run(second.run);
  calls.drop();
  second.finish();
  first.finish();
  await Promise.all([a, b]);
  assert.deepEqual(log, ['second:dropped', 'first:dropped']);
});

test('a call whose work fails fails, and the next call is not held up by it', async () => {
  const calls = newestOnly();
  const failed = calls.run(async () => { throw new Error('no answer'); });
  await assert.rejects(failed, /no answer/);
  const log: string[] = [];
  const next = work(log, 'next');
  const call = calls.run(next.run);
  next.finish();
  await call;
  assert.deepEqual(log, ['next:shown']);
});
