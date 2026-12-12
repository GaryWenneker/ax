import assert from 'node:assert/strict';
import { test } from 'node:test';
import { activeSpans, duration, isTimeQuestion, mergeSpans, periodInQuestion, questionBounds, timeAnswer, timeSpent } from './historyTime.ts';
import type { HistoryDay } from './historyModel.ts';

const MIN = 60_000;
const T0 = Date.parse('2026-12-11T09:00:00');

test('a period in the question wins over the chip', () => {
  assert.equal(periodInQuestion('kan je aangeven hoeveel tijd er gisteren in totaal benut is')!.period, 'yesterday');
  assert.equal(periodInQuestion('wat deed ik eergisteren')!.dayBeforeYesterday, true);
  assert.equal(periodInQuestion('what did we do last week')!.period, 'last week');
  assert.equal(periodInQuestion('wat heb ik in het verleden gedaan met geheugen')!.period, 'all');
  assert.equal(periodInQuestion('every memory change'), null);
  const now = Date.parse('2026-12-12T10:00:00');
  assert.deepEqual(questionBounds('gisteren', now), { period: 'yesterday', label: 'Yesterday', since: '2026-12-11', until: '2026-12-11' });
  assert.deepEqual(questionBounds('eergisteren', now), { period: 'custom', label: 'The day before yesterday', since: '2026-12-10', until: '2026-12-10' });
  assert.equal(questionBounds('geheugen', now), null);
});

test('time questions are recognised', () => {
  assert.ok(isTimeQuestion('kan je aangeven hoeveel tijd er gisteren in totaal benut is voor al deze activiteiten'));
  assert.ok(isTimeQuestion('How long did I work on the history page?'));
  assert.ok(!isTimeQuestion('what did I do yesterday'));
});

test('active time: gaps under 15 minutes join, parallel chats count once', () => {
  assert.deepEqual(activeSpans([T0, T0 + 10 * MIN, T0 + 60 * MIN]), [[T0, T0 + 12 * MIN], [T0 + 60 * MIN, T0 + 62 * MIN]]);
  assert.deepEqual(mergeSpans([[0, 10], [5, 20], [30, 40]]), [[0, 20], [30, 40]]);
  const chat = (session: string, agent: string, mins: number[]) => ({ project: '/p', session, title: session, agent, sourceDir: null, turns: mins.map((m) => ({ atMs: T0 + m * MIN, turn: `${session}${m}`, request: 'r', answer: null })) });
  const day: HistoryDay = { day: '2026-12-11', requests: 7, commits: [{ atMs: T0, hash: 'abc1234', subject: 's', folder: null }], chats: [
    chat('a', 'claude', [0, 10, 20]), // 0..22
    chat('b', 'codex', [5, 15]), // 5..17, inside a
    chat('c', 'claude', [120, 121]), // 120..123
  ] };
  const t = timeSpent([day]);
  assert.equal(t.totalMs, 25 * MIN);
  assert.equal(t.chats[0]!.chat.session, 'a');
  assert.equal(t.chats[0]!.ms, 22 * MIN);
  assert.deepEqual(t.agents, [{ agent: 'claude', ms: 25 * MIN }, { agent: 'codex', ms: 12 * MIN }]);
  assert.equal(t.requests, 7);
  assert.equal(duration(205 * MIN, 'nl'), '3 u 25 min');
  assert.equal(duration(45 * MIN), '45 min');
  const a = timeAnswer(t, 'Gisteren', 'nl');
  assert.equal(a.headline, 'Gisteren was er ongeveer 25 min actieve tijd, verdeeld over 3 chats met 7 verzoeken en 1 commit.');
  assert.match(a.method, /15 minuten/);
  assert.match(timeAnswer(timeSpent([]), 'Yesterday', 'en').headline, /no chats yesterday/);
});
