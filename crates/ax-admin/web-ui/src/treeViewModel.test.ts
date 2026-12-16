import assert from 'node:assert/strict';
import { test } from 'node:test';
import { flattenJson, sortRows, treeViewMode, treeViewName } from './treeViewModel.ts';

test('the Tree | List choice is kept per view and reads back safely', () => {
  assert.equal(treeViewName('files'), 'tree-view:files');
  assert.notEqual(treeViewName('files'), treeViewName('history-chat'));
  assert.equal(treeViewMode('list'), 'list');
  assert.equal(treeViewMode('tree'), 'tree');
  assert.equal(treeViewMode(null), 'tree');
  assert.equal(treeViewMode('LIST?'), 'tree');
});

test('rows sort by path in natural order, or by a number with ties by path', () => {
  const rows = [{ path: 'src/b10.ts', n: 1 }, { path: 'src/B2.ts', n: 5 }, { path: 'a.ts', n: 5 }];
  assert.deepEqual(sortRows(rows, 'path').map((r) => r.path), ['a.ts', 'src/B2.ts', 'src/b10.ts']);
  assert.deepEqual(sortRows(rows, 'changes', (r) => r.n).map((r) => r.path), ['a.ts', 'src/B2.ts', 'src/b10.ts']);
  assert.deepEqual(sortRows(rows, 'changes', (r) => -r.n).map((r) => r.path), ['src/b10.ts', 'a.ts', 'src/B2.ts']);
  assert.equal(rows[0]!.path, 'src/b10.ts', 'the input is not changed');
});

test('JSON flattens to one row per value with its full path', () => {
  const { rows, more } = flattenJson({ id: 1, files: [{ path: 'a.rs' }, {}], 'odd key': null, empty: [] });
  assert.deepEqual(rows, [
    { path: 'id', value: 1 },
    { path: 'files[0].path', value: 'a.rs' },
    { path: 'files[1]', value: {} },
    { path: '["odd key"]', value: null },
    { path: 'empty', value: [] },
  ]);
  assert.equal(more, 0);
  assert.deepEqual(flattenJson('just text').rows, [{ path: '(value)', value: 'just text' }]);
  const capped = flattenJson({ a: 1, b: 2, c: 3 }, 2);
  assert.equal(capped.rows.length, 2);
  assert.equal(capped.more, 1);
});
