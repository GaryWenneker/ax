import assert from 'node:assert/strict';
import { test } from 'node:test';
import { lookOf, nextDelay, reaction, WATCH_BASE_MS, WATCH_MAX_MS } from './healthWatch.ts';

test('the watch looks every 10 s while ax answers and backs off to a minute otherwise', () => {
  assert.equal(nextDelay(WATCH_BASE_MS, 'up'), WATCH_BASE_MS);
  assert.equal(nextDelay(40_000, 'up'), WATCH_BASE_MS);
  assert.equal(nextDelay(WATCH_BASE_MS, 'down'), 20_000);
  assert.equal(nextDelay(20_000, 'failed'), 40_000);
  assert.equal(nextDelay(40_000, 'down'), WATCH_MAX_MS);
  assert.equal(nextDelay(WATCH_MAX_MS, 'down'), WATCH_MAX_MS);
});

test('only no answer at all is down', () => {
  assert.equal(lookOf(null), 'down');
  assert.equal(lookOf(200), 'up');
  assert.equal(lookOf(404), 'up');
  assert.equal(lookOf(503), 'up');
});

test('a ready page shows the banner when ax goes, an error page loads again when it is back', () => {
  assert.equal(reaction('ready', 'down'), 'down');
  assert.equal(reaction('ready', 'up'), null);
  assert.equal(reaction('error', 'up'), 'back');
  assert.equal(reaction('error', 'down'), null);
  assert.equal(reaction('ready', 'failed'), null);
});
