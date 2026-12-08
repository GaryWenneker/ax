import assert from 'node:assert/strict';
import { test } from 'node:test';
import { freeId, idProblem, installNote, restoreArgs, revisionsFrom, searchTemplates, templatesFrom } from './agentTemplatesModel.ts';

const ANSWER = {
  templates: [
    { id: 'code-reviewer', name: 'Code reviewer', description: 'Reviews a diff', instructions: 'Review it.', metadata: { tags: ['review', 'quality'] } },
    { id: 'release-notes', name: 'Release notes', description: 'Writes the notes of a release', instructions: 'Write.', metadata: { tags: ['docs'] } },
  ],
};

// SPEC-08 U7: search over name, description and tags.
test('templates are read and searched by name, description and tags', () => {
  const list = templatesFrom(ANSWER);
  assert.ok(list);
  assert.deepEqual(list.map((t) => t.id), ['code-reviewer', 'release-notes']);
  assert.deepEqual(list[0]!.tags, ['review', 'quality']);
  assert.deepEqual(searchTemplates(list, 'notes').map((t) => t.id), ['release-notes']);
  assert.deepEqual(searchTemplates(list, 'QUALITY').map((t) => t.id), ['code-reviewer'], 'tags, any case');
  assert.deepEqual(searchTemplates(list, 'diff').map((t) => t.id), ['code-reviewer'], 'description');
  assert.equal(searchTemplates(list, '  ').length, 2);
  assert.equal(templatesFrom({ templates: 'x' }), null, 'a malformed read is not an empty list');
  assert.equal(templatesFrom({ templates: [{ name: 'no id' }] }), null);
});

test('a new id is suggested free and checked like a name', () => {
  assert.equal(freeId('code-reviewer', []), 'code-reviewer');
  assert.equal(freeId('code-reviewer', ['code-reviewer', 'code-reviewer-2']), 'code-reviewer-3');
  assert.equal(idProblem('Code Reviewer', []), 'A name of a-z, 0-9 and - is needed');
  assert.equal(idProblem('code-reviewer', ['code-reviewer']), 'code-reviewer is taken');
  assert.equal(idProblem('mine', ['code-reviewer']), null);
});

// SPEC-08 U7: the "no vendor" hint said what is not true when the machine sets a default runtime.
test('the install note names the vendor a template gets', () => {
  assert.equal(installNote('claude'), 'Installed off, with no permissions. Its vendor is claude, the machine default.');
  assert.equal(installNote(null), 'Installed off, with no permissions and no vendor: the machine sets no default runtime.');
});

// SPEC-08 U2, scenario 11: the version history, newest first, and a restore based on the version opened.
test('revisions are read newest first, and a restore names the version it starts from', () => {
  const revisions = revisionsFrom({ revisions: [
    { version: 1, definition: { id: 'a', name: 'a' }, actor: 'gary', createdAt: 10 },
    { version: 3, definition: { id: 'a', name: 'a', model: 'x' }, actor: 'key:1', createdAt: 30 },
    { version: 2, definition: { id: 'a', name: 'a' }, createdAt: 20 },
  ] });
  assert.ok(revisions);
  assert.deepEqual(revisions.map((r) => r.version), [3, 2, 1]);
  assert.equal(revisions[1]!.actor, 'unknown');
  assert.equal(revisionsFrom({ revisions: [{ definition: {} }] }), null, 'a revision without a version is not one');
  assert.equal(revisionsFrom(null), null);
  assert.deepEqual(restoreArgs('a', 1, 3), { action: 'agentRestore', id: 'a', version: 1, basedOn: 3 });
});
