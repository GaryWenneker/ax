import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildChangedTree, CHANGED_CAP, changedListRows, folderListing, lineSum, listingMatches, OTHERS_CAP, splitChatMemories, treeRows, type TreeView } from './chatMemoryModel.ts';

const change = (id: string, path: string) => ({ id, kind: 'file_change', title: `changed ${path}`, files: [path] });

test('file changes become files, other memories keep a clean title', () => {
  const { files, others } = splitChatMemories([
    change('m1', 'web/src/pages/history.tsx'),
    change('m2', 'web/src/pages/history.tsx'),
    { id: 'm3', kind: 'turn', title: '<project_claude_message session="s9" thread_id="cm', files: ['a.ts'] },
    { id: 'm4', kind: 'decision', title: 'Keep one batch PR', files: [] },
  ]);
  assert.deepEqual(files, [{ path: 'web/src/pages/history.tsx', memoryId: 'm1' }]);
  assert.deepEqual(others, [
    { id: 'm3', kind: 'turn', title: 'Message from the project coordinator', session: 's9' },
    { id: 'm4', kind: 'decision', title: 'Keep one batch PR', session: null },
  ]);
});

const VIEW: TreeView = { closed: new Set(), othersOpen: new Set(), full: new Set(), listing: null, canList: true };
const files = ['crates/admin/web/src/pages/a.tsx', 'crates/admin/web/src/pages/b.tsx', 'crates/admin/web/src/locale.ts', 'site/docs/guide.md'].map((p, i) => ({ path: p, memoryId: `m${i}` }));

test('folders that only hold one folder are merged, and counts add up', () => {
  const tree = buildChangedTree(files);
  assert.equal(tree.changed, 4);
  assert.deepEqual(tree.folders.map((f) => [f.label, f.changed]), [['crates/admin/web/src', 3], ['site/docs', 1]]);
  const rows = treeRows(tree, VIEW).map((r) => `${r.depth}:${r.kind}:${r.kind === 'folder' ? r.folder.label : r.kind === 'file' ? r.name : ''}`);
  assert.deepEqual(rows, [
    '0:folder:crates/admin/web/src', '1:folder:pages', '2:file:a.tsx', '2:file:b.tsx', '2:others:', '1:file:locale.ts', '1:others:',
    '0:folder:site/docs', '1:file:guide.md', '1:others:',
  ]);
});

test('a closed folder hides what it holds', () => {
  const tree = buildChangedTree(files);
  const rows = treeRows(tree, { ...VIEW, closed: new Set(['crates/admin/web/src']) });
  assert.deepEqual(rows.filter((r) => r.depth === 0).map((r) => r.kind), ['folder', 'folder']);
  assert.equal(rows.length, 4);
});

test('the other files of a folder are shown greyed once the listing is known, capped with Show more', () => {
  const tree = buildChangedTree(files);
  const extra = Array.from({ length: OTHERS_CAP + 3 }, (_, i) => `crates/admin/web/src/pages/z${String(i).padStart(2, '0')}.tsx`);
  const listing = folderListing([...files.map((f) => f.path), ...extra]);
  assert.equal(listingMatches(files, listing), true);
  const closedSwitch = treeRows(tree, { ...VIEW, listing }).find((r) => r.kind === 'others' && r.folder === 'crates/admin/web/src/pages');
  assert.deepEqual(closedSwitch && closedSwitch.kind === 'others' ? [closedSwitch.count, closedSwitch.open] : null, [OTHERS_CAP + 3, false]);
  const rows = treeRows(tree, { ...VIEW, listing, othersOpen: new Set(['crates/admin/web/src/pages']) });
  assert.equal(rows.filter((r) => r.kind === 'other').length, OTHERS_CAP);
  assert.deepEqual(rows.filter((r) => r.kind === 'more').map((r) => r.kind === 'more' && [r.what, r.hidden]), [['others', 3]]);
  // A folder with no other files has no switch.
  assert.equal(rows.some((r) => r.kind === 'others' && r.folder === 'site/docs'), false);
});

test('without a listing the switch is left out, and a listing of another project does not match', () => {
  const tree = buildChangedTree(files);
  assert.equal(treeRows(tree, { ...VIEW, canList: false }).some((r) => r.kind === 'others'), false);
  assert.equal(listingMatches(files, folderListing(['other/x.ts'])), false);
});

test('a folder with many changed files shows the first ones and Show more', () => {
  const many = Array.from({ length: CHANGED_CAP + 5 }, (_, i) => ({ path: `a/f${i}.ts`, memoryId: `m${i}` }));
  const rows = treeRows(buildChangedTree(many), { ...VIEW, canList: false });
  assert.equal(rows.filter((r) => r.kind === 'file').length, CHANGED_CAP);
  assert.deepEqual(rows.at(-1)?.kind === 'more' ? rows.at(-1) : null, { kind: 'more', key: 'm:a:c', depth: 1, folder: 'a', what: 'changed', hidden: 5 });
});

test('folders sum the line counts of their files; uncounted files give none', () => {
  const tree = buildChangedTree([
    { path: 'src/a.ts', memoryId: 'm', status: 'M', added: 3, removed: 1 },
    { path: 'src/deep/b.ts', memoryId: 'm', status: 'A', added: 10, removed: 0 },
    { path: 'docs/c.md', memoryId: 'm' },
  ]);
  const src = tree.folders.find((f) => f.path === 'src')!;
  assert.deepEqual(src.lines, { added: 13, removed: 1 });
  assert.equal(tree.folders.find((f) => f.path === 'docs')!.lines, null);
  assert.deepEqual(lineSum([{ path: 'x', memoryId: 'm' }]), null);
});

test('the list view: full paths, sorted by path or by changes, others greyed after', () => {
  const files = [
    { path: 'src/z.ts', memoryId: 'm', added: 1, removed: 0 },
    { path: 'src/a.ts', memoryId: 'm', added: 40, removed: 2 },
  ];
  const listing = folderListing(['src/a.ts', 'src/z.ts', 'src/m.ts']);
  assert.deepEqual(changedListRows(files, listing, false, 'path').map((r) => r.path), ['src/a.ts', 'src/z.ts']);
  const withOthers = changedListRows(files, listing, true, 'path');
  assert.deepEqual(withOthers.map((r) => `${r.kind}:${r.path}`), ['file:src/a.ts', 'other:src/m.ts', 'file:src/z.ts']);
  const byChanges = changedListRows(files, listing, true, 'changes');
  assert.deepEqual(byChanges.map((r) => `${r.kind}:${r.path}`), ['file:src/a.ts', 'file:src/z.ts', 'other:src/m.ts']);
  assert.deepEqual(changedListRows(files, null, true, 'path').map((r) => r.kind), ['file', 'file'], 'no listing, no others');
});
