import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MAX_EXPORT_BYTES, exportProblem, parseImportReport, parseUnassigned, reportLines } from './historyImportModel.ts';

test('an import report is read per project, unknown or wrong fields are ignored', () => {
  const report = parseImportReport({
    dryRun: true, conversations: 5, skipped: 2, extra: 'x',
    projects: { '/b': { conversations: 1, turns: 3, newTurns: 3 }, '/a': { conversations: 1, turns: 2, newTurns: -1 } },
    unassigned: { conversations: 1, turns: 4, newTurns: 4 },
  });
  assert.deepEqual(report?.projects.map((p) => p.project), ['/a', '/b']);
  assert.equal(report?.projects[0]?.counts.newTurns, 0);
  assert.deepEqual(reportLines(report!), [
    '/a would get 0 new turns from 1 conversation',
    '/b would get 3 new turns from 1 conversation',
    'Unassigned: 1 conversation about ax that name no project',
    'Left out: 2 of 5 conversations are about no project',
  ]);
  for (const raw of [null, 'x', [], { projects: {} }]) assert.equal(parseImportReport(raw), null);
});

test('unassigned conversations need a uuid', () => {
  assert.deepEqual(parseUnassigned({ conversations: [{ uuid: 'c1', title: '', createdAtMs: 5, turns: 2 }, { title: 'no id' }, 7] }), [
    { uuid: 'c1', title: 'Untitled chat', createdAtMs: 5, turns: 2 },
  ]);
  assert.deepEqual(parseUnassigned(null), []);
});

test('only a zip or json export of a sendable size is accepted', () => {
  assert.equal(exportProblem('data.zip', 10), null);
  assert.equal(exportProblem('conversations.json', 10), null);
  assert.match(exportProblem('photo.png', 10)!, /export zip/);
  assert.match(exportProblem('data.zip', 0)!, /empty/);
  assert.match(exportProblem('data.zip', MAX_EXPORT_BYTES + 1)!, /ax history import/);
});
