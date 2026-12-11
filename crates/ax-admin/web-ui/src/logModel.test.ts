import assert from 'node:assert/strict';
import { test } from 'node:test';
import { arrivedIds, axisTicks, bestSavingCall, compact, cumulativeSaved, duration, logPageFrom, logStats, savedBy, savingsOverTime, savingsWindow, toolSavings } from './logModel.ts';

const PAGE = {
  entries: [
    { id: 3, at: 1_795_000_003_000, tool: 'ax_explore', transport: 'remote', ok: true, durationMs: 120, responseTokens: 900, responseChars: 3600, sessionId: 'axs_1' },
    { id: 2, at: 1_795_000_002, tool: 'ax_explore', transport: 'remote', ok: false, durationMs: 40, responseTokens: 10, responseChars: 40 },
    { id: 1, at: 1_795_000_001_000, tool: 'ax_status', transport: 'remote', ok: true, durationMs: null, responseTokens: 50, responseChars: 200 },
    { id: 'x', tool: 'broken' },
  ],
  nextBefore: 1,
};

test('the call log is read defensively, with seconds or milliseconds', () => {
  const page = logPageFrom(PAGE);
  assert.ok(page);
  assert.equal(page.entries.length, 3);
  assert.equal(page.entries[1]?.at, 1_795_000_002_000);
  assert.equal(page.entries[1]?.ok, false);
  assert.equal(page.nextBefore, 1);
  assert.equal(page.entries[0]?.sessionId, 'axs_1');
  assert.equal(page.entries[1]?.sessionId, null, 'a call without a session');
  assert.equal(logPageFrom({ text: 'stub' }), null, 'a stub is not a page');
});

test('totals and the per-tool breakdown', () => {
  const stats = logStats(logPageFrom(PAGE)?.entries ?? []);
  assert.equal(stats.calls, 3);
  assert.equal(stats.errors, 1);
  assert.equal(stats.avgMs, 80);
  assert.equal(stats.p95Ms, 120);
  assert.equal(stats.tokens, 960);
  assert.deepEqual(stats.tools.map((t) => [t.tool, t.calls, t.errors, t.avgMs]), [['ax_explore', 2, 1, 80], ['ax_status', 1, 0, null]]);
  assert.equal(logStats([]).avgMs, null);
});

test('numbers read short', () => {
  assert.equal(compact(950), '950');
  assert.equal(compact(1200), '1.2k');
  assert.equal(compact(25_400), '25k');
  assert.equal(compact(3_400_000), '3.4M');
  assert.equal(duration(840), '840 ms');
  assert.equal(duration(2300), '2.3 s');
  assert.equal(duration(null), '–');
});

test('savings come from the server figure, else from the counterfactual', () => {
  const page = logPageFrom({ entries: [
    { id: 3, at: 3000, tool: 'ax_explore', ok: true, responseTokens: 500, savingsEligible: true, tokensSaved: 4500, counterfactualFiles: 6, counterfactualTokens: 5000, counterfactualExactFiles: 4 },
    { id: 2, at: 2000, tool: 'ax_node', ok: true, responseTokens: 200, savingsEligible: true, counterfactualTokens: 1200, counterfactualFiles: 1 },
    { id: 1, at: 1000, tool: 'ax_logs', ok: true, responseTokens: 900 },
  ] });
  assert.ok(page);
  const [explore, node, logs] = page.entries;
  assert.ok(explore && node && logs);
  assert.equal(savedBy(explore), 4500);
  assert.equal(savedBy(node), 1000);
  assert.equal(savedBy(logs), 0);
  const s = logStats(page.entries);
  assert.equal(s.saved, 5500);
  assert.equal(s.eligibleCalls, 2);
  assert.equal(s.eligibleTokens, 700);
  assert.equal(s.withoutAx, 6200);
  assert.equal(s.filesAvoided, 7);
  assert.equal(s.tools.find((t) => t.tool === 'ax_explore')?.saved, 4500);
  const over = savingsOverTime(page.entries, 2);
  assert.equal(over.length, 2);
  assert.equal(over.reduce((n, b) => n + b.saved, 0), 5500);
  assert.equal(over.reduce((n, b) => n + b.calls, 0), 3);
  assert.deepEqual(savingsOverTime([]), []);
});

