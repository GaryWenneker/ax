import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  MAX_UPLOAD_BYTES, createProblem, decisionsFor, defaultChoice, fromBase64, importAsk, importSummary, namesFrom, parseCreated, parsePackStatus, parsePreview, parseRestore,
  restoreAsk, restoreSummary, statusFacts, toBase64, uploadProblem,
} from './packModel.ts';

test('J1: a pack status is read into facts', () => {
  const status = parsePackStatus({ packPath: '.ax/shared', hasManifest: true, rulesInPack: 3, skillsInPack: 1, exportedAt: 1795900000000, localSharedRules: 4, localSharedSkills: 1, requireReview: true });
  assert.deepEqual(status, { packPath: '.ax/shared', hasManifest: true, rulesInPack: 3, skillsInPack: 1, exportedAt: 1795900000000, sharedRules: 4, sharedSkills: 1, requireReview: true });
  assert.deepEqual(statusFacts(status!), [
    ['Pack folder', '.ax/shared in the project'],
    ['In the pack', '3 rules, 1 skill'],
    ['Shared in the project', '4 rules, 1 skill'],
    ['Imported items', 'wait for review when they differ from active ones'],
  ]);
  const empty = parsePackStatus({ packPath: '.ax/shared', hasManifest: false, rulesInPack: 0, skillsInPack: 0, localSharedRules: 0, localSharedSkills: 2, requireReview: false });
  assert.equal(statusFacts(empty!)[1]?.[1], 'nothing exported yet');
  assert.equal(statusFacts(empty!)[3]?.[1], 'become active at once');
  for (const raw of [null, {}, 'x', { packPath: 7 }]) assert.equal(parsePackStatus(raw), null);
});

test('J1: an import is summed up, and the questions say what force does', () => {
  assert.equal(importSummary({ rulesAdded: 1, skillsAdded: 1, rulesUpdated: 0, skillsUpdated: 2, rulesPending: 3, skillsPending: 0, skipped: 4, conflicts: 3 }), '2 added, 2 updated, 3 waiting for review, 4 unchanged.');
  assert.equal(importSummary({}), 'Nothing to import.');
  assert.equal(importSummary(null), null);
  assert.deepEqual(importAsk('Alpha admin', false), { title: 'Import the policy pack into Alpha admin?', message: 'Rules and skills from the pack folder are added. Items that differ from active ones wait for review.', confirm: 'Import' });
  assert.equal(importAsk('Alpha admin', true).message, 'Rules and skills from the pack folder are added, and items that differ from active ones are overwritten without review.');
  assert.equal(importAsk('Alpha admin', true).confirm, 'Import and overwrite');
});

test('J2: a package needs a name and something in it', () => {
  assert.equal(createProblem('Team pack', ['a'], []), null);
  assert.equal(createProblem('Team pack', [], ['s']), null);
  assert.equal(createProblem('  ', ['a'], []), 'Enter a name for the package.');
  assert.equal(createProblem('Team pack', [], []), 'Name at least one rule or skill.');
  assert.deepEqual(namesFrom(' a\n\nb , c\n a '), ['a', 'b', 'c']);
  assert.deepEqual(namesFrom(''), []);
});

test('J2: a created package is read, and base64 survives the round trip', () => {
  const bytes = new Uint8Array([80, 75, 3, 4, 0, 255, 128]);
  const encoded = toBase64(bytes);
  assert.equal(encoded, 'UEsDBAD/gA==');
  assert.deepEqual([...fromBase64(encoded)], [...bytes]);
  assert.deepEqual(parseCreated({ filename: 'team-pack.zip', bytes: 7, zip_base64: encoded }), { filename: 'team-pack.zip', base64: encoded });
  for (const raw of [null, {}, { filename: 'x.zip' }, { zip_base64: encoded }, { filename: '../x.zip', zip_base64: encoded }]) assert.equal(parseCreated(raw), null);
});

test('J2: an upload is checked against what one call can carry', () => {
  assert.equal(uploadProblem(1), null);
  assert.equal(uploadProblem(MAX_UPLOAD_BYTES), null);
  assert.equal(uploadProblem(0), 'This file is empty.');
  assert.match(uploadProblem(MAX_UPLOAD_BYTES + 1) ?? '', /too large to send through ax-admin/);
});

const PREVIEW = { name: 'Team pack', items: [
  { kind: 'rule', id: 'a', status: 'new', compare: 'new', newer: 'none' },
  { kind: 'rule', id: 'b', status: 'conflict', compare: 'identical', newer: 'equal' },
  { kind: 'skill', id: 'c', status: 'conflict', compare: 'different', newer: 'local', summary: '3 lines differ' },
  { kind: 'other', id: 'x' }, 'x',
] };

test('J2: a preview is read, with a careful default per item', () => {
  const preview = parsePreview(PREVIEW);
  assert.equal(preview?.name, 'Team pack');
  assert.deepEqual(preview?.items.map((i) => `${i.kind}:${i.id}`), ['rule:a', 'rule:b', 'skill:c']);
  assert.equal(preview?.items[2]?.summary, '3 lines differ');
  // New items come in; what is the same, or differs, is left alone until the admin says otherwise.
  assert.deepEqual(preview?.items.map(defaultChoice), ['overwrite', 'skip', 'skip']);
  for (const raw of [null, {}, { items: 'x' }]) assert.equal(parsePreview(raw), null);
});

test('J2: the decisions name every item, and the questions count what is overwritten', () => {
  const items = parsePreview(PREVIEW)!.items;
  const choices = { 'rule:a': 'overwrite', 'skill:c': 'overwrite' } as const;
  assert.deepEqual(decisionsFor(items, choices), { 'rule:a': 'overwrite', 'rule:b': 'skip', 'skill:c': 'overwrite' });
  assert.deepEqual(restoreAsk('Alpha admin', items, choices), {
    title: 'Restore 2 items into Alpha admin?',
    message: '1 is new. 1 replaces what the project has now: c.',
    confirm: 'Restore',
  });
  assert.equal(restoreAsk('Alpha admin', items, { 'rule:a': 'overwrite' })?.message, '1 is new. Nothing the project has is replaced.');
  assert.equal(restoreAsk('Alpha admin', items, {}), null);
});

test('J2: a restore is read and summed up', () => {
  assert.equal(restoreSummary(parseRestore({ written: ['rule:a'], skipped: ['rule:b', 'skill:c'], errors: [] })!), '1 restored, 2 left as they were.');
  const failed = parseRestore({ written: [], skipped: [], errors: ['rule:a: cannot write'] });
  assert.equal(restoreSummary(failed!), 'Nothing restored. 1 error: rule:a: cannot write');
  for (const raw of [null, {}, { written: 'x' }]) assert.equal(parseRestore(raw), null);
});
