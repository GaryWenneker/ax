import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ago, lastSeen, memoryOf, memoryPageFrom, sessionDetailFrom, sessionListFrom, tierLabel, toMs, toolLabel, turnDuration, sessionTitle } from './memoryModel.ts';

test('memory lists are read defensively, with seconds or milliseconds as times', () => {
  const page = memoryPageFrom({
    total: 12,
    memories: [
      { id: 'm1', kind: 'decision', title: 'Use SQLite', summary: 'Chosen for…', tags: ['db'], files: ['a.rs'], confidence: 0.8, enabled: true, tier: 't2', sessionId: 'axs_1', createdAt: 1_795_000_000, updatedAt: 1_795_000_000_000 },
      { id: 'm2', body: 'First line\nsecond' },
      { title: 'no id' },
      42,
    ],
  });
  assert.equal(page.total, 12);
  assert.equal(page.memories.length, 2);
  assert.equal(page.memories[0]?.createdAt, 1_795_000_000_000);
  assert.equal(page.memories[0]?.updatedAt, 1_795_000_000_000);
  assert.equal(page.memories[1]?.title, 'First line');
  assert.equal(page.memories[1]?.kind, 'note');
  assert.equal(page.memories[1]?.enabled, true);
  assert.deepEqual(memoryPageFrom(null), { total: 0, memories: [] });
  assert.equal(memoryOf({ memory: { id: 'x', body: 'B' } })?.body, 'B');
  assert.equal(memoryOf({}), null);
  assert.equal(toMs(-1), null);
  assert.equal(tierLabel('t2'), 'long-term');
  assert.equal(tierLabel('custom'), 'custom');
});

test('sessions keep their counts, agent and model, and the latest activity wins', () => {
  const { total, sessions } = sessionListFrom({
    total: 3,
    sessions: [
      { id: 'axs_1', objective: 'Fix login', updatedAt: 1000, lastActivityAt: 5000, counts: { facts: 2, decisions: 1, openQuestions: 0, files: 3, symbols: 4 }, memories: 2, agent: 'claude-code', model: 'claude-x' },
      { id: 'axs_2' },
      { objective: 'no id' },
    ],
  });
  assert.equal(total, 3);
  assert.equal(sessions.length, 2);
  assert.equal(sessions[0]?.counts.symbols, 4);
  assert.equal(sessions[0]?.agent, 'claude-code');
  assert.equal(lastSeen(sessions[0]!), 5_000_000);
  assert.equal(sessions[1]?.calls, null);
  assert.equal(lastSeen(sessions[1]!), null);
});

test('a session detail brings its context, memories and calls', () => {
  const detail = sessionDetailFrom({
    session: { id: 'axs_1', objective: 'Ship', decisions: ['Use X'], open_questions: ['Why Y?'], facts: [], files: ['a.rs'], symbols: [] },
    memories: [{ id: 'm1', title: 'T' }],
    calls: [{ tool: 'ax_explore', at: 1_795_000_000, ok: true, durationMs: 12 }, { tool: '' }],
  });
  assert.ok(detail);
  assert.deepEqual(detail.session.openQuestions, ['Why Y?']);
  assert.equal(detail.memories.length, 1);
  assert.equal(detail.calls.length, 1);
  assert.equal(sessionDetailFrom({ session: {} }), null);
});

test('a session detail brings its turns, newest first, read defensively', () => {
  const detail = sessionDetailFrom({
    session: { id: 'axs_1' },
    turns: [
      { id: 'turn-2', number: 2, startedAt: 1_795_000_100_000, status: 'active', summary: 'Show turns', calls: 3, tools: [{ tool: 'ax_node', count: 2 }, { tool: 'ax_preflight', count: 1 }, { count: 4 }], memories: [{ id: 'm1', kind: 'fix', title: 'T' }, { title: 'no id' }] },
      { id: 'turn-1', startedAt: 1_795_000_000, endedAt: 1_795_000_090, tools: [{ tool: 'ax_guard' }] },
      { summary: 'no id' },
    ],
  });
  assert.ok(detail);
  assert.equal(detail.turns.length, 2);
  const [active, finished] = detail.turns;
  assert.equal(active?.status, 'active');
  assert.equal(active?.endedAt, null);
  assert.deepEqual(active?.tools.map((t) => t.tool), ['ax_node', 'ax_preflight']);
  assert.equal(active?.memories.length, 1);
  assert.equal(finished?.status, 'finished');
  assert.equal(finished?.startedAt, 1_795_000_000_000);
  assert.equal(finished?.calls, 1);
  assert.equal(turnDuration(finished!), '1 min');
  assert.equal(turnDuration(active!, 1_795_000_100_000 + 42_000), '42 s');
  assert.equal(turnDuration({ ...finished!, endedAt: finished!.startedAt! + 125 * 60_000 }), '2 h 5 min');
  assert.equal(toolLabel('ax_explore'), 'explore');
  assert.equal(toolLabel('user_tool'), 'user_tool');
  assert.deepEqual(sessionDetailFrom({ session: { id: 'x' } })?.turns, []);
  assert.equal(sessionListFrom({ sessions: [{ id: 'a', turns: 4 }] }).sessions[0]?.turns, 4);
});

test('relative times read naturally', () => {
  const now = 10_000_000_000;
  assert.equal(ago(now - 10_000, now), 'just now');
  assert.equal(ago(now - 5 * 60_000, now), '5 min ago');
  assert.equal(ago(now - 3 * 3_600_000, now), '3 h ago');
  assert.equal(ago(now - 4 * 86_400_000, now), '4 days ago');
  assert.equal(ago(null, now), '');
});

test('a session without notes is named by what is known about it', () => {
  assert.equal(sessionTitle({ objective: 'Ship it', notes: true, agent: '', turns: 3 }), 'Ship it');
  assert.equal(sessionTitle({ objective: '', notes: false, agent: 'claude', turns: 6 }), 'claude session · 6 turns, no notes');
  assert.equal(sessionTitle({ objective: '', notes: false, agent: '', turns: null }), 'Agent session without notes');
  assert.equal(sessionTitle({ objective: '', notes: true, agent: '', turns: 1 }), 'No objective set');
});

test('the active-today count comes from the server when it sends one', () => {
  assert.equal(sessionListFrom({ total: 691, activeToday: 74, sessions: [] }).activeToday, 74);
  assert.equal(sessionListFrom({ total: 1, sessions: [] }).activeToday, null);
});
