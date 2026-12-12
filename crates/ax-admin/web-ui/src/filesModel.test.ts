import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ancestors, buildTree, fileIcon, fileSymbolsFrom, filesFrom, filterFiles, languageCounts, languageSlot, listRows, rowWindow, visibleRows } from './filesModel.ts';

const FILES = {
  files: [
    { path: 'crates/core/src/lib.rs', language: 'rust', size: 100, nodeCount: 5, indexedAt: 1_795_000_000_000, contentHash: 'h1' },
    { path: 'crates/core/src/db.rs', language: 'rust', size: 50, nodeCount: 2, errors: [{ message: 'bad token', line: 3, severity: 'warning' }, { nope: 1 }] },
    { path: 'web\\src\\App.tsx', language: 'tsx', size: 10, node_count: 1, indexed_at: 1_795_000_000 },
    { path: 'added.rs', language: 'rust' },
    { path: 'added.rs', language: 'rust' },
    { language: 'rust' },
    'README.md',
  ],
};

test('ax_files rows are read, normalised, de-duplicated and sorted', () => {
  const files = filesFrom(FILES);
  assert.ok(files);
  assert.deepEqual(files.map((f) => f.path), ['added.rs', 'crates/core/src/db.rs', 'crates/core/src/lib.rs', 'README.md', 'web/src/App.tsx']);
  const app = files.find((f) => f.name === 'App.tsx');
  assert.equal(app?.dir, 'web/src');
  assert.equal(app?.nodeCount, 1);
  assert.equal(app?.indexedAt, 1_795_000_000_000);
  assert.equal(files.find((f) => f.name === 'db.rs')?.issues.length, 1);
  assert.equal(files.find((f) => f.name === 'README.md')?.language, 'unknown');
  assert.equal(filesFrom({}), null);
  assert.deepEqual(filesFrom([]), []);
});

test('the tree joins single-folder chains, puts folders first and counts', () => {
  const files = filesFrom(FILES) ?? [];
  const root = buildTree(files);
  assert.deepEqual(root.children.map((c) => c.name), ['crates/core/src', 'web/src', 'added.rs', 'README.md']);
  const core = root.children[0];
  assert.equal(core?.path, 'crates/core/src');
  assert.equal(core?.fileCount, 2);
  assert.equal(core?.nodeCount, 7);
  assert.equal(core?.issueCount, 1);
  assert.equal(root.fileCount, 5);

  const closed = visibleRows(root, new Set());
  assert.equal(closed.length, 4);
  const opened = visibleRows(root, new Set(['crates/core/src']));
  assert.deepEqual(opened.map((r) => `${r.depth}:${r.node.name}`).slice(0, 3), ['0:crates/core/src', '1:db.rs', '1:lib.rs']);
  assert.equal(visibleRows(root, new Set(), true).length, 7);
});

test('filters, ancestors, languages, icons and colour slots', () => {
  const files = filesFrom(FILES) ?? [];
  assert.deepEqual(filterFiles(files, 'CORE lib').map((f) => f.name), ['lib.rs']);
  assert.deepEqual(filterFiles(files, '', 'tsx').map((f) => f.name), ['App.tsx']);
  assert.deepEqual(ancestors('a/b/c.rs'), ['a', 'a/b']);
  assert.deepEqual(languageCounts(files)[0], { language: 'rust', files: 3 });
  assert.equal(fileIcon({ name: 'README.md', language: 'unknown' }), 'markdown');
  assert.equal(fileIcon({ name: 'lib.rs', language: 'rust' }), 'file-code');
  assert.equal(fileIcon({ name: 'LICENSE', language: 'unknown' }), 'file');
  assert.equal(languageSlot('unknown'), -1);
  assert.equal(languageSlot('rust'), 0);
  const slot = languageSlot('zig');
  assert.ok(slot >= 0 && slot < 10);
  assert.equal(languageSlot('zig'), slot);
});

