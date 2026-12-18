import { test } from 'node:test';
import assert from 'node:assert/strict';
import { heightOf, indexAt, isJump, keptLayout, offsetOf, pagesFor, RangeCache, refreshPlan, scaleOf, scrollFor, windowOf } from './virtualModel.ts';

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

test('F-023: an open call taller than the overscan stays rendered while the view is inside it', () => {
  // 500 calls of 32 px; call 10 is open and its details are 3,000 px tall.
  const rows = { count: 500, estimate: 32 };
  const open = 10;
  const tall = 3_000;
  // The view (600 px) is 2,000 px down into the open call.
  const scrollTop = open * 32 + 2_000;
  const without = windowOf(rows, scrollTop, 600, 6);
  assert.ok(without.start > open, 'with fixed-height rows the open call leaves the window and unmounts');
  const kept = keptLayout(rows, open, tall);
  const w = windowOf(kept, scrollTop, 600, 6);
  assert.ok(w.start <= open && open < w.end, 'the open call is still rendered');
  assert.equal(offsetOf(kept, open + 1), open * 32 + tall, 'the rows below the open call start after it');
  // Past its end the next calls are in view again.
  const below = windowOf(kept, open * 32 + tall + 100, 600, 6);
  assert.ok(below.start <= open + 1 + 6 && below.end > open + 1);
  // No kept row, or one that is the usual height, changes nothing.
  assert.equal(keptLayout(rows, null, tall), rows);
  assert.equal(keptLayout(rows, open, 32), rows);
  assert.equal(keptLayout(rows, 900, tall), rows, 'a row past the end is ignored');
});

test('F-032: a live refresh re-reads the held pages near the view and drops the rest', () => {
  // Pages of one week: weeks 0..9 held, the view shows weeks 3..4; week 0 comes from the seed.
  const plan = refreshPlan([0, 1, 2, 3, 4, 5, 6, 9], { start: 3, end: 5 }, 1, 1);
  assert.deepEqual(plan.reread, [2, 3, 4, 5], 'the weeks in view and one on each side are read again in place');
  assert.deepEqual(plan.drop, [1, 6, 9], 'older weeks out of view are read again when they come back');
  assert.ok(!plan.reread.includes(0) && !plan.drop.includes(0), 'the seeded week is refreshed by its own query');
  assert.deepEqual(refreshPlan([0, 1], null, 1, 0), { reread: [], drop: [0, 1] });
  const cache = new RangeCache<number>(1, 'k');
  cache.put(0, [1]); cache.put(4, [2]); cache.put(2, [3]);
  assert.deepEqual(cache.heldPages(), [0, 2, 4]);
  cache.drop(2);
  assert.deepEqual(cache.heldPages(), [0, 4]);
  assert.equal(cache.missing(2, 3).length, 1, 'a dropped page is read again');
});
