import { test } from 'node:test';
import assert from 'node:assert/strict';
import { badgeInk, fileTypeFor, fileTypeOfNode } from './fileTypes.ts';

test('fileTypeFor reads the extension, case-insensitive, with known file names', () => {
  assert.equal(fileTypeFor('src/graph/GraphView.tsx')?.label, 'TSX');
  assert.equal(fileTypeFor('src/api.ts')?.name, 'TypeScript');
  assert.equal(fileTypeFor('crates/ax-cli/src/main.RS')?.id, 'rs');
  assert.equal(fileTypeFor('docs/specs/SPEC.md')?.id, 'md');
  assert.equal(fileTypeFor('C:\\repo\\tool.py')?.id, 'py');
  assert.equal(fileTypeFor('deploy/Dockerfile')?.id, 'docker');
  assert.equal(fileTypeFor('', 'README.md')?.id, 'md');
});

test('fileTypeFor has no badge for unknown or missing extensions', () => {
  assert.equal(fileTypeFor('bin/run'), null);
  assert.equal(fileTypeFor('.gitignore'), null);
  assert.equal(fileTypeFor('notes.'), null);
  assert.equal(fileTypeFor('img/logo.png'), null);
  assert.equal(fileTypeFor(''), null);
});

test('fileTypeOfNode only badges file and doc nodes', () => {
  assert.equal(fileTypeOfNode({ kind: 'file', file_path: 'a.ts', name: 'a.ts' })?.id, 'ts');
  assert.equal(fileTypeOfNode({ kind: 'doc', file_path: 'README.md', name: 'README' })?.id, 'md');
  assert.equal(fileTypeOfNode({ kind: 'function', file_path: 'a.ts', name: 'run' }), null);
});

test('badgeInk picks dark text on light fills and light text on dark fills', () => {
  assert.equal(badgeInk('#f1e05a'), '#111111');
  assert.equal(badgeInk('#3178c6'), '#ffffff');
  assert.equal(badgeInk('#000080'), '#ffffff');
  assert.equal(badgeInk('nope'), '#ffffff');
});
