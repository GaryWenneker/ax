import assert from 'node:assert/strict';
import { test } from 'node:test';
import { anchorOr, extendTo, prune, selectAll, selectRange, toggle, toggleAll, triState, type Row } from './selectionModel.ts';

const row = (id: string, selectable = true): Row => ({ id, selectable });
const ROWS: Row[] = [row('a'), row('b'), row('c', false), row('d'), row('e')];
const ids = (set: ReadonlySet<string>) => [...set].sort();

test('toggle adds a row and takes it out again', () => {
  const one = toggle(new Set(), 'a');
  assert.deepEqual(ids(one), ['a']);
  assert.deepEqual(ids(toggle(one, 'b')), ['a', 'b']);
  assert.deepEqual(ids(toggle(one, 'a')), []);
});

test('toggle leaves the old selection untouched', () => {
  const old = new Set(['a']);
  toggle(old, 'b');
  assert.deepEqual(ids(old), ['a']);
});

test('S4: a range runs from the anchor down to the clicked row and skips rows that cannot be selected', () => {
  assert.deepEqual(ids(selectRange(new Set(['a']), ROWS, 'a', 'd')), ['a', 'b', 'd']);
});

test('S4: a range also runs upwards', () => {
  assert.deepEqual(ids(selectRange(new Set(), ROWS, 'e', 'b')), ['b', 'd', 'e']);
});

test('S4: a range keeps what was selected outside it', () => {
  assert.deepEqual(ids(selectRange(new Set(['e']), ROWS, 'a', 'b')), ['a', 'b', 'e']);
});

test('S4: without an anchor on screen only the clicked row is added', () => {
  assert.deepEqual(ids(selectRange(new Set(['e']), ROWS, null, 'b')), ['b', 'e']);
  assert.deepEqual(ids(selectRange(new Set(), ROWS, 'gone', 'b')), ['b']);
});

test('S2: a range that ends on a row that cannot be selected adds nothing for it', () => {
  assert.deepEqual(ids(selectRange(new Set(), ROWS, null, 'c')), []);
  assert.deepEqual(ids(selectRange(new Set(), ROWS, 'a', 'c')), ['a', 'b']);
});

test('S4: a clicked row that is not on screen changes nothing', () => {
  assert.deepEqual(ids(selectRange(new Set(['a']), ROWS, 'a', 'zzz')), ['a']);
  // Also in a list of one row, where "the row before the first" would be that row.
  assert.deepEqual(ids(selectRange(new Set(), [row('a')], 'a', 'zzz')), []);
});

test('S5: select all takes every selectable row and no other', () => {
  assert.deepEqual(ids(selectAll(ROWS)), ['a', 'b', 'd', 'e']);
  assert.deepEqual(ids(selectAll([])), []);
});

test('S5/S6: the three states count selectable rows only', () => {
  assert.equal(triState(new Set(), ROWS), 'none');
  assert.equal(triState(new Set(['a']), ROWS), 'some');
  assert.equal(triState(new Set(['a', 'b', 'd', 'e']), ROWS), 'all');
  // A selection elsewhere says nothing about these rows.
  assert.equal(triState(new Set(['x']), ROWS), 'none');
});

test('S5: a list with nothing to select is never "all"', () => {
  assert.equal(triState(new Set(), []), 'none');
  assert.equal(triState(new Set(['c']), [row('c', false)]), 'none');
});

test('S5: toggle-all selects everything from the empty and the mixed state', () => {
  assert.deepEqual(ids(toggleAll(new Set(), ROWS)), ['a', 'b', 'd', 'e']);
  assert.deepEqual(ids(toggleAll(new Set(['b']), ROWS)), ['a', 'b', 'd', 'e']);
});

test('S6: toggle-all on a fully selected section clears that section and keeps the rest', () => {
  const section = [row('a'), row('b')];
  assert.deepEqual(ids(toggleAll(new Set(['a', 'b', 'e']), section)), ['e']);
  assert.deepEqual(ids(toggleAll(new Set(['a', 'e']), section)), ['a', 'b', 'e']);
});

