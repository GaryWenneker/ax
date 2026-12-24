import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isNews } from './environmentNews.ts';

test('another window switched: a refused call of the environment this window shows is news', () => {
  assert.equal(isNews(false, 'alpha', 'alpha'), true);
});

test('while this window loads its own change, a refused call of the environment it shows is an echo', () => {
  assert.equal(isNews(true, 'alpha', 'alpha'), false);
});

test('a refused call of an environment this window has left is an echo', () => {
  // The call waited its turn and was sent after the window had moved on to beta.
  assert.equal(isNews(false, 'beta', 'alpha'), false);
  // The window shows no environment: it is loading one, or it disconnected.
  assert.equal(isNews(false, null, 'alpha'), false);
  assert.equal(isNews(true, null, 'alpha'), false);
});
