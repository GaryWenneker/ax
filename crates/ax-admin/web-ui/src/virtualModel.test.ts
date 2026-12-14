import { test } from 'node:test';
import assert from 'node:assert/strict';
import { heightOf, indexAt, isJump, offsetOf, pagesFor, RangeCache, scaleOf, scrollFor, windowOf } from './virtualModel.ts';

test('offsets and heights follow the estimate and the measured rows', () => {
  const plain = { count: 10_000, estimate: 40 };
  assert.equal(offsetOf(plain, 0), 0);
  assert.equal(offsetOf(plain, 25), 1000);
  assert.equal(heightOf(plain), 400_000);
  const sizes = new Map([[3, 140]]);
  const opened = { count: 10, estimate: 40, sizes };
  assert.equal(offsetOf(opened, 3), 120);
  assert.equal(offsetOf(opened, 4), 260, 'the open row pushes the rows below it down');
  assert.equal(heightOf(opened), 500);
  assert.equal(indexAt(opened, 259), 3);
  assert.equal(indexAt(opened, 260), 4);
  assert.equal(indexAt(plain, 1_000_000), 9_999, 'past the end is the last row');
});

test('the window holds the rows in view plus the overscan, and the spacers fill the rest', () => {
  const layout = { count: 10_000, estimate: 40 };
  const w = windowOf(layout, 4000, 400, 5);
  assert.equal(w.start, 95);
  assert.equal(w.end, 116);
  assert.equal(w.before, 95 * 40);
  assert.equal(w.before + (w.end - w.start) * 40 + w.after, 400_000, 'the scrollbar spans every row from the start');
  assert.ok(w.end - w.start < 30, 'only a few rows are rendered');
  const top = windowOf(layout, 0, 400, 5);
  assert.equal(top.start, 0);
  assert.equal(top.end, 16);
  const end = windowOf(layout, 400_000, 400, 5);
  assert.equal(end.end, 10_000, 'scrolled to the end shows the last row');
  assert.deepEqual(windowOf({ count: 0, estimate: 40 }, 0, 400), { start: 0, end: 0, before: 0, after: 0, scrollHeight: 0 });
});

test('a list taller than a browser can scroll is scaled, and its end is still reached', () => {
  const layout = { count: 435_000, estimate: 44 };
  const full = heightOf(layout);
  const max = 15_000_000;
  const scale = scaleOf(full, max);
  assert.ok(scale < 1);
  const w = windowOf(layout, max, 600, 4, max);
  assert.equal(w.scrollHeight, max);
  assert.equal(w.end, 435_000, 'the bottom of the scrollbar is the last row');
  const mid = windowOf(layout, max / 2, 600, 4, max);
  assert.ok(Math.abs(mid.start - 217_500) < 50, `the middle of the scrollbar is the middle row (${mid.start})`);
  assert.ok(mid.before <= max / 2 && mid.before + (mid.end - mid.start) * 44 >= max / 2, 'the rendered rows sit in the view');
});

test('scrolling to a row brings it just into view or to the top', () => {
  const layout = { count: 1000, estimate: 40 };
  assert.equal(scrollFor(layout, 50, 0, 400, 'start'), 2000);
  assert.equal(scrollFor(layout, 50, 0, 400), 2040 - 400, 'below the view: its bottom meets the bottom');
  assert.equal(scrollFor(layout, 5, 2000, 400), 200, 'above the view: its top meets the top');
  assert.equal(scrollFor(layout, 52, 2000, 400), 2000, 'in view: nothing moves');
});

test('pages of a range', () => {
  assert.deepEqual(pagesFor(0, 100, 100), [0]);
  assert.deepEqual(pagesFor(95, 116, 100), [0, 1]);
  assert.deepEqual(pagesFor(10, 10, 100), []);
  assert.deepEqual(pagesFor(9_950, 10_000, 100), [99]);
});

test('the range cache holds pages, says what is missing, and forgets the least used', () => {
  const cache = new RangeCache<string>(10, 'a', 3);
  assert.deepEqual(cache.missing(0, 25), [0, 1, 2]);
  cache.markLoading(1);
  assert.deepEqual(cache.missing(0, 25), [0, 2], 'a page being read is not asked for twice');
  cache.put(0, Array.from({ length: 10 }, (_, i) => `r${i}`));
  cache.put(1, Array.from({ length: 10 }, (_, i) => `r${10 + i}`));
  assert.equal(cache.row(13), 'r13');
  assert.equal(cache.row(25), undefined);
  assert.equal(cache.isLoading(1), false);
  cache.put(2, ['x']);
  cache.touch(0, 10);
  cache.put(3, ['y']);
  assert.equal(cache.size, 3);
  assert.equal(cache.hasPage(1), false, 'the least recently used page went');
  assert.equal(cache.hasPage(0), true, 'a page just in view stays');
  assert.deepEqual(cache.loaded().map((r) => r.index).slice(0, 3), [0, 1, 2]);
  cache.reset('b');
  assert.equal(cache.size, 0);
  assert.equal(cache.key, 'b');
});

test('a jump is a range that does not touch the one before', () => {
  assert.equal(isJump(null, { start: 0, end: 20 }), false);
  assert.equal(isJump({ start: 0, end: 20 }, { start: 10, end: 30 }), false);
  assert.equal(isJump({ start: 0, end: 20 }, { start: 9_000, end: 9_020 }), true);
});
