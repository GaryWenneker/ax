import assert from 'node:assert/strict';
import { test } from 'node:test';
import { filterValues, pickAll, pickedState, pickOne, tableView, type TableQuery } from './dataTableModel.ts';

const rows = [
  { id: 'r1', agent: 'reviewer', state: 'completed', cost: 1.5 },
  { id: 'r2', agent: 'fixer', state: 'failed', cost: null },
  { id: 'r3', agent: 'reviewer', state: 'failed', cost: 0.25 },
  { id: 'r4', agent: 'planner', state: 'running', cost: null },
  { id: 'r5', agent: 'Reviewer-2', state: 'completed', cost: 3 },
];

const query = (patch: Partial<TableQuery> = {}): TableQuery => ({
  sort: 'id', descending: false, search: '', filters: {}, page: 0, pageSize: 50, ...patch,
});

test('sorts by a column, either way, with empty cells last', () => {
  assert.deepEqual(tableView(rows, query({ sort: 'cost' }), ['agent']).rows.map((r) => r.id), ['r3', 'r1', 'r5', 'r2', 'r4']);
  assert.deepEqual(tableView(rows, query({ sort: 'cost', descending: true }), ['agent']).rows.map((r) => r.id), ['r5', 'r1', 'r3', 'r2', 'r4']);
});

test('search matches the searched columns, case-insensitive, and counts what matched', () => {
  const view = tableView(rows, query({ search: 'REVIEW' }), ['agent']);
  assert.deepEqual(view.rows.map((r) => r.id), ['r1', 'r3', 'r5']);
  assert.equal(view.total, 5);
  assert.equal(view.matched, 3);
  // A column that is not searched does not match.
  assert.equal(tableView(rows, query({ search: 'failed' }), ['agent']).matched, 0);
  // Blank search shows everything.
  assert.equal(tableView(rows, query({ search: '   ' }), ['agent']).matched, 5);
});

test('filters keep rows whose column has the chosen value; an empty choice is no filter', () => {
  assert.deepEqual(tableView(rows, query({ filters: { state: 'failed' } }), []).rows.map((r) => r.id), ['r2', 'r3']);
  assert.deepEqual(tableView(rows, query({ filters: { state: 'failed', agent: 'fixer' } }), []).rows.map((r) => r.id), ['r2']);
  assert.equal(tableView(rows, query({ filters: { state: '' } }), []).matched, 5);
  assert.deepEqual(filterValues(rows, 'state'), ['completed', 'failed', 'running']);
  // Empty cells are not a value to choose.
  assert.deepEqual(filterValues(rows, 'cost'), ['0.25', '1.5', '3']);
});

test('pages: the page is clamped, and first and last count from one', () => {
  const first = tableView(rows, query({ pageSize: 2 }), []);
  assert.deepEqual(first.rows.map((r) => r.id), ['r1', 'r2']);
  assert.deepEqual([first.page, first.pages, first.first, first.last], [0, 3, 1, 2]);
  const last = tableView(rows, query({ pageSize: 2, page: 2 }), []);
  assert.deepEqual(last.rows.map((r) => r.id), ['r5']);
  assert.deepEqual([last.first, last.last], [5, 5]);
  // A page past the end (rows went away) shows the last page.
  const past = tableView(rows, query({ pageSize: 2, page: 9 }), []);
  assert.equal(past.page, 2);
  // Nothing matched: one empty page, first and last are 0.
  const none = tableView(rows, query({ search: 'zzz' }), ['agent']);
  assert.deepEqual([none.page, none.pages, none.first, none.last, none.rows.length], [0, 1, 0, 0, 0]);
});

test('selection: one row toggles, the page toggles, and the state is none, some or all of the page', () => {
  let picked = pickOne(new Set<string>(), 'r1');
  assert.deepEqual([...picked], ['r1']);
  assert.equal(pickedState(picked, ['r1', 'r2']), 'some');
  picked = pickAll(picked, ['r1', 'r2']);
  assert.deepEqual([...picked].sort(), ['r1', 'r2']);
  assert.equal(pickedState(picked, ['r1', 'r2']), 'all');
  picked = pickAll(picked, ['r1', 'r2']);
  assert.equal(picked.size, 0);
  assert.equal(pickedState(picked, ['r1', 'r2']), 'none');
  assert.equal(pickedState(new Set(['x']), []), 'none');
  assert.equal(pickOne(new Set(['r1']), 'r1').size, 0);
});
