import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fileAsk, filesIntro, filesMatching, treeFiles } from './fileAnswers.ts';
import type { PeriodFile } from './historyFiles.ts';

test('file and code questions in Dutch and English', () => {
  assert.deepEqual(fileAsk('welke bestanden heb ik gisteren gewijzigd?'), { kind: 'files', path: null });
  assert.deepEqual(fileAsk('which files changed today'), { kind: 'files', path: null });
  assert.deepEqual(fileAsk('laat de bestanden als boom zien'), { kind: 'files', path: null });
  assert.deepEqual(fileAsk('show the files as a list'), { kind: 'files', path: null });
  assert.deepEqual(fileAsk('wat is er aan src/ledger.rs veranderd?'), { kind: 'files', path: 'src/ledger.rs' });
  assert.deepEqual(fileAsk('what changed in ledger.rs'), { kind: 'files', path: 'ledger.rs' });
  assert.deepEqual(fileAsk('wijzigingen in history.tsx'), { kind: 'files', path: 'history.tsx' });
  assert.deepEqual(fileAsk('laat de code van record_payment zien'), { kind: 'code', symbol: 'record_payment' });
  assert.deepEqual(fileAsk('show me the source of Ledger::record()'), { kind: 'code', symbol: 'Ledger::record' });
  assert.equal(fileAsk('wat deed je gisteren'), null);
  assert.equal(fileAsk('zet het in een tabel'), null);
  assert.equal(fileAsk('laat de code van gisteren zien')?.kind ?? null, null);
});

const files: PeriodFile[] = [
  { path: 'src/ledger.rs', oldPath: null, status: 'M', added: 4, removed: 1, binary: false, commits: [{ hash: 'a1', atMs: 2, subject: 's', folder: null }] },
  { path: 'assets/logo.png', oldPath: null, status: 'A', added: 0, removed: 0, binary: true, commits: [{ hash: 'a1', atMs: 2, subject: 's', folder: null }] },
  // A file whose status and counts the source did not give.
  { path: 'docs/notes.md', oldPath: null, status: null, added: 0, removed: 0, binary: false, commits: [{ hash: 'b2', atMs: 1, subject: 't', folder: null }] },
];

test('files for the tree, filtered by a name; missing data is left out, not made up', () => {
  assert.deepEqual(filesMatching(files, 'LEDGER.rs').map((f) => f.path), ['src/ledger.rs']);
  assert.equal(filesMatching(files, null).length, 3);
  const tree = treeFiles(files);
  assert.deepEqual(tree[0], { path: 'src/ledger.rs', memoryId: 'src/ledger.rs', status: 'M', added: 4, removed: 1 });
  assert.equal('added' in tree[1]!, false, 'a binary file has no line counts');
  assert.equal(tree[2]!.status, null);
  assert.equal(filesIntro(files, null, 'Gisteren', 'nl'), 'Gisteren: 3 bestanden aangepast in 2 commits. Kies een bestand voor de diff.');
  assert.equal(filesIntro([], 'x.rs', 'Yesterday', 'en'), 'Yesterday no commit changed x.rs.');
  assert.equal(filesIntro([], null, 'Vandaag', 'nl'), 'Vandaag is er in de commits geen bestand aangepast.');
});
