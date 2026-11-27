import assert from 'node:assert/strict';
import { test } from 'node:test';
import { diffCounts, lineDiff, revisionsFrom, specState, specsFrom, toMs } from './specModel.ts';

test('specs are read field by field, newest first, and get a state', () => {
  const specs = specsFrom({
    specs: [
      { id: 'old', title: 'Old', approvedVersion: 2, latestVersion: 2, updatedAt: 10, plans: [{ id: 'p1', latestVersion: 3 }, { title: 'no id' }] },
      { id: 'new', latestVersion: 3, approvedVersion: 1, updatedAt: 20 },
      { id: 'fresh', latestVersion: 1, approvedVersion: null, updatedAt: 5 },
      { title: 'no id' },
    ],
  });
  assert.ok(specs);
  assert.deepEqual(specs.map((s) => s.id), ['new', 'old', 'fresh']);
  assert.deepEqual(specs.map(specState), ['changed', 'approved', 'draft']);
  assert.equal(specs[1]?.plans.length, 1);
  assert.equal(specs[1]?.plans[0]?.title, 'p1');
  assert.equal(specs[0]?.title, 'new');
  assert.equal(specsFrom({}), null);
});

test('revisions are sorted oldest first and broken rows are dropped', () => {
  const revs = revisionsFrom({ revisions: [{ version: 2, body: 'b' }, { version: 1, body: 'a', basedOn: null }, { body: 'x' }] });
  assert.deepEqual(revs.map((r) => r.version), [1, 2]);
  assert.deepEqual(revisionsFrom(null), []);
});

test('timestamps in seconds become milliseconds', () => {
  assert.equal(toMs(1_700_000_000), 1_700_000_000_000);
  assert.equal(toMs(1_700_000_000_000), 1_700_000_000_000);
});

test('the line diff keeps common lines and marks the changes', () => {
  const diff = lineDiff('a\nb\nc', 'a\nc\nd');
  assert.deepEqual(diff, [
    { kind: 'same', text: 'a' },
    { kind: 'del', text: 'b' },
    { kind: 'same', text: 'c' },
    { kind: 'add', text: 'd' },
  ]);
  assert.deepEqual(diffCounts(diff), { added: 1, removed: 1 });
  assert.deepEqual(diffCounts(lineDiff('same', 'same')), { added: 0, removed: 0 });
});
