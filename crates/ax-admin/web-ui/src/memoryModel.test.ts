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

// ---------- Vault: scope, kinds and row text ----------

import {
  DEFAULT_FILTER, emptyTitle, filterFrom, formatCount, isAutomaticKind, kindAfterScopeChange, kindCountsFrom, kindInfo, kindOptions, oneLine, statLabel,
} from './memoryModel.ts';

test('every kind has its own label, icon and tone', () => {
  const table: [string, string, string, string][] = [
    ['decision', 'Decision', 'milestone', 'accent'],
    ['fix', 'Fix', 'bug', 'info'],
    ['bug_fix', 'Fix', 'bug', 'info'],
    ['bug', 'Fix', 'bug', 'info'],
    ['convention', 'Convention', 'law', 'warn'],
    ['architecture', 'Architecture', 'symbol-structure', 'accent'],
    ['lesson', 'Lesson', 'mortar-board', 'ok'],
    ['policy', 'Policy', 'shield', 'warn'],
    ['note', 'Note', 'note', 'dim'],
    ['git', 'Git', 'git-commit', 'dim'],
    ['turn', 'Turn', 'comment-discussion', 'dim'],
    ['doc', 'Document', 'book', 'dim'],
    ['graph_diff', 'Graph change', 'diff', 'dim'],
    ['activity', 'Activity', 'pulse', 'dim'],
    ['file_change', 'File change', 'edit', 'dim'],
  ];
  for (const [kind, label, icon, tone] of table) {
    assert.deepEqual(kindInfo(kind), { label, icon, tone }, kind);
  }
  // Distinct kinds do not share an icon, apart from the three names of a fix.
  const icons = new Set(table.map(([, , icon]) => icon));
  assert.equal(icons.size, table.length - 2);
});

test('an unknown kind gets a readable label and the generic icon', () => {
  assert.deepEqual(kindInfo('release_note'), { label: 'Release note', icon: 'symbol-misc', tone: 'dim' });
  assert.deepEqual(kindInfo('x'), { label: 'X', icon: 'symbol-misc', tone: 'dim' });
  assert.deepEqual(kindInfo(''), { label: 'Unknown', icon: 'symbol-misc', tone: 'dim' });
  // A name from Object.prototype is not a known kind.
  assert.equal(kindInfo('constructor').icon, 'symbol-misc');
  assert.equal(kindInfo('toString').label, 'ToString');
});

test('automatic kinds are the recall-only kinds and are always dim', () => {
  const automatic = ['turn', 'doc', 'graph_diff', 'activity', 'file_change'];
  for (const kind of automatic) {
    assert.equal(isAutomaticKind(kind), true, kind);
    assert.equal(kindInfo(kind).tone, 'dim', kind);
  }
  for (const kind of ['decision', 'fix', 'note', 'git', 'release_note', '']) assert.equal(isAutomaticKind(kind), false, kind);
});

test('kind counts are read defensively and are absent on an older server', () => {
  assert.deepEqual(
    kindCountsFrom({ kinds: [{ kind: 'decision', count: 12 }, { kind: 'fix', count: 0 }, { kind: '', count: 3 }, { kind: 'note' }, { kind: 'turn', count: -1 }, 7, { kind: 'doc', count: 2.5 }] }),
    [{ kind: 'decision', count: 12 }, { kind: 'fix', count: 0 }],
  );
  assert.deepEqual(kindCountsFrom({ kinds: [] }), []);
  assert.equal(kindCountsFrom({ total: 3, memories: [] }), null);
  assert.equal(kindCountsFrom({ kinds: 'decision' }), null);
  assert.equal(kindCountsFrom(null), null);
});

test('a stored filter without a scope opens on kept and keeps the rest', () => {
  assert.deepEqual(filterFrom({ text: 'cache', kind: 'decision', state: 'disabled' }), { text: 'cache', kind: 'decision', state: 'disabled', scope: 'kept' });
  assert.deepEqual(filterFrom({ text: 'a', kind: 'turn', state: 'enabled', scope: 'automatic' }), { text: 'a', kind: 'turn', state: 'enabled', scope: 'automatic' });
  assert.deepEqual(filterFrom({ scope: 'all' }), { ...DEFAULT_FILTER, scope: 'all' });
  assert.deepEqual(filterFrom({ text: 5, kind: '', state: 'on', scope: 'everything' }), DEFAULT_FILTER);
  assert.deepEqual(filterFrom(null), DEFAULT_FILTER);
  assert.deepEqual(filterFrom('kept'), DEFAULT_FILTER);
  assert.deepEqual(DEFAULT_FILTER, { text: '', kind: 'all', state: 'all', scope: 'kept' });
});

