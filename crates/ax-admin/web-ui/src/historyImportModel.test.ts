import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MAX_EXPORT_BYTES, exportProblem, jobFraction, jobLine, parseImportReport, parseJob, parsePreviewPage, parseSources, parseUnassigned, previewPlace, reportLines, vendorDetail, vendorHeadline } from './historyImportModel.ts';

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

test('agent sources are read per vendor; a card says new chats and already indexed turns', () => {
  const report = parseSources({
    dryRun: true, complete: true, newTurns: 30, alreadyIndexed: 837,
    vendors: [
      { vendor: 'claude', label: 'Claude Code', detected: true, path: '/h/.claude/projects', sessionsFound: 138, newSessions: 0, updatedSessions: 0, newTurns: 0, alreadyIndexed: 837, lastImportMs: 5 },
      { vendor: 'vscode-copilot', label: 'VS Code Copilot Chat', detected: true, path: '/p', sessionsFound: 25, newSessions: 12, updatedSessions: 1, newTurns: 29, alreadyIndexed: 0, unassignedSessions: 1 },
      { vendor: 'gemini', label: 'Gemini CLI', detected: false, path: '/h/.gemini/tmp', sessionsFound: 'x' },
      { label: 'no vendor' },
    ],
  });
  assert.equal(report?.vendors.length, 3);
  const [claude, vsc, gemini] = report!.vendors;
  assert.equal(vendorHeadline(claude!), '0 new chats / 837 turns already indexed');
  assert.equal(claude!.lastImportMs, 5);
  assert.equal(vendorHeadline(vsc!), '13 new chats / 0 turns already indexed');
  assert.equal(vendorDetail(vsc!), '25 chats found · 29 new turns · 1 chat name no project');
  assert.equal(vendorHeadline(gemini!), 'Not on this machine');
  assert.equal(gemini!.sessionsFound, 0);
  assert.equal(parseSources({ conversations: 3 }), null);
});

test('an import job is followed until done, with its report and progress', () => {
  const running = parseJob({ jobId: 'cij_1', status: 'running', progress: { vendor: 'cursor-ide', sessionsTotal: 200, sessionsDone: 50, newTurns: 12 } });
  assert.equal(running?.status, 'running');
  assert.equal(jobFraction(running), 0.25);
  assert.equal(jobLine(running!, false), '50 of 200 chats read (cursor-ide), 12 new turns so far');
  // action=import answers with the report at the top level.
  const done = parseJob({ jobId: 'cij_1', status: 'done', dryRun: true, vendors: [], newTurns: 1, alreadyIndexed: 2 });
  assert.equal(jobFraction(done), 1);
  assert.equal(jobLine(done!, true), 'Would import 1 new turn; 2 turns already indexed.');
  const nested = parseJob({ jobId: 'cij_2', status: 'done', report: { vendors: [], newTurns: 3, alreadyIndexed: 0 } });
  assert.equal(jobLine(nested!, false), 'Imported 3 new turns; 0 turns already indexed.');
  const failed = parseJob({ jobId: 'cij_3', status: 'failed', error: 'disk full' });
  assert.equal(jobLine(failed!, false), 'disk full');
  assert.equal(parseJob({ status: 'done' }), null);
});

test('a preview page keeps rows with a session id; the place is the project folder name', () => {
  const page = parsePreviewPage({ preview: { offset: 0, total: 96, rows: [
    { vendor: 'cursor-ide', sessionId: 'curide_1', title: '', project: '/Users/me/io/ax', newTurns: 4, firstMs: 1, lastMs: 2 },
    { vendor: 'vscode-copilot', sessionId: 'vsc_2', title: 'Speed up', project: null, newTurns: 1 },
    { title: 'no id' },
  ] } });
  assert.equal(page.total, 96);
  assert.equal(page.rows.length, 2);
  assert.equal(page.rows[0]!.title, 'Untitled chat');
  assert.equal(previewPlace(page.rows[0]!), 'ax');
  assert.equal(previewPlace(page.rows[1]!), 'Unassigned');
  assert.deepEqual(parsePreviewPage({}), { rows: [], total: 0 });
});
