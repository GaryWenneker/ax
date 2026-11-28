import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ancestors, buildTree, fileIcon, fileSymbolsFrom, filesFrom, filterFiles, languageCounts, languageSlot, visibleRows } from './filesModel.ts';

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
