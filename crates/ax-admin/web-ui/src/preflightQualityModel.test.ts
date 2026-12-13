import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bridgePath, emojiViolationsFrom, kindLabel, linePath, scaleAxis, scaleTop, slicesOf, trendExplanation, pct, qualityDetailFrom, qualityPageFrom, qualityTrendFrom, seriesOf, sortItems, tone, worstCalls, type QualityRow } from './preflightQualityModel.ts';

const row = { id: 7, at: 1000, sessionId: 's1', agent: 'claude', transport: 'cli', tokens: 900, chars: 3600, durationMs: 80, partial: false, relevance: 0.25, noise: 0.7, missingRatio: 0.5, items: 8, usedItems: 2, injectedChars: 3600, noiseChars: 2520, duplicateChars: 0, missing: 2, missingTokens: 400, turnCalls: 6 };

test('a page of preflight calls is read, and a broken one is not', () => {
  const page = qualityPageFrom({ entries: [row, { nope: true }], total: 41, offset: 0, since: 5 });
  assert.equal(page?.entries.length, 1);
  assert.equal(page?.total, 41);
  assert.equal(page?.entries[0]?.relevance, 0.25);
  assert.equal(page?.entries[0]?.prompt, null);
  assert.equal(qualityPageFrom({ entries: [] }), null, 'no total: not a quality page');
  assert.equal(qualityPageFrom(null), null);
});

test('the trend is sorted by time and agent', () => {
  const t = qualityTrendFrom({ bucket: 'week', agents: ['claude', 'cursor'], overall: { calls: 3, relevance: 0.5 }, trend: [
    { start: 200, agent: 'cursor', calls: 1, relevance: 0.1 },
    { start: 100, agent: 'claude', calls: 2, relevance: 0.9 },
  ] });
  assert.equal(t?.bucket, 'week');
  assert.deepEqual(t?.trend.map((b) => b.start), [100, 200]);
  assert.equal(t?.overall.relevance, 0.5);
  assert.equal(t?.overall.noise, null);
});

test('series break where an agent made no calls', () => {
  const { starts, series } = seriesOf([
    { start: 1, agent: 'a', calls: 1, relevance: 0.2, noise: null, missing: null, tokens: null, durationMs: null, partialCalls: 0, observedCalls: 1, transcriptCalls: 0, policy: null },
    { start: 2, agent: 'b', calls: 1, relevance: 0.4, noise: null, missing: null, tokens: null, durationMs: null, partialCalls: 0, observedCalls: 1, transcriptCalls: 0, policy: null },
    { start: 3, agent: 'a', calls: 2, relevance: 0.6, noise: null, missing: null, tokens: null, durationMs: null, partialCalls: 0, observedCalls: 1, transcriptCalls: 0, policy: null },
  ], 'relevance');
  assert.deepEqual(starts, [1, 2, 3]);
  assert.deepEqual(series.map((s) => s.name), ['a', 'b']);
  assert.deepEqual(series[0]?.points.map((p) => p.value), [0.2, null, 0.6]);
  const path = linePath(series[0]!.points.map((p) => p.value), (i) => i * 10, (v) => v * 100);
  assert.equal(path, 'M0.0,20.0 M20.0,60.0', 'a gap lifts the pen');
});

test('a call opens with its items, missing fetches and turn', () => {
  const d = qualityDetailFrom({ call: { ...row, injected: [
    { kind: 'rule', id: 'build-gate', chars: 900, scored: true, used: false, duplicate: true },
    { kind: 'ctx', id: 'c_1', chars: 80, scored: true, used: true, how: 'expanded', byCall: 9, files: ['a.rs'] },
    { kind: 'meta', id: 'ax_chat', chars: 60, scored: false, used: false, duplicate: false },
  ], missingFetches: [{ callId: 10, tool: 'ax_explore', target: 'retention', tokens: 300 }], turn: { turnId: 't1', seq: 3, prompt: 'fix', startedAt: 900 }, nextPreflight: 12 } });
  assert.equal(d?.injected.length, 3);
  assert.equal(d?.injected[1]?.how, 'expanded');
  assert.equal(d?.missingFetches[0]?.tool, 'ax_explore');
  assert.equal(d?.turn?.seq, 3);
  assert.equal(d?.turn?.memoryId, null);
  assert.equal(d?.nextPreflight, 12);
  assert.deepEqual(sortItems(d!.injected).map((i) => i.id), ['build-gate', 'c_1', 'ax_chat'], 'unused scored first, protocol last');
  assert.equal(qualityDetailFrom({ call: {} }), null);
});

test('tones: relevance is good high, noise and missing good low', () => {
  assert.equal(tone('relevance', 0.8), 'ok');
  assert.equal(tone('relevance', 0.1), 'danger');
  assert.equal(tone('noise', 0.1), 'ok');
  assert.equal(tone('missing', 0.5), 'warn');
  assert.equal(tone('noise', null), 'none');
  assert.equal(pct(0.625), '63%');
  assert.equal(pct(null), '–');
  assert.equal(kindLabel('ctx'), 'Cached answer');
});

test('the worst calls come first', () => {
  const r = (id: number, relevance: number | null, missingRatio: number | null, noise: number | null): QualityRow => ({ ...qualityPageFrom({ entries: [row], total: 1 })!.entries[0]!, id, relevance, missingRatio, noise });
  const worst = worstCalls([r(1, 0.9, 0, 0.1), r(2, 0, 1, 1), r(3, 0.5, 0.5, 0.5), r(4, null, null, null)], 2);
  assert.deepEqual(worst.map((w) => w.id), [2, 3]);
});

