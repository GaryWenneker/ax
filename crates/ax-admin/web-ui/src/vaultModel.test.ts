import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addAsk, indexOffAsk, nameProblem, parseFolders, parseReport, pathProblem, removeAsk, reportSummary, type VaultFolder } from './vaultModel.ts';

const ANSWER = {
  folders: [
    { name: 'wiki', path: '/srv/wiki', index: false, exists: true },
    { name: 'Notes', path: '/Users/ann/notes', index: true, exists: true },
    { name: 'gone', path: '/tmp/gone', index: true, exists: false },
  ],
};
const folder = (name: string): VaultFolder => {
  const found = parseFolders(ANSWER)?.find((f) => f.name === name);
  assert.ok(found, name);
  return found;
};

test('H1: an ax_vault_folders answer is read, by name', () => {
  assert.deepEqual(parseFolders(ANSWER)?.map((f) => f.name), ['gone', 'Notes', 'wiki']);
  assert.deepEqual(folder('Notes'), { name: 'Notes', path: '/Users/ann/notes', index: true, exists: true });
  assert.deepEqual(parseFolders({ folders: [] }), []);
});

test('H1: anything else is refused, and odd rows are read safely', () => {
  for (const raw of [null, undefined, 'text', [], {}, { folders: {} }]) assert.equal(parseFolders(raw), null);
  assert.deepEqual(
    parseFolders({ folders: [{ name: '' }, 'x', { name: 'a', path: 7, index: 'yes', exists: 1 }, { name: 'b', path: '/b' }] }),
    // Truthy is not on: nothing is shown as imported or present by accident.
    [{ name: 'a', path: '', index: false, exists: false }, { name: 'b', path: '/b', index: false, exists: false }],
  );
});

test('H1: an import report is read and summed up', () => {
  const report = parseReport({ report: { added: 3, updated: 1, removed: 0, skipped: 2 } });
  assert.deepEqual(report, { added: 3, updated: 1, removed: 0, skipped: 2 });
  assert.equal(reportSummary(report!), '3 added, 1 updated, 2 skipped (too large or unreadable).');
  assert.equal(reportSummary({ added: 0, updated: 0, removed: 0, skipped: 0 }), 'Nothing changed.');
  assert.equal(reportSummary({ added: 0, updated: 0, removed: 4, skipped: 0 }), '4 removed.');
  for (const raw of [null, {}, { report: 'x' }, { report: { added: '3' } }, { report: { added: 1, updated: 1, removed: -1, skipped: 0 } }]) assert.equal(parseReport(raw), null);
});

test('H1: a name is checked as the server checks it', () => {
  const existing = parseFolders(ANSWER)!;
  for (const good of ['docs', 'Team notes', 'a_b-c', 'x'.repeat(32), '7']) assert.equal(nameProblem(good, existing), null, good);
  assert.equal(nameProblem('', existing), 'Enter a name for the folder.');
  assert.equal(nameProblem('   ', existing), 'Enter a name for the folder.');
  assert.equal(nameProblem('x'.repeat(33), existing), 'Use at most 32 characters.');
  for (const bad of ['a/b', 'a.b', 'café', 'a:b']) assert.equal(nameProblem(bad, existing), 'Use letters, digits, spaces, - and _ only.', bad);
  // The server compares names without regard to case.
  assert.equal(nameProblem('notes', existing), 'A folder with this name already exists.');
  assert.equal(nameProblem('WIKI', existing), 'A folder with this name already exists.');
});

test('H1: a path must be absolute, on either kind of machine', () => {
  for (const good of ['/srv/wiki', '/', 'C:\\Users\\ann\\notes', 'D:/data', '\\\\server\\share\\docs']) assert.equal(pathProblem(good), null, good);
  assert.equal(pathProblem(''), 'Enter the path of the folder on the server machine.');
  assert.equal(pathProblem('  '), 'Enter the path of the folder on the server machine.');
  for (const bad of ['notes', './notes', '../notes', '~/notes', 'C:notes']) assert.equal(pathProblem(bad), 'Enter an absolute path, such as /srv/notes or C:\\notes.', bad);
});

test('H1: every question names the environment and what happens to the memories', () => {
  assert.deepEqual(addAsk('Alpha admin', 'notes', '/srv/notes'), {
    title: 'Import /srv/notes into Alpha admin?',
    message: 'Every text file in that folder on the server machine becomes a memory that agents of Alpha admin can find with recall. Add it without importing if you only want it listed.',
    confirm: 'Add and import',
  });
  assert.deepEqual(indexOffAsk('Alpha admin', folder('Notes')), {
    title: 'Stop importing Notes?',
    message: 'The memories that came from this folder are deleted from Alpha admin. The folder itself is not touched.',
    confirm: 'Stop importing',
  });
  assert.deepEqual(removeAsk('Alpha admin', folder('Notes')), {
    title: 'Remove Notes from Alpha admin?',
    message: 'It leaves the list and the memories that came from it are deleted. The folder on the server machine is not touched.',
    confirm: 'Remove',
  });
  // A folder that was never imported has no memories to lose.
  assert.equal(removeAsk('Alpha admin', folder('wiki')).message, 'It leaves the list. The folder on the server machine is not touched.');
});