test('ax_api symbols are kept for the chosen file only, by line', () => {
  const symbols = fileSymbolsFrom({
    symbols: [
      { name: 'b', qualifiedName: 'core::b', kind: 'function', filePath: 'crates/core/src/lib.rs', startLine: 20 },
      { name: 'a', qualified_name: 'core::a', kind: 'struct', file_path: 'crates/core/src/lib.rs', start_line: 4 },
      { name: 'other', filePath: 'crates/core/src/db.rs', startLine: 1 },
      { kind: 'function' },
    ],
  }, 'crates/core/src/lib.rs');
  assert.deepEqual(symbols?.map((s) => s.name), ['a', 'b']);
  assert.equal(symbols?.[0]?.qualifiedName, 'core::a');
  assert.equal(fileSymbolsFrom({ text: 'x' }, 'a'), null);
});

test('the compact table gives the same files as the plain list', () => {
  const table = {
    columns: ['dir', 'name', 'language', 'size', 'nodeCount', 'modifiedAt', 'indexedAt', 'contentHash'],
    dirs: ['crates/core/src', 'web\\src', ''],
    languages: ['rust', 'tsx'],
    rows: [
      [0, 'lib.rs', 0, 100, 5, 1_795_000_000_000, 1_795_000_000_000, 'h1'],
      [0, 'db.rs', 0, 50, 2, 0, 0, ''],
      [1, 'App.tsx', 1, 10, 1, 0, 1_795_000_000, ''],
      [2, 'added.rs', 0, 0, 0, 0, 0, ''],
      [2, 'added.rs', 0, 0, 0, 0, 0, ''],
      [9, 'lost.rs', 0, 0, 0, 0, 0, ''],
      'nope',
    ],
    errors: { 1: [{ message: 'bad token', line: 3, severity: 'warning' }, { nope: 1 }] },
  };
  const files = filesFrom(table);
  assert.ok(files);
  assert.deepEqual(files.map((f) => f.path), ['added.rs', 'crates/core/src/db.rs', 'crates/core/src/lib.rs', 'web/src/App.tsx']);
  const lib = files.find((f) => f.name === 'lib.rs');
  assert.deepEqual([lib?.dir, lib?.language, lib?.size, lib?.nodeCount, lib?.contentHash], ['crates/core/src', 'rust', 100, 5, 'h1']);
  assert.equal(files.find((f) => f.name === 'App.tsx')?.indexedAt, 1_795_000_000_000);
  assert.equal(files.find((f) => f.name === 'App.tsx')?.modifiedAt, null);
  assert.deepEqual(files.find((f) => f.name === 'db.rs')?.issues, [{ message: 'bad token', line: 3, column: null, severity: 'warning', code: '' }]);
  assert.deepEqual(filesFrom({ dirs: [], languages: [], rows: [] }), []);
  const plain = filesFrom(FILES) ?? [];
  assert.equal(buildTree(files).children[0]?.nodeCount, buildTree(plain).children[0]?.nodeCount);
});

test('a long list shows only the rows on screen', () => {
  assert.deepEqual(rowWindow(50, 30, 900, 300), { start: 0, end: 50, before: 0, after: 0 });
  assert.deepEqual(rowWindow(10_000, 30, 0, 300, 5), { start: 0, end: 15, before: 0, after: 9_985 * 30 });
  assert.deepEqual(rowWindow(10_000, 30, 3_000, 300, 5), { start: 95, end: 115, before: 95 * 30, after: 9_885 * 30 });
  const last = rowWindow(10_000, 30, 10_000 * 30, 300, 5);
  assert.deepEqual([last.start, last.end, last.after], [9_995, 10_000, 0]);
  assert.deepEqual(rowWindow(10_000, 0, 0, 300), { start: 0, end: 10_000, before: 0, after: 0 });
});

test('the list view: every file once at depth 0, sorted by path or by a number', () => {
  const root = buildTree(filesFrom(FILES) ?? []);
  const byPath = listRows(root);
  assert.equal(byPath.length, root.fileCount);
  assert.ok(byPath.every((r) => r.depth === 0 && r.node.kind === 'file'));
  const paths = byPath.map((r) => r.node.path);
  assert.deepEqual(paths, [...paths].sort((a, b) => a.localeCompare(b, 'en', { numeric: true, sensitivity: 'base' })));
  const bySymbols = listRows(root, 'symbols').map((r) => r.node.nodeCount);
  assert.deepEqual(bySymbols, [...bySymbols].sort((a, b) => b - a));
  const byProblems = listRows(root, 'problems');
  assert.ok(byProblems[0]!.node.issueCount >= 1);
});