test('emoji violations are read per agent and newest first', () => {
  const v = emojiViolationsFrom({
    text: '3 violations', since: 50, rule: 'emoji-moments', total: 3,
    agents: [{ agent: 'cursor', turns: 1, violations: 1 }, { agent: 'claude', turns: 2, violations: 2 }, { turns: 9 }],
    entries: [
      { id: 1, at: 100, agent: 'claude', sessionId: 's1', turnId: 't1', emoji: 3, violations: 1, sample: '✅ Done 🎉' },
      { id: 2, at: 300, agent: 'cursor', sessionId: 's2', turnId: '', emoji: 2, violations: 1, sample: 'Hi 👋' },
      { id: 'x', at: 1 },
    ],
  });
  assert.ok(v);
  assert.equal(v.total, 3);
  assert.equal(v.since, 50);
  assert.deepEqual(v.agents.map((a) => a.agent), ['claude', 'cursor'], 'most violations first; a row without agent is dropped');
  assert.deepEqual(v.entries.map((e) => e.id), [2, 1]);
  assert.equal(v.entries[0]?.turnId, null);
  assert.equal(v.entries[1]?.sample, '✅ Done 🎉');
});

test('an answer without the violation fields is not read as violations', () => {
  for (const raw of [null, 'text', [], {}, { total: 0 }, { total: 0, agents: [] }, { total: 'x', agents: [], entries: [] }, { entries: [], agents: [] }]) {
    assert.equal(emojiViolationsFrom(raw), null);
  }
  const empty = emojiViolationsFrom({ total: 0, agents: [], entries: [] });
  assert.deepEqual(empty, { rule: 'emoji-moments', since: 0, total: 0, agents: [], entries: [] });
});

test('the trend spans every slice of the period and fits its axis to the values', () => {
  const DAY = 86_400_000;
  const since = Date.UTC(2026, 11, 1);
  const days = slicesOf(since, since + 4 * DAY + 5, 'day');
  assert.equal(days.length, 5);
  assert.equal(days[0], since);
  const weeks = slicesOf(since, since + 20 * DAY, 'week');
  assert.equal(new Date(weeks[0]!).getUTCDay(), 1, 'weeks start on Monday');
  assert.equal(scaleTop([0, 0.04, null]), 0.06, 'the axis stops at the round step just above the highest value');
  assert.equal(scaleTop([0.05]), 0.06, 'headroom above the highest value');
  assert.equal(scaleTop([0.2]), 0.3);
  assert.equal(scaleTop([0.5]), 0.6);
  assert.equal(scaleTop([0.95]), 1);
  assert.equal(scaleTop([]), 0.01, 'no value: a 1% axis');
  assert.equal(scaleTop([0, 0]), 0.01, 'a flat 0 line sits at the bottom of a small axis');
  assert.equal(scaleTop([0.002]), 0.0025);
  assert.deepEqual(scaleAxis([0.14]).ticks, [0, 0.05, 0.1, 0.15, 0.2]);
  assert.deepEqual(scaleAxis([0.65]).ticks, [0, 0.2, 0.4, 0.6, 0.8]);
  assert.ok(scaleAxis([0.33]).ticks.length <= 5, 'at most four steps');
  const { starts, series } = seriesOf([
    { start: days[1]!, agent: 'a', calls: 3, observedCalls: 1, relevance: 0.2, noise: null, missing: null, tokens: null, durationMs: null, partialCalls: 0, transcriptCalls: 0, policy: null },
  ], 'relevance', days);
  assert.equal(starts.length, 5, 'days without calls stay on the axis');
  assert.deepEqual(series[0]?.points.map((p) => p.value), [null, 0.2, null, null, null]);
  assert.equal(series[0]?.points[1]?.observed, 1);
});

test('the trend explains how many calls have a score and why the rest have none', () => {
  const text = trendExplanation({ calls: 200, observedCalls: 50, relevance: 0, noise: 0.5, missing: 1, tokens: 100, durationMs: 10, partialCalls: 0, transcriptCalls: 30, policy: 0.6 }, 'relevance');
  assert.match(text, /^50 of 200 calls \(25%\) have a score\./);
  assert.match(text, /30 of them are scored from the agent's own transcript/);
  assert.match(text, /other 150 have no transcript ax can read/);
  assert.match(text, /repeated one of its own code terms/);
  assert.match(text, /Always-apply rules and skills are 60%/);
  assert.equal(trendExplanation({ calls: 0, observedCalls: 0, relevance: null, noise: null, missing: null, tokens: null, durationMs: null, partialCalls: 0, transcriptCalls: 0, policy: null }, 'noise'), 'No preflight calls in this period.');
});

test('bridgePath dashes over the gaps of a line and nowhere else', () => {
  const x = (i: number) => i * 10;
  const y = (v: number) => v * 100;
  assert.equal(bridgePath([0.1, null, null, 0.3, 0.4, null, 0.2], x, y), 'M0.0,10.0 L30.0,30.0 M40.0,40.0 L60.0,20.0');
  assert.equal(bridgePath([0.1, 0.2], x, y), '');
  assert.equal(bridgePath([null, 0.1, null], x, y), '');
});
