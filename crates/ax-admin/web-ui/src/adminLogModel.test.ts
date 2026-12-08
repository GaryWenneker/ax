import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  ADMIN_LOG_ARGS, ADMIN_LOG_LIMIT, ADMIN_TOOL, NO_ADMIN_LOG_FILTER, adminLogArgs, adminLogFilterProblem, adminLogPageFrom, adminLogRow,
} from './adminLogModel.ts';

test('the admin log reads the log action of ax_admin, not the call log', () => {
  assert.equal(ADMIN_TOOL, 'ax_admin');
  assert.deepEqual(ADMIN_LOG_ARGS, { action: 'log' });
});

test('admin log rows read action and subject only', () => {
  // The answer shape of P13-R04: details hold keys and ids, which the page never shows.
  const answer = {
    project: 'p1',
    rows: [
      { id: 9, at: '2026-12-01 10:00:00', event: 'settings.set', subjectType: 'settings', subject: 'p1', actorMember: 'm1', actorClient: 'c1',
        details: { project: 'p1', action: 'set', keys: ['memoryProviders.enabled'], via: 'remote-mcp', values: { secret: 'x' } } },
      { id: 8, at: '2026-12-01 09:00:00', event: 'learned_memory.denied', subjectType: 'learned_memory', subject: 'p1', actorMember: null, actorClient: null,
        details: { project: 'p1', action: 'train', actor: 'admin', job: 'job-1' } },
      { id: 7, at: null, event: 'learned_memory.train_cancel', subjectType: 'learned_memory', subject: 'p1', details: { project: 'p1', action: 'train_cancel', job: 'job-1', note: 'free text' } },
    ],
    next: null,
    text: '3 administrative actions of project p1, newest first.',
  };
  const page = adminLogPageFrom(answer);
  assert.ok(page);
  assert.deepEqual(page.rows.map((r) => [r.id, r.action, r.subjectType, r.subject, r.denied]), [
    ['9', 'set', 'settings', 'p1', false],
    ['8', 'train', 'learned_memory', 'p1', true],
    ['7', 'train_cancel', 'learned_memory', 'p1', false],
  ]);
  assert.equal(page.rows[0]?.who, 'm1');
  assert.equal(page.rows[1]?.who, 'admin');
  // No detail and no argument reaches a row: only these fields exist.
  for (const row of page.rows) {
    assert.deepEqual(Object.keys(row).sort(), ['action', 'at', 'denied', 'event', 'id', 'subject', 'subjectType', 'who']);
    const shown = JSON.stringify(row);
    for (const hidden of ['memoryProviders.enabled', 'job-1', 'free text', 'secret', 'remote-mcp']) assert.ok(!shown.includes(hidden), hidden);
  }
  // Text that is no name is not shown, and a row without id or event is dropped.
  assert.equal(adminLogRow({ id: 1, event: 'seeding.denied', details: { action: 'rm -rf /' } })?.action, 'unknown');
  assert.equal(adminLogRow({ event: 'settings.set' }), null);
  assert.equal(adminLogRow({ id: 2, event: 'free text here' }), null);
});

test('admin log pages by before', () => {
  assert.deepEqual(adminLogArgs(NO_ADMIN_LOG_FILTER, null), { action: 'log', limit: ADMIN_LOG_LIMIT });
  assert.deepEqual(adminLogArgs({ subjectType: 'seeding', event: ' seeding.apply ' }, 42), { action: 'log', limit: ADMIN_LOG_LIMIT, subjectType: 'seeding', event: 'seeding.apply', before: 42 });
  assert.equal(adminLogPageFrom({ rows: [], next: 17, text: '' })?.next, 17);
  for (const next of [null, 0, -3, 1.5, '17']) assert.equal(adminLogPageFrom({ rows: [], next, text: '' })?.next, null, JSON.stringify(next));
  // Not a log answer at all: an older server, or a refusal.
  for (const raw of [null, undefined, 'log', [], { error: 'forbidden' }]) assert.equal(adminLogPageFrom(raw), null, JSON.stringify(raw));
  // Only the filters the server takes, in the form it takes them.
  assert.equal(adminLogFilterProblem(NO_ADMIN_LOG_FILTER), null);
  assert.equal(adminLogFilterProblem({ subjectType: 'learned_memory', event: 'learned_memory.train' }), null);
  assert.ok(adminLogFilterProblem({ subjectType: '', event: 'Settings.Set' }));
  assert.ok(adminLogFilterProblem({ subjectType: 'orchestration', event: '' }));
});
