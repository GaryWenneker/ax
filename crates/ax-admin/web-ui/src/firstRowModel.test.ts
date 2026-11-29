import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FIRST_ROW_START, firstRowRefollow, firstRowStep, firstRowStop, type FirstRowInput, type FirstRowState } from './firstRowModel.ts';

const input = (over: Partial<FirstRowInput> = {}): FirstRowInput => ({ active: true, loaded: true, openItem: null, rows: ['a', 'b', 'c'], ...over });
/** Runs the inputs in order and returns what each step opened. */
function run(steps: FirstRowInput[], from: FirstRowState = FIRST_ROW_START): { opened: (string | null)[]; state: FirstRowState } {
  let state = from;
  const opened: (string | null)[] = [];
  for (const step of steps) {
    const out = firstRowStep(state, step);
    state = out.state;
    opened.push(out.open);
  }
  return { opened, state };
}

test('F1: arriving on a loaded list with nothing open opens the first row', () => {
  assert.deepEqual(run([input()]).opened, ['a']);
});

test('F1: the first row is opened only once the list has loaded', () => {
  assert.deepEqual(run([input({ loaded: false, rows: [] }), input({ loaded: false, rows: [] }), input()]).opened, [null, null, 'a']);
});

test('F1: the first row is the top row on screen at that moment', () => {
  assert.deepEqual(run([input({ rows: ['x', 'a'] })]).opened, ['x']);
});

test('F3: an address that names a row keeps that row', () => {
  assert.deepEqual(run([input({ openItem: 'c' })]).opened, [null]);
  // Also when the address was there before the list loaded.
  assert.deepEqual(run([input({ loaded: false, rows: [], openItem: 'c' }), input({ openItem: 'c' })]).opened, [null, null]);
});

test('F3: a named row that the list does not hold is still not replaced', () => {
  assert.deepEqual(run([input({ openItem: 'gone' })]).opened, [null]);
});

test('F5: it happens once per arrival', () => {
  // The page reports the row as open; nothing more is opened.
  assert.deepEqual(run([input(), input({ openItem: 'a' }), input({ openItem: 'a' })]).opened, ['a', null, null]);
});

test('F5: a detail the user closed stays closed', () => {
  assert.deepEqual(run([input(), input({ openItem: 'a' }), input({ openItem: null }), input({ openItem: null })]).opened, ['a', null, null, null]);
});

test('F5: a refresh, a filter or new rows open nothing and move nothing', () => {
  const after = run([input(), input({ openItem: 'a' })]).state;
  assert.deepEqual(run([input({ openItem: 'a', rows: ['new', 'a', 'b'] })], after).opened, [null]);
  assert.deepEqual(run([input({ openItem: null, rows: ['b'] })], after).opened, [null]);
  assert.deepEqual(run([input({ openItem: null, loaded: false, rows: [] }), input({ openItem: null, rows: ['z'] })], after).opened, [null, null]);
});

test('F5: a row named by the address settles the arrival, so closing it opens nothing', () => {
  assert.deepEqual(run([input({ openItem: 'c' }), input({ openItem: null })]).opened, [null, null]);
});

test('F6: an empty list opens nothing, and rows that come later do not open either', () => {
  assert.deepEqual(run([input({ rows: [] }), input({ rows: ['a'] })]).opened, [null, null]);
});

test('F2: leaving and coming back is a new arrival', () => {
  const steps = [input(), input({ openItem: 'a' }), input({ openItem: null }), input({ active: false }), input({ openItem: null })];
  assert.deepEqual(run(steps).opened, ['a', null, null, null, 'a']);
});

test('F4: coming back to a page that still has a row open keeps that row', () => {
  assert.deepEqual(run([input(), input({ active: false, openItem: 'b' }), input({ openItem: 'b' })]).opened, ['a', null, null]);
});

test('F2: a page that is not visible opens nothing', () => {
  assert.deepEqual(run([input({ active: false }), input({ active: false })]).opened, [null, null]);
});

test('F2: leaving before the list loaded drops that arrival; the next one counts', () => {
  const steps = [input({ loaded: false, rows: [] }), input({ active: false }), input({ active: false, rows: ['a'] }), input()];
  assert.deepEqual(run(steps).opened, [null, null, null, 'a']);
});

// ---------- Revision 4: a live list follows its top row ----------

const live = (over: Partial<FirstRowInput> = {}): FirstRowInput => input({ follow: true, ...over });

test('L1: a live list opens the new top row when the list refreshes', () => {
  const steps = [live(), live({ openItem: 'a' }), live({ openItem: 'a', rows: ['n1', 'a', 'b'] }), live({ openItem: 'n1', rows: ['n1', 'a', 'b'] })];
  assert.deepEqual(run(steps).opened, ['a', null, 'n1', null]);
});

test('L1: it keeps following, refresh after refresh', () => {
  const steps = [live(), live({ openItem: 'a', rows: ['n1', 'a'] }), live({ openItem: 'n1', rows: ['n2', 'n1', 'a'] }), live({ openItem: 'n2', rows: ['n3', 'n2'] })];
  assert.deepEqual(run(steps).opened, ['a', 'n1', 'n2', 'n3']);
});