const T = 1_795_000_000_000;
const SAVINGS = logPageFrom({ entries: [
  { id: 4, at: T + 4000, tool: 'ax_explore', ok: true, responseTokens: 500, savingsEligible: true, tokensSaved: 4500, counterfactualTokens: 5000 },
  { id: 3, at: T + 3000, tool: 'ax_node', ok: true, responseTokens: 200, savingsEligible: true, counterfactualTokens: 1200 },
  { id: 2, at: T + 2000, tool: 'ax_explore', ok: true, responseTokens: 100, savingsEligible: true, tokensSaved: 900, counterfactualTokens: 1000 },
  { id: 1, at: T + 1000, tool: 'ax_logs', ok: true, responseTokens: 900 },
] })?.entries ?? [];

test('savings per tool, the best call and the running total', () => {
  const per = toolSavings(SAVINGS);
  assert.deepEqual(per.map((t) => [t.tool, t.calls, t.sent, t.withoutAx, t.saved]), [['ax_explore', 2, 600, 6000, 5400], ['ax_node', 1, 200, 1200, 1000]]);
  assert.equal(per[0]?.percent, 90);
  assert.equal(bestSavingCall(SAVINGS)?.entry.id, 4);
  assert.equal(bestSavingCall([]), null);
  const buckets = savingsOverTime(SAVINGS, 2);
  assert.equal(buckets[0]?.end, buckets[1]?.start);
  assert.deepEqual(cumulativeSaved(buckets), [900, 6400]);
});

test('a savings window covers the latest calls or a time span, and says when the log is cut short', () => {
  const latest = savingsWindow(SAVINGS, 'latest-100', T + 5000);
  assert.equal(latest.entries.length, 4);
  assert.equal(latest.from, T + 1000);
  assert.equal(latest.to, T + 4000);
  assert.equal(latest.truncated, false);
  assert.equal(savingsWindow(SAVINGS, 'latest-100', T + 5000, true).truncated, true, 'fewer than 100 loaded while more exist');
  const day = 24 * 3600_000;
  const week = savingsWindow(SAVINGS, 'week', T + 7 * day + 2500);
  assert.deepEqual(week.entries.map((e) => e.id), [4, 3]);
  assert.equal(savingsWindow(SAVINGS, 'week', T + 500 + 7 * day, true).truncated, true, 'the oldest loaded call is newer than the period start');
  assert.equal(savingsWindow([], 'today', 5000).from, null);
});

test('axis ticks are round numbers that reach the top', () => {
  assert.deepEqual(axisTicks(0), [0]);
  assert.deepEqual(axisTicks(100), [0, 50, 100]);
  const t = axisTicks(7300);
  assert.equal(t[0], 0);
  assert.ok((t[t.length - 1] ?? 0) >= 7300);
  assert.ok(t.every((v, i) => i === 0 || v - (t[i - 1] ?? 0) === 2000), String(t));
});

test('only calls that were not in the previous answer have arrived', () => {
  const entries = (...ids: number[]) => ids.map((id) => ({ id }));
  const sorted = (set: ReadonlySet<number>) => [...set].sort((a, b) => a - b);
  assert.deepEqual(sorted(arrivedIds(null, entries(1, 2, 3))), [], 'U1: a first answer marks nothing');
  assert.deepEqual(sorted(arrivedIds(new Set([1, 2, 3]), entries(5, 4, 3, 2, 1))), [4, 5], 'U2');
  assert.deepEqual(sorted(arrivedIds(new Set([1, 2, 3]), entries(3, 2, 1))), [], 'U3: the same answer');
  assert.deepEqual(sorted(arrivedIds(new Set([1, 2, 3]), entries())), [], 'U4: an empty answer');
  assert.deepEqual(sorted(arrivedIds(new Set([4, 5, 6]), entries(3, 2, 1))), [1, 2, 3], 'U5: every row unknown');
});

test('a call an ax part made itself is listed but counted in no total', () => {
  const page = logPageFrom({ entries: [
    { id: 2, at: 1_795_000_002_000, tool: 'ax_sync', ok: true, responseTokens: 400, responseChars: 1600, internal: true },
    { id: 1, at: 1_795_000_001_000, tool: 'ax_explore', ok: true, responseTokens: 100, responseChars: 400, savingsEligible: true, tokensSaved: 900 },
  ] });
  assert.equal(page?.entries[0]?.internal, true);
  assert.equal(page?.entries[1]?.internal, false);
  const stats = logStats(page?.entries ?? []);
  assert.deepEqual(stats.tools.map((t) => t.tool), ['ax_explore']);
});