test('S9: rows that left the screen leave the selection', () => {
  assert.deepEqual(ids(prune(new Set(['a', 'd', 'gone']), ROWS)), ['a', 'd']);
});

test('S9/S2: a row that became read-only leaves the selection', () => {
  assert.deepEqual(ids(prune(new Set(['a', 'c']), ROWS)), ['a']);
});

test('S9: an unchanged selection comes back as the same set', () => {
  const sel = new Set(['a', 'd']);
  assert.equal(prune(sel, ROWS), sel);
  const empty = new Set<string>();
  assert.equal(prune(empty, []), empty);
});

test('K3: the last ticked row is the anchor while it is on screen', () => {
  assert.equal(anchorOr('b', 'd', ROWS), 'b');
});

test('K3: without an anchor on screen the open row is the anchor', () => {
  assert.equal(anchorOr(null, 'd', ROWS), 'd');
  assert.equal(anchorOr('gone', 'd', ROWS), 'd');
});

test('K3: without an anchor and without an open row on screen there is none', () => {
  assert.equal(anchorOr(null, null, ROWS), null);
  assert.equal(anchorOr('gone', 'also-gone', ROWS), null);
});

test('K6: Shift+Arrow grows the range from the anchor', () => {
  const one = extendTo(new Set(), ROWS, 'a', 'a', 'b');
  assert.deepEqual(ids(one), ['a', 'b']);
  assert.deepEqual(ids(extendTo(one, ROWS, 'a', 'b', 'd')), ['a', 'b', 'd']);
});

test('K6: moving back towards the anchor unticks the rows left behind', () => {
  const grown = new Set(['a', 'b', 'd', 'e']);
  assert.deepEqual(ids(extendTo(grown, ROWS, 'a', 'e', 'd')), ['a', 'b', 'd']);
  assert.deepEqual(ids(extendTo(grown, ROWS, 'a', 'e', 'a')), ['a']);
});

test('K6: crossing the anchor flips the range to the other side', () => {
  const below = new Set(['d', 'e']);
  assert.deepEqual(ids(extendTo(below, ROWS, 'd', 'e', 'b')), ['b', 'd']);
});

test('K6: rows ticked outside the run are kept', () => {
  assert.deepEqual(ids(extendTo(new Set(['a']), ROWS, 'd', 'd', 'e')), ['a', 'd', 'e']);
});

test('K6/K9: a range made with the keys skips rows that cannot be selected', () => {
  assert.deepEqual(ids(extendTo(new Set(), ROWS, 'b', 'b', 'd')), ['b', 'd']);
  // Stopping on a read-only row ticks the rows up to it, not the row itself.
  assert.deepEqual(ids(extendTo(new Set(), ROWS, 'b', 'b', 'c')), ['b']);
});

test('K6: without an anchor the run starts at the row it lands on', () => {
  assert.deepEqual(ids(extendTo(new Set(), ROWS, null, null, 'd')), ['d']);
  assert.deepEqual(ids(extendTo(new Set(), ROWS, 'gone', 'gone', 'd')), ['d']);
});

test('K6: a previous row that is not on screen unticks nothing', () => {
  assert.deepEqual(ids(extendTo(new Set(['e']), ROWS, 'a', 'gone', 'b')), ['a', 'b', 'e']);
  assert.deepEqual(ids(extendTo(new Set(['e']), ROWS, 'a', null, 'b')), ['a', 'b', 'e']);
});

test('K6: a target that is not on screen changes nothing', () => {
  const sel = new Set(['a', 'b']);
  assert.equal(extendTo(sel, ROWS, 'a', 'b', 'zzz'), sel);
  assert.deepEqual(ids(extendTo(new Set(), [row('a')], 'a', 'a', 'zzz')), []);
});
