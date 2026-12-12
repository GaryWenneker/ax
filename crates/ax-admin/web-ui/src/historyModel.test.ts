import assert from 'node:assert/strict';
import { test } from 'node:test';
import { burstRepos, commitsAfterChat, dayOf, filterArgs, groupByDay, looksClipped, parseHistory, periodEnd, periodStart, relativeDay, timelineOf, turnHeadline, windowAt, windowCount, windowOf } from './historyModel.ts';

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

test('"All time" sends no period, other periods send their days', async () => {
  const { periodArgs, periodStart, ALL_START } = await import('./historyModel.ts');
  assert.deepEqual(periodArgs('all', ALL_START, '2026-12-12'), {});
  assert.deepEqual(periodArgs('last week', '2026-11-30', '2026-12-06'), { since: '2026-11-30', until: '2026-12-06' });
  assert.equal(periodStart('all', Date.now(), ''), ALL_START);
});

test('recall matches read with title, excerpt, time and whether meaning found them', async () => {
  const { parseRecall } = await import('./historyModel.ts');
  const hits = parseRecall({ matches: [
    { id: 'a', kind: 'bug_fix', title: 'SQLite lock', excerpt: 'Writers waited', createdAt: 1765400000, why: { signals: ['fts', 'semantic'] } },
    { id: 'b', kind: 'turn', createdAt: 1765400000000 },
    { kind: 'x' },
  ] });
  assert.equal(hits.length, 2);
  assert.equal(hits[0]?.byMeaning, true);
  assert.equal(hits[0]?.createdAt, 1765400000000);
  assert.equal(hits[1]?.title, 'b');
  assert.equal(hits[1]?.byMeaning, false);
  assert.deepEqual(parseRecall(null), []);
  // The server's lean form carries the signals beside the match.
  assert.equal(parseRecall({ matches: [{ id: 'c', title: 'T', signals: ['semantic'] }] })[0]?.byMeaning, true);
});

test('questions and period words are told apart from names to look up', async () => {
  const { isQuestion, namesPeriod } = await import('./historyModel.ts');
  assert.equal(isQuestion('wat is er eergisteren gedaan?'), true);
  assert.equal(isQuestion('wat heb ik gisteren gedaan'), true);
  assert.equal(isQuestion('what changed last week'), true);
  assert.equal(isQuestion('release flow for windows arm'), true);
  assert.equal(isQuestion('parseHistory'), false);
  assert.equal(isQuestion('callTool api'), false);
  assert.equal(isQuestion(''), false);
  assert.equal(namesPeriod('wat heb ik gisteren gedaan?'), true);
  assert.equal(namesPeriod('afgelopen 3 dagen'), true);
  assert.equal(namesPeriod('hoe werkt de release?'), false);
});

test('a day becomes one timeline, newest first, with commits in a row folded into a burst', () => {
  const chat = (session: string, ...times: string[]) => ({ project: '/p', session, title: session, agent: 'claude', sourceDir: null, turns: times.map((t, i) => ({ atMs: at(t), turn: `${session}${i}`, request: 'r', answer: null })) });
  const commit = (hash: string, t: string, folder = '/p') => ({ atMs: at(t), hash, subject: hash, folder });
  const day = {
    day: '2026-12-10', requests: 3,
    chats: [chat('s1', '2026-12-10T09:00:00', '2026-12-10T09:30:00'), chat('s2', '2026-12-10T14:00:00')],
    commits: [commit('c1', '2026-12-10T10:00:00'), commit('c2', '2026-12-10T10:05:00'), commit('c3', '2026-12-10T10:10:00', '/q'), commit('c4', '2026-12-10T15:00:00')],
  };
  const items = timelineOf(day);
  assert.deepEqual(items.map((i) => i.kind), ['commit', 'chat', 'burst', 'chat']);
  const burst = items[2]!;
  assert.ok(burst.kind === 'burst');
  assert.deepEqual(burst.commits.map((c) => c.hash), ['c3', 'c2', 'c1']);
  assert.equal(burst.firstMs, at('2026-12-10T10:00:00'));
  assert.deepEqual(burstRepos(burst.commits), ['p', 'q']);
  // Two commits in a row stay single rows.
  assert.deepEqual(timelineOf(day, 4).map((i) => i.kind), ['commit', 'chat', 'commit', 'commit', 'commit', 'chat']);
});

test('the commits that followed a chat are in its folder and time', () => {
  const chat = { project: '/work/ax', session: 's', title: null, agent: null, sourceDir: null, turns: [{ atMs: at('2026-12-10T09:00:00'), turn: 't', request: 'r', answer: null }] };
  const commits = [
    { atMs: at('2026-12-10T08:00:00'), hash: 'before', subject: '', folder: '/work/ax' },
    { atMs: at('2026-12-10T10:00:00'), hash: 'mine', subject: '', folder: '/work/ax' },
    { atMs: at('2026-12-10T10:30:00'), hash: 'other', subject: '', folder: '/work/site' },
    { atMs: at('2026-12-10T11:00:00'), hash: 'nofolder', subject: '', folder: null },
    { atMs: at('2026-12-10T13:00:00'), hash: 'late', subject: '', folder: '/work/ax' },
  ];
  assert.deepEqual(commitsAfterChat(chat, commits).map((c) => c.hash), ['nofolder', 'mine']);
});

test('a clipped line and a relative day are recognised', () => {
  assert.equal(looksClipped('short'), false);
  assert.equal(looksClipped('cut off…'), true);
  assert.equal(looksClipped('x'.repeat(159)), true);
  assert.equal(looksClipped(null), false);
  const now = at('2026-12-12T10:00:00');
  assert.equal(relativeDay('2026-12-12', now), 'Today');
  assert.equal(relativeDay('2026-12-11', now), 'Yesterday');
  assert.equal(relativeDay('2026-12-01', now), null);
});

test('a request row without request text takes the answer\'s first sentence as its title', () => {
  assert.deepEqual(turnHeadline({ request: 'Ship it', answer: 'Done.' }), { title: 'Ship it', note: null, answer: 'Done.' });
  assert.deepEqual(turnHeadline({ request: '', answer: 'Version 2026.11.0 was finished at 02:05. The release is published.' }), {
    title: 'Version 2026.11.0 was finished at 02:05.', note: 'no request recorded', answer: 'The release is published.',
  });
  assert.deepEqual(turnHeadline({ request: '  ', answer: null }), { title: 'No request recorded', note: null, answer: null });
  assert.equal(turnHeadline({ request: '<task-notification>', answer: null }).title, 'Background task finished');
  const long = turnHeadline({ request: '', answer: `${'word '.repeat(40)}end` });
  assert.ok(long.title.endsWith('…') && long.title.length <= 121);
  assert.ok(long.answer?.startsWith('…'));
});

test('a period is one scrollbar of week windows, newest first, the last cut at the start', () => {
  assert.equal(windowCount('2026-12-06', '2026-12-12'), 1);
  assert.equal(windowCount('2026-11-01', '2026-11-30'), 5);
  assert.deepEqual(windowAt('2026-11-01', '2026-11-30', 0), { since: '2026-11-24', until: '2026-11-30' });
  assert.deepEqual(windowAt('2026-11-01', '2026-11-30', 4), { since: '2026-11-01', until: '2026-11-02' });
  // Window 0 is the window the page reads first.
  const first = windowOf('2026-11-01', '2026-11-30');
  assert.deepEqual(windowAt('2026-11-01', '2026-11-30', 0), { since: first.since, until: first.until });
});
