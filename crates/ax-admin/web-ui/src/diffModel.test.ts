import assert from 'node:assert/strict';
import { test } from 'node:test';
import { gutter, gutterWidth, languageOfPath, looksLikeDiff, parseDiff, rowsFromLines, type DiffRow } from './diffModel.ts';

const numbers = (rows: DiffRow[]) => rows.map((r) => {
  const g = gutter(r);
  return `${r.kind}:${g.old ?? ''}/${g.new ?? ''}`;
});

test('numbers come from the hunk headers, across several hunks and files', () => {
  const diff = [
    'diff --git a/src/ledger.rs b/src/ledger.rs',
    'index 1111111..2222222 100644',
    '--- a/src/ledger.rs',
    '+++ b/src/ledger.rs',
    '@@ -3,4 +3,5 @@ pub struct Ledger {',
    ' a',
    '-b',
    '+b2',
    '+b3',
    ' c',
    ' d',
    '@@ -40,3 +41,2 @@ fn total(&self) -> Cents {',
    ' x',
    '-y',
    ' z',
    'diff --git a/README.md b/README.md',
    '--- a/README.md',
    '+++ b/README.md',
    '@@ -1 +1 @@',
    '-old',
    '+new',
  ].join('\n');
  const rows = parseDiff(diff);
  assert.deepEqual(numbers(rows), [
    'file:/', 'meta:/', 'meta:/', 'meta:/',
    'hunk:/', 'ctx:3/3', 'del:4/', 'add:/4', 'add:/5', 'ctx:5/6', 'ctx:6/7',
    'hunk:/', 'ctx:40/41', 'del:41/', 'ctx:42/42',
    'file:/', 'meta:/', 'meta:/',
    'hunk:/', 'del:1/', 'add:/1',
  ]);
  const hunks = rows.filter((r) => r.kind === 'hunk');
  assert.deepEqual(hunks.map((h) => h.kind === 'hunk' && [h.oldStart, h.newStart, h.context]), [
    [3, 3, 'pub struct Ledger {'], [40, 41, 'fn total(&self) -> Cents {'], [1, 1, ''],
  ]);
  const files = rows.filter((r) => r.kind === 'file');
  assert.deepEqual(files.map((f) => f.kind === 'file' && f.path), ['src/ledger.rs', 'README.md']);
  // The line text keeps its own leading spaces, without the +/-/space marker.
  assert.equal(rows[5]!.text, 'a');
  assert.equal(gutterWidth(rows), 2);
});

test('"No newline at end of file" has no number and does not shift the next lines', () => {
  const rows = parseDiff([
    '--- a/x.txt', '+++ b/x.txt',
    '@@ -1,2 +1,2 @@',
    ' one',
    '-two',
    '\\ No newline at end of file',
    '+two',
    '\\ No newline at end of file',
  ].join('\n'));
  assert.deepEqual(numbers(rows), ['meta:/', 'file:/', 'hunk:/', 'ctx:1/1', 'del:2/', 'nonl:/', 'add:/2', 'nonl:/']);
});

test('a rename names both paths, also with no hunk at all', () => {
  const rows = parseDiff([
    'diff --git a/src/old name.rs b/src/new name.rs',
    'similarity index 90%',
    'rename from src/old name.rs',
    'rename to src/new name.rs',
    '--- a/src/old name.rs',
    '+++ b/src/new name.rs',
    '@@ -10,2 +10,2 @@',
    '-let a = 1;',
    '+let a = 2;',
    ' end',
    'diff --git a/a.txt b/b.txt',
    'similarity index 100%',
    'rename from a.txt',
    'rename to b.txt',
  ].join('\n'));
  const files = rows.filter((r): r is Extract<DiffRow, { kind: 'file' }> => r.kind === 'file');
  assert.deepEqual(files.map((f) => [f.from, f.path]), [['src/old name.rs', 'src/new name.rs'], ['a.txt', 'b.txt']]);
  assert.deepEqual(numbers(rows).filter((n) => !n.startsWith('meta') && !n.startsWith('file')), ['hunk:/', 'del:10/', 'add:/10', 'ctx:11/11']);
});

test('a hunk ends after its counts: text after it is no diff line', () => {
  const rows = parseDiff(['@@ -1,1 +1,1 @@', '-a', '+b', '-- ', 'signature'].join('\n'));
  assert.deepEqual(numbers(rows), ['hunk:/', 'del:1/', 'add:/1', 'meta:/', 'meta:/']);
  // An empty context line (trailing space stripped) still counts.
  assert.deepEqual(numbers(parseDiff(['@@ -5,3 +5,3 @@', ' a', '', ' c'].join('\n'))), ['hunk:/', 'ctx:5/5', 'ctx:6/6', 'ctx:7/7']);
  assert.equal(gutterWidth(parseDiff('@@ -998,3 +1000,3 @@\n a\n b\n c')), 4);
});

test('a computed line diff is numbered from line 1', () => {
  assert.deepEqual(numbers(rowsFromLines([{ kind: 'same', text: 'a' }, { kind: 'del', text: 'b' }, { kind: 'add', text: 'c' }, { kind: 'same', text: 'd' }])),
    ['ctx:1/1', 'del:2/', 'add:/2', 'ctx:3/3']);
});

test('a diff is recognised, other text is not', () => {
  assert.equal(looksLikeDiff('--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b'), true);
  assert.equal(looksLikeDiff('@@ -1,2 +1,2 @@\n a'), true);
  assert.equal(looksLikeDiff('- a list\n+ not a diff'), false);
  assert.equal(languageOfPath('crates/ax-mcp/src/lib.rs'), 'rust');
  assert.equal(languageOfPath('web/App.TSX'), 'typescript');
  assert.equal(languageOfPath('LICENSE'), '');
});
