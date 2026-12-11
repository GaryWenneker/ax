import assert from 'node:assert/strict';
import { test } from 'node:test';
import { dayOf, filterArgs, groupByDay, parseHistory, periodEnd, periodStart, windowOf } from './historyModel.ts';

const at = (s: string) => Date.parse(s);

test('an overview answer is grouped per local day, newest first, a chat on each day it ran', () => {
  const answer = parseHistory({
    sinceMs: at('2026-12-07T00:00:00'), untilMs: at('2026-12-13T23:59:59'),
    chats: [{ project: '/p', session: 's1', title: 'Fix', agent: 'claude', sourceDir: null, turns: [
      { atMs: at('2026-12-08T09:00:00'), turn: 't1', request: 'a', answer: 'b' },
      { atMs: at('2026-12-10T10:00:00'), turn: 't2', request: 'c', answer: null },
    ] }],
    commits: [{ atMs: at('2026-12-10T11:00:00'), hash: 'abc1234', subject: 'Fix it', folder: '/p' }],
  });
  assert.ok(answer && answer.kind === 'overview');
  assert.deepEqual(answer.days.map((d) => d.day), ['2026-12-10', '2026-12-08']);
  assert.equal(answer.days[0]!.commits[0]!.hash, 'abc1234');
  assert.equal(answer.days[0]!.chats[0]!.turns[0]!.request, 'c');
  assert.equal(answer.days[1]!.requests, 1);
});

test('a topic answer gives entries and chats', () => {
  const answer = parseHistory({ entries: [{ atMs: 5, kind: 'commit', id: 'abc', title: 'x', outcome: null, files: ['a.rs'], commits: [] }], chats: [{ atMs: 6, project: '/p', session: 's', kind: 'user', snippet: 'hi' }] });
  assert.ok(answer && answer.kind === 'search');
  assert.equal(answer.entries[0]!.files[0], 'a.rs');
  assert.equal(answer.chats[0]!.snippet, 'hi');
  assert.equal(parseHistory('nope'), null);
});

test('periods and windows', () => {
  const now = at('2026-12-11T22:00:00'); // a Friday
  assert.equal(periodStart('last week', now, ''), '2026-11-30');
  assert.equal(periodEnd('last week', now, ''), '2026-12-06');
  assert.equal(periodStart('yesterday', now, ''), '2026-12-10');
  assert.equal(periodStart('this month', now, ''), '2026-12-01');
  assert.equal(periodEnd('last month', now, ''), '2026-11-30');
  assert.equal(periodStart('custom', now, '2026-10-01'), '2026-10-01');
  const w = windowOf('2026-11-01', '2026-11-30');
  assert.deepEqual(w, { since: '2026-11-24', until: '2026-11-30', next: '2026-11-23' });
  assert.equal(windowOf('2026-11-28', '2026-11-30').next, null);
  assert.equal(dayOf(at('2026-12-11T23:30:00')), '2026-12-11');
});

test('empty filters are left out', () => {
  assert.deepEqual(filterArgs({ agent: ' copilot ', folder: '', commit: 'd3a2', session: '' }), { agent: 'copilot', commit: 'd3a2' });
  assert.deepEqual(groupByDay([], []), []);
});