test('L1: a refresh in progress is not followed; its answer is', () => {
  const steps = [live(), live({ openItem: 'a', loaded: false, rows: ['n1', 'a'] }), live({ openItem: 'a', rows: ['n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, 'n1']);
});

test('L2: opening another row yourself ends following', () => {
  const steps = [live(), live({ openItem: 'b' }), live({ openItem: 'b', rows: ['n1', 'a', 'b'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null]);
});

test('L2: closing the detail ends following, and it stays closed', () => {
  const steps = [live(), live({ openItem: 'a' }), live({ openItem: null }), live({ openItem: null, rows: ['n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null, null]);
});

test('L2: a click on the row that is already open pins it', () => {
  const after = run([live(), live({ openItem: 'a' })]).state;
  assert.deepEqual(run([live({ openItem: 'a', rows: ['n1', 'a'] })], firstRowStop(after)).opened, [null]);
  // Without the stop the same look follows.
  assert.deepEqual(run([live({ openItem: 'a', rows: ['n1', 'a'] })], after).opened, ['n1']);
});

test('L2: stopping keeps the rest of the visit as it was', () => {
  const after = run([live(), live({ openItem: 'a' })]).state;
  assert.deepEqual(firstRowStop(after), { ...after, following: null });
});

test('L3: a row named by the address is not followed away from', () => {
  const steps = [live({ openItem: 'c' }), live({ openItem: 'c', rows: ['n1', 'a', 'b', 'c'] })];
  assert.deepEqual(run(steps).opened, [null, null]);
});

test('L4: the top row under a new filter is followed', () => {
  const steps = [live(), live({ openItem: 'a' }), live({ openItem: 'a', loaded: false, rows: [] }), live({ openItem: 'a', rows: ['c'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null, 'c']);
});

test('L4: a filter that clears the open row goes on following when the page asks for it', () => {
  // The Call log closes its open call when the filter changes; refollow says that was the page, not the user.
  const after = firstRowRefollow(run([live(), live({ openItem: 'a' })]).state);
  assert.deepEqual(run([live({ openItem: null, loaded: false, rows: [] }), live({ openItem: null, rows: ['x', 'y'] }), live({ openItem: 'x', rows: ['z', 'x'] })], after).opened, [null, 'x', 'z']);
});

test('L4: refollow does nothing on a page that is not following', () => {
  const pinned = firstRowStop(run([live(), live({ openItem: 'a' })]).state);
  assert.equal(firstRowRefollow(pinned), pinned);
  assert.deepEqual(run([live({ openItem: null, rows: ['x'] })], firstRowRefollow(pinned)).opened, [null]);
});

test('L5: leaving ends following; the next arrival starts it again', () => {
  const steps = [live(), live({ openItem: 'a' }), live({ active: false, openItem: 'a', rows: ['n1', 'a'] }), live({ openItem: null, rows: ['n2', 'n1'] }), live({ openItem: 'n2', rows: ['n3', 'n2'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null, 'n2', 'n3']);
});

test('L5: coming back to a row kept from the visit before does not follow', () => {
  const steps = [live(), live({ active: false, openItem: 'a' }), live({ openItem: 'a', rows: ['n1', 'a'] }), live({ openItem: 'a', rows: ['n2', 'n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null, null]);
});

test('L7: an empty list while following closes nothing, and following goes on', () => {
  const steps = [live(), live({ openItem: 'a', rows: [] }), live({ openItem: 'a', rows: ['n1'] })];
  assert.deepEqual(run(steps).opened, ['a', null, 'n1']);
});

test('revision 3 holds for a page that does not follow', () => {
  const steps = [input(), input({ openItem: 'a', rows: ['n1', 'a'] }), input({ openItem: 'a', rows: ['n2', 'n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null]);
  assert.equal(run(steps).state.following, null);
});

test('L2: going back to the row the page had opened does not start following again', () => {
  const steps = [live(), live({ openItem: 'a' }), live({ openItem: 'b' }), live({ openItem: 'a' }), live({ openItem: 'a', rows: ['n1', 'a', 'b'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null, null, null]);
});

// Found in the browser: a list refresh re-renders the page once before the row it just opened is shown.

test('L1: a look that does not show the opened row yet does not end following', () => {
  const steps = [live(), live({ openItem: null, loaded: false }), live({ openItem: 'a', loaded: false }), live({ openItem: 'a', rows: ['n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null, 'n1']);
});

test('L1: the same holds for a followed row that is not shown yet', () => {
  const steps = [live(), live({ openItem: 'a' }), live({ openItem: 'a', rows: ['n1', 'a'] }), live({ openItem: 'a', rows: ['n1', 'a'], loaded: false }), live({ openItem: 'n1', rows: ['n2', 'n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, 'n1', null, 'n2']);
});

test('L1: nothing more is opened while the opened row is not shown yet', () => {
  const steps = [live(), live({ openItem: null, rows: ['n1', 'a'] }), live({ openItem: 'a', rows: ['n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, 'n1']);
});

test('L2: another row chosen before the opened row was shown ends following', () => {
  const steps = [live(), live({ openItem: 'b' }), live({ openItem: 'b', rows: ['n1', 'a', 'b'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null]);
  const later = [live(), live({ openItem: 'a' }), live({ openItem: 'a', rows: ['n1', 'a'] }), live({ openItem: 'b', rows: ['n1', 'a', 'b'] }), live({ openItem: 'b', rows: ['n2', 'n1', 'a', 'b'] })];
  assert.deepEqual(run(later).opened, ['a', null, 'n1', null, null]);
});

test('L2: once the opened row was shown, a look without it ends following', () => {
  const steps = [live(), live({ openItem: 'a' }), live({ openItem: null }), live({ openItem: 'a', rows: ['n1', 'a'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null, null]);
});

test('L2: a row chosen before the opened row was shown ends following for good', () => {
  const steps = [live(), live({ openItem: 'b' }), live({ openItem: 'a', rows: ['n1', 'a', 'b'] })];
  assert.deepEqual(run(steps).opened, ['a', null, null]);
});