test('counts get thousands separators', () => {
  assert.equal(formatCount(374649), '374,649');
  assert.equal(formatCount(0), '0');
  assert.equal(formatCount(999), '999');
  assert.equal(formatCount(1000), '1,000');
  assert.equal(formatCount(1234567), '1,234,567');
});

test('row text is one line', () => {
  assert.equal(oneLine('  first\n\nsecond\t third  '), 'first second third');
  assert.equal(oneLine('plain'), 'plain');
  assert.equal(oneLine(''), '');
});

test('changing the scope drops a kind that cannot have rows there', () => {
  assert.equal(kindAfterScopeChange('decision', 'automatic'), 'all');
  assert.equal(kindAfterScopeChange('turn', 'kept'), 'all');
  assert.equal(kindAfterScopeChange('turn', 'automatic'), 'turn');
  assert.equal(kindAfterScopeChange('decision', 'kept'), 'decision');
  assert.equal(kindAfterScopeChange('decision', 'all'), 'decision');
  assert.equal(kindAfterScopeChange('turn', 'all'), 'turn');
  assert.equal(kindAfterScopeChange('all', 'automatic'), 'all');
  assert.equal(kindAfterScopeChange('all', 'kept'), 'all');
});

test('the stat is labelled kept on the default view and matching otherwise', () => {
  assert.equal(statLabel(DEFAULT_FILTER), 'kept');
  assert.equal(statLabel({ ...DEFAULT_FILTER, text: '   ' }), 'kept');
  assert.equal(statLabel({ ...DEFAULT_FILTER, text: 'cache' }), 'matching');
  assert.equal(statLabel({ ...DEFAULT_FILTER, kind: 'fix' }), 'matching');
  assert.equal(statLabel({ ...DEFAULT_FILTER, state: 'enabled' }), 'matching');
  assert.equal(statLabel({ ...DEFAULT_FILTER, scope: 'automatic' }), 'matching');
  assert.equal(statLabel({ ...DEFAULT_FILTER, scope: 'all' }), 'matching');
});

test('the empty state names the scope, or the words that matched nothing', () => {
  assert.equal(emptyTitle('kept', ''), 'No kept memories yet.');
  assert.equal(emptyTitle('automatic', ''), 'No automatic records yet.');
  assert.equal(emptyTitle('all', ''), 'No memories yet.');
  assert.equal(emptyTitle('kept', 'cache'), 'No memory mentions “cache”.');
  assert.equal(emptyTitle('automatic', 'cache'), 'No memory mentions “cache”.');
});

test('the kind menu lists every counted kind, or falls back to the kinds it has seen', () => {
  assert.deepEqual(
    kindOptions([{ kind: 'graph_diff', count: 371000 }, { kind: 'decision', count: 12 }], ['note']),
    [{ kind: 'all', label: 'All kinds' }, { kind: 'decision', label: 'Decision (12)' }, { kind: 'graph_diff', label: 'Graph change (371,000)' }],
  );
  assert.deepEqual(kindOptions([], ['note']), [{ kind: 'all', label: 'All kinds' }]);
  // No counts from the server: the four fixed kinds plus those on the page, no numbers.
  assert.deepEqual(
    kindOptions(null, ['turn', 'fix', 'turn']),
    [{ kind: 'all', label: 'All kinds' }, { kind: 'convention', label: 'Convention' }, { kind: 'decision', label: 'Decision' }, { kind: 'fix', label: 'Fix' }, { kind: 'note', label: 'Note' }, { kind: 'turn', label: 'Turn' }],
  );
});

test('the kind menu keeps the selected kind when no row has it any more', () => {
  assert.deepEqual(
    kindOptions([{ kind: 'decision', count: 2 }], [], 'fix'),
    [{ kind: 'all', label: 'All kinds' }, { kind: 'decision', label: 'Decision (2)' }, { kind: 'fix', label: 'Fix (0)' }],
  );
  assert.deepEqual(kindOptions([{ kind: 'decision', count: 2 }], [], 'decision').length, 2);
  assert.deepEqual(kindOptions([{ kind: 'decision', count: 2 }], [], 'all').length, 2);
  assert.deepEqual(kindOptions(null, [], 'lesson').map((o) => o.kind), ['all', 'convention', 'decision', 'fix', 'lesson', 'note']);
});
