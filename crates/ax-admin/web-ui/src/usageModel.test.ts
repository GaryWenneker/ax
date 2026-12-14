import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  adviceFrom, budgetDraftFrom, budgetDraftProblem, budgetFrom, budgetResetArgs, budgetSetArgs, economicsFrom, hasMonthUsage, hasSessionUse, meterReading, money,
  IMPORT_NOW_ARGS, chartSeries, seriesOfRow, OTHER_SERIES, seriesValues, agentName, importFrom, monthSavingsFrom, monthUsageFrom, noSavingsReason, overBudgetUsd, sourceFinding,
  apiValueMultiple, budgetMoney, callSummaryFrom, groupLabel, inputUsdPerToken, savingShares, toolGroups, inBudgetCurrency, percentOf, summaryArgs,
} from './usageModel.ts';

test('the budget takes its numbers from the report text', () => {
  const b = budgetFrom(
    { decision: 'deny', enforced: false, note: 'Ax did not block a provider API call.' },
    'AX BUDGET HARD LIMIT\n\n1977% of monthly budget consumed.\nBudget: €60.00\n\nAx has not blocked a provider call.',
  );
  assert.ok(b);
  assert.equal(b.decision, 'deny');
  assert.equal(b.enforced, false);
  assert.equal(b.percentUsed, 1977);
  assert.equal(b.amount, '€60.00');
  assert.equal(budgetFrom({ decision: 'allow' }, '')?.percentUsed, null);
  assert.equal(budgetFrom(null, ''), null);
});

test('session economics sorts tool output and tolerates missing fields', () => {
  const e = economicsFrom({ report: { session_id: 's1', turns: 4, input_tokens: 1000, output_tokens: 200, cached_input_tokens: 600, models: ['claude-x', { model: 'gpt-y' }], currency: 'EUR', estimated_model_cost: 0.42, largest_tool: 'rg', tool_output_tokens: { read: 10, rg: 500 } } });
  assert.ok(e);
  assert.deepEqual(e.toolOutput.map((t) => t.tool), ['rg', 'read']);
  assert.deepEqual(e.models, ['claude-x', 'gpt-y']);
  assert.equal(e.estimatedCost, 0.42);
  assert.equal(economicsFrom({}), null);
});

test('advice is ordered by calls', () => {
  const a = adviceFrom({ report: { items: [{ label: 'ax_explore', calls: 10, tokens: 5, alternative: 'ax_explore', estimated_reduction_percent: 0 }, { label: 'ax_node', calls: 20 }, { calls: 3 }], total_estimated_avoidable_tokens: 77 } });
  assert.ok(a);
  assert.deepEqual(a.items.map((i) => i.label), ['ax_node', 'ax_explore']);
  assert.equal(a.avoidableTokens, 77);
  assert.equal(adviceFrom({ report: {} }), null);
});

test('money uses the report currency', () => {
  assert.match(money(12.4, 'EUR'), /12[.,]40/);
  assert.equal(money(null, 'EUR'), '–');
  assert.equal(money(1, 'NOT-A-CODE'), '1.00 NOT-A-CODE');
});

test('the budget reads stored settings and month figures when the server sends them', () => {
  const b = budgetFrom(
    { decision: 'allow', settings: { enabled: true, monthly: 60, currency: 'EUR', usdPerEur: 1.1, workingDays: 21 }, month: { spentUsd: 12, projectedUsd: 30, budgetUsd: 66, usagePercent: 18.2, fxKnown: true } },
    'AX BUDGET\n\nWithin the configured budget.',
  );
  assert.ok(b?.settings && b.month);
  assert.equal(b.settings.currency, 'EUR');
  assert.equal(b.percentUsed, 18.2);
  assert.match(b.amount, /60[.,]00/);
  assert.equal(budgetFrom({ decision: 'allow', settings: { monthly: 5 } }, '')?.settings, null, 'no enabled flag: an older server');
});

test('the budget form checks its input and builds the set call', () => {
  const draft = budgetDraftFrom(null);
  assert.equal(draft.enabled, true);
  assert.equal(draft.workingDays, '22');
  assert.match(budgetDraftProblem(draft) ?? '', /monthly amount/);
  assert.match(budgetDraftProblem({ ...draft, monthly: '-3' }) ?? '', /above zero/);
  assert.match(budgetDraftProblem({ ...draft, monthly: '50', currency: 'EUR' }) ?? '', /USD per 1 EUR/);
  assert.match(budgetDraftProblem({ ...draft, monthly: '50', workingDays: '30' }) ?? '', /Working days/);
  assert.equal(budgetDraftProblem({ ...draft, monthly: '49,5', currency: 'EUR', usdPerEur: '1.08' }), null);
  assert.deepEqual(budgetSetArgs({ ...draft, monthly: '49,5', currency: 'EUR', usdPerEur: '1.08' }), { action: 'set', enabled: true, monthly: 49.5, currency: 'EUR', billing: 'api', workingDays: 22, usdPerEur: 1.08 });
  assert.equal(budgetDraftProblem({ ...draft, enabled: false }), null, 'switching off needs no amount');
  assert.deepEqual(budgetSetArgs({ ...draft, enabled: false }), { action: 'set', enabled: false, billing: 'api' });
  const back = budgetDraftFrom({ enabled: true, monthly: 75, currency: 'USD', usdPerEur: null, billing: 'api', workingDays: 20 });
  assert.equal(back.monthly, '75');
  assert.equal(back.workingDays, '20');
});

test('the budget reads the reset moment and the spend before it', () => {
  const b = budgetFrom(
    { decision: 'allow', settings: { enabled: true, monthly: 180, currency: 'EUR', usdPerEur: 1.08, workingDays: 22, resetAt: 1795000000000 }, month: { spentUsd: 4, projectedUsd: 16, budgetUsd: 194.4, remainingUsd: 190.4, usagePercent: 2.06, fxKnown: true, resetAt: 1795000000000, spentBeforeResetUsd: 2340.5 } },
    'AX BUDGET\n\nWithin the configured budget.',
  );
  assert.ok(b?.settings && b.month);
  assert.equal(b.settings.resetAt, 1795000000000);
  assert.equal(b.month.resetAt, 1795000000000);
  assert.equal(b.month.spentBeforeResetUsd, 2340.5);
  assert.equal(b.percentUsed, 2.06);
  const old = budgetFrom({ decision: 'allow', settings: { enabled: true, monthly: 5 }, month: { spentUsd: 1 } }, '');
  assert.equal(old?.settings?.resetAt, null, 'an older server sends no reset');
  assert.equal(old?.month?.resetAt, null);
  assert.equal(old?.month?.spentBeforeResetUsd, 0);
});

test('the reset call and its undo', () => {
  assert.deepEqual(budgetResetArgs(false), { action: 'reset' });
  assert.deepEqual(budgetResetArgs(true), { action: 'reset', undo: true });
});

test('the meter warms up to the budget and shows the multiple far above it', () => {
  assert.deepEqual(meterReading(42.4), { ring: 42.4, value: '42%', label: 'used', tone: 'ok', spoken: '42 percent used' });
  assert.equal(meterReading(79.9).tone, 'ok');
  assert.equal(meterReading(80).tone, 'warn');
  assert.equal(meterReading(99.9).tone, 'warn');
  assert.deepEqual(meterReading(100), { ring: 100, value: '100%', label: 'used', tone: 'danger', spoken: '100 percent used' });
  assert.deepEqual(meterReading(199.4), { ring: 100, value: '199%', label: 'used', tone: 'danger', spoken: '199 percent used' });
  assert.deepEqual(meterReading(200), { ring: 100, value: '2x', label: 'the budget', tone: 'danger', spoken: '200 percent used, 2 times the budget' });
  assert.equal(meterReading(257).value, '2.5x', 'rounded down, never up');
  assert.equal(meterReading(999).value, '9.9x');
  assert.equal(meterReading(1000).value, '10x');
  assert.deepEqual(meterReading(1204), { ring: 100, value: '12x', label: 'the budget', tone: 'danger', spoken: '1204 percent used, 12 times the budget' });
  assert.equal(meterReading(1299).value, '12x');
  assert.deepEqual(meterReading(-5), { ring: 0, value: '-5%', label: 'used', tone: 'ok', spoken: '-5 percent used' });
});

test('over budget is the amount past the budget, or null', () => {
  assert.equal(overBudgetUsd(-1987.25), 1987.25);
  assert.equal(overBudgetUsd(0), null);
  assert.equal(overBudgetUsd(12), null);
  assert.equal(overBudgetUsd(null), null);
});

test('month usage reads counts, cost and the per-model split', () => {
  const u = monthUsageFrom({
    report: {},
    usage: {
      period: 'month_to_date', from: '2026-11-01', to: '2026-11-29', events: 14135, pricedEvents: 11022, unpricedEvents: 3113, sessionsMerged: 2,
      currency: 'EUR', cost: 3753.65, costUsd: 4053.94,
      tokens: { input: 29181, output: 13587462, cacheRead: 5118383401, cacheWrite: null },
      models: [{ model: 'small', cost: 1, unpricedEvents: 0 }, { model: 'big', cost: 9, unpricedEvents: 2 }, { cost: 3 }],
      agents: [{ agent: 'claude', cost: 10 }],
    },
  });
  assert.ok(u);
  assert.equal(u.events, 14135);
  assert.equal(u.pricedEvents, 11022);
  assert.equal(u.unpricedEvents, 3113);
  assert.equal(u.sessionsMerged, 2);
  assert.equal(u.currency, 'EUR');
  assert.equal(u.cost, 3753.65);
  assert.deepEqual(u.tokens, { input: 29181, output: 13587462, cacheRead: 5118383401, cacheWrite: null });
  assert.equal(u.totalTokens, 29181 + 13587462 + 5118383401);
  assert.deepEqual(u.models, [{ model: 'big', cost: 9, unpricedEvents: 2 }, { model: 'small', cost: 1, unpricedEvents: 0 }]);
  assert.deepEqual(u.agents, [{ agent: 'claude', cost: 10 }]);
  assert.equal(u.from, '2026-11-01');
  assert.equal(hasMonthUsage(u), true);
  assert.equal(monthUsageFrom({ report: {} }), null, 'an older server sends no usage');
  assert.equal(monthUsageFrom({ usage: null, usageError: 'locked' }), null);
});

test('month usage with nothing recorded is empty', () => {
  const empty = monthUsageFrom({ usage: { events: 0, pricedEvents: 0, unpricedEvents: 0, sessionsMerged: 0, currency: 'USD', cost: 0, tokens: {}, models: [], agents: [] } });
  assert.ok(empty);
  assert.equal(hasMonthUsage(empty), false);
  assert.equal(empty.totalTokens, 0);
  assert.equal(hasMonthUsage(null), false);
  assert.equal(hasMonthUsage({ ...empty, sessionsMerged: 1 }), true, 'imported sessions count as use');
  assert.equal(hasMonthUsage({ ...empty, cost: 0.5 }), true);
  assert.equal(hasMonthUsage({ ...empty, events: 1 }), true);
});

test('a session has use when it has turns or tokens', () => {
  const none = economicsFrom({ report: { session_id: 's', turns: 0, input_tokens: 0, output_tokens: 0 } });
  assert.equal(hasSessionUse(none), false);
  assert.equal(hasSessionUse(null), false);
  assert.equal(hasSessionUse(economicsFrom({ report: { turns: 1 } })), true);
  assert.equal(hasSessionUse(economicsFrom({ report: { turns: 0, output_tokens: 5 } })), true);
  assert.equal(hasSessionUse(economicsFrom({ report: { turns: 0, input_tokens: 5 } })), true);
});

test('advice carries its rule and sentence, and what can be avoided leads', () => {
  const a = adviceFrom({ report: { items: [
    { label: 'read', alternative: 'ax_node', calls: 2442, tokens: 0, estimated_reduction_percent: 0, source: 'read-guard', rule: 'indexed-read', advice: 'Use ax_node.', avoidable_tokens: 0, measured: false },
    { label: 'ax_explore', alternative: 'a narrower query', calls: 2, tokens: 7500, estimated_reduction_percent: 46.7, source: 'call-log', rule: 'large-answer', advice: 'Narrow the query.', avoidable_tokens: 3500, measured: true },
    { label: 'b', calls: 5, tokens: 10, avoidable_tokens: 3500 },
    { label: 'a', calls: 5, tokens: 10, avoidable_tokens: 3500 },
  ], total_estimated_avoidable_tokens: 10500 } });
  assert.ok(a);
  assert.deepEqual(a.items.map((i) => i.label), ['a', 'b', 'ax_explore', 'read']);
  const [, , explore, read] = a.items;
  assert.deepEqual(explore, { label: 'ax_explore', alternative: 'a narrower query', calls: 2, tokens: 7500, reductionPercent: 46.7, source: 'call-log', rule: 'large-answer', advice: 'Narrow the query.', avoidableTokens: 3500, measured: true });
  assert.equal(read?.measured, false);
  assert.equal(read?.source, 'read-guard');
  assert.equal(a.items[0]?.measured, true, 'an older item with tokens counts as measured');
  assert.equal(a.avoidableTokens, 10500);
  const old = adviceFrom({ report: { items: [{ label: 'x', calls: 1, tokens: 0 }] } });
  assert.equal(old?.items[0]?.measured, false, 'no tokens and no flag: not measured');
  assert.equal(old?.items[0]?.source, '');
});

test('the multiple keeps whole tenths exact', () => {
  for (let tenths = 20; tenths < 100; tenths += 1) {
    const expected = tenths % 10 === 0 ? `${tenths / 10}x` : `${Math.floor(tenths / 10)}.${tenths % 10}x`;
    assert.equal(meterReading(tenths * 10).value, expected, `${tenths * 10}%`);
    assert.equal(meterReading(tenths * 10 + 9.99).value, expected, `${tenths * 10 + 9.99}%`);
  }
});

// A7, N6
test('the transcript import of ax_cost is read with its folders', () => {
  const status = importFrom({
    import: {
      state: 'done',
      at: 1_700_000_000_000,
      sources: [
        { agent: 'claude', dir: 'C:\\Users\\me\\.claude\\projects', exists: true, transcripts: 4, imported: 1 },
        { agent: 'cursor', dir: 'C:\\Users\\me\\.cursor\\projects', exists: false, transcripts: 0, imported: 0 },
        { dir: 'no agent' },
      ],
    },
  });
  assert.deepEqual(status, {
    state: 'done',
    at: 1_700_000_000_000,
    error: '',
    sources: [
      { agent: 'claude', dir: 'C:\\Users\\me\\.claude\\projects', exists: true, transcripts: 4, imported: 1 },
      { agent: 'cursor', dir: 'C:\\Users\\me\\.cursor\\projects', exists: false, transcripts: 0, imported: 0 },
    ],
  });
  assert.equal(importFrom({ usage: {} }), null, 'an older server sends no import');
  assert.equal(importFrom({ import: { state: 'running', at: null, sources: [] } })?.state, 'running');
  const failed = importFrom({ import: { state: 'failed', at: 5, sources: [], error: 'disk full' } });
  assert.equal(failed?.state, 'failed');
  assert.equal(failed?.error, 'disk full');
  assert.equal(importFrom({ import: { state: 'odd' } })?.state, 'done');
  assert.deepEqual(IMPORT_NOW_ARGS, { import: true });
});

// C3
test('a transcript folder says in words what it held', () => {
  const base = { agent: 'claude', dir: '/home/me/.claude/projects', exists: true, transcripts: 0, imported: 0 };
  assert.equal(sourceFinding({ ...base, dir: '' }), 'the home folder of this machine is unknown');
  assert.equal(sourceFinding({ ...base, exists: false }), 'folder not found');
  assert.equal(sourceFinding(base), 'no transcripts in it');
  assert.equal(sourceFinding({ ...base, transcripts: 1 }), '1 transcript, all read before');
  assert.equal(sourceFinding({ ...base, transcripts: 1200, imported: 3 }), '1,200 transcripts, 3 new or changed');
  assert.equal(agentName('claude'), 'Claude Code');
  assert.equal(agentName('cursor'), 'Cursor');
  assert.equal(agentName('copilot'), 'GitHub Copilot CLI');
  assert.equal(agentName('codex'), 'codex');
});

// B1, C2
test('this month\'s savings are read, and zero savings get a reason', () => {
  const savings = monthSavingsFrom({
    savings: {
      calls: 57, graphCalls: 0, callsWithSavings: 0, cliCalls: 57, tokensSaved: 0, withoutAxTokens: 0, sentTokens: 0,
      costSavedUsd: 0, referenceModel: 'claude-sonnet', topTools: [{ tool: 'ax_preflight', calls: 54 }, { tool: 'ax_status', calls: 3 }, { calls: 1 }],
    },
  });
  assert.equal(savings?.calls, 57);
  assert.equal(savings?.cliCalls, 57);
  assert.equal(savings?.referenceModel, 'claude-sonnet');
  assert.deepEqual(savings?.topTools, [{ tool: 'ax_preflight', calls: 54 }, { tool: 'ax_status', calls: 3 }]);
  assert.equal(noSavingsReason(savings), '57 calls this month: ax_preflight (54), ax_status (3). None asked the graph, so nothing was saved.');

  assert.equal(monthSavingsFrom({ usage: {} }), null, 'an older server sends no savings');
  assert.equal(monthSavingsFrom({ savings: null }), null, 'a call log that could not be read');
  assert.equal(noSavingsReason(null), null);

  const none = monthSavingsFrom({ savings: {} });
  assert.equal(noSavingsReason(none), 'No call to ax was recorded for this project this month.');
  const one = monthSavingsFrom({ savings: { calls: 1, topTools: [] } });
  assert.equal(noSavingsReason(one), '1 call this month. None asked the graph, so nothing was saved.');
  const graphNoGain = monthSavingsFrom({ savings: { calls: 1200, graphCalls: 2, tokensSaved: 0 } });
  assert.equal(noSavingsReason(graphNoGain), '1,200 calls this month, 2 of them graph answers, but none was smaller than the files it replaced.');
  const saved = monthSavingsFrom({ savings: { calls: 5, graphCalls: 2, tokensSaved: 1000, costSavedUsd: 0.003 } });
  assert.equal(noSavingsReason(saved), null);
  assert.equal(saved?.costSavedUsd, 0.003);
});

test('a euro budget converts every USD amount with its own rate; without one it stays in USD', () => {
  const eur = { enabled: true, monthly: 180, currency: 'EUR' as const, usdPerEur: 1.08, billing: 'api' as const, workingDays: 22 };
  assert.deepEqual(inBudgetCurrency(108, eur), { value: 100, currency: 'EUR' });
  assert.deepEqual(inBudgetCurrency(108, { ...eur, usdPerEur: null }), { value: 108, currency: 'USD' });
  assert.deepEqual(inBudgetCurrency(5, null), { value: 5, currency: 'USD' });
  assert.equal(budgetMoney(null, eur), money(null, 'USD'));
  assert.equal(budgetMoney(216, eur), money(200, 'EUR'));
});

test('on a subscription the API budget share is still shown, and billing round-trips through the editor', () => {
  const structured = {
    decision: 'allow',
    settings: { enabled: true, monthly: 180, currency: 'EUR', usdPerEur: 1.08, billing: 'subscription', workingDays: 22 },
    month: { spentUsd: 892.11, projectedUsd: 1900, budgetUsd: 194.4, remainingUsd: -697.71, usagePercent: 459, workingDays: 22, elapsedWorkingDays: 9, fxKnown: true, resetAt: null, spentBeforeResetUsd: 0 },
  };
  const b = budgetFrom(structured, '');
  assert.equal(b?.settings?.billing, 'subscription');
  assert.equal(b?.percentUsed, 459, 'the API budget stays visible next to the plan');
  const api = budgetFrom({ ...structured, settings: { ...structured.settings, billing: undefined } }, '');
  assert.equal(api?.settings?.billing, 'api');
  assert.equal(api?.percentUsed, 459);
  const draft = budgetDraftFrom(b?.settings ?? null);
  assert.equal(draft.billing, 'subscription');
  assert.equal(budgetSetArgs(draft).billing, 'subscription');
  assert.equal(budgetSetArgs({ ...draft, enabled: false }).billing, 'subscription');
});

test('the period summary is read as ax totalled it, with percent per tool', () => {
  const s = callSummaryFrom({
    summary: {
      calls: 5, errors: 1, internalCalls: 2, from: 1000, to: 5000, tokens: 8636, saved: 175154, withoutAx: 182882, sent: 7736,
      countingCalls: 4, savingCalls: 3, filesAvoided: 21, savedPerCall: 43789, medianSaved: 61951,
      best: { id: 1, tool: 'ax_explore', at: 1000, saved: 86421, files: 8 },
      perTool: [{ tool: 'ax_explore', calls: 2, sent: 5555, withoutAx: 118758, saved: 113203 }, { tool: 'ax_search', calls: 1, sent: 8, withoutAx: 0, saved: 0 }],
      busiest: [{ tool: 'ax_explore', calls: 2, errors: 0, tokens: 5555, saved: 113203 }],
      timeline: [{ start: 1000, end: 3001, saved: 113203, sent: 5555, calls: 2 }],
    },
  });
  assert.ok(s);
  assert.equal(s.saved, 175154);
  assert.equal(s.best?.tool, 'ax_explore');
  assert.equal(Math.round(s.perTool[0]?.percent ?? 0), 95);
  assert.equal(s.perTool[1]?.percent, 0);
  assert.equal(percentOf(s.savingCalls, s.calls), 60);
  assert.equal(percentOf(1, 0), 0);
  // An older ax answers a page of the log, not a summary.
  assert.equal(callSummaryFrom({ entries: [] }), null);
});

test('periods ask ax for every call since a time, or for the latest calls', () => {
  const now = new Date(2026, 11, 12, 12, 30).getTime();
  assert.deepEqual(summaryArgs('latest-500', now), { summary: { latest: 500, buckets: 24 } });
  assert.deepEqual(summaryArgs('today', now), { summary: { since: new Date(2026, 11, 12).getTime(), buckets: 24 } });
  assert.deepEqual(summaryArgs('week', now), { summary: { since: now - 7 * 24 * 3600_000, buckets: 28 } });
  assert.deepEqual(summaryArgs('latest-5000', now), { summary: { latest: 5000, buckets: 48 } });
  assert.deepEqual(summaryArgs('this-month', now), { summary: { since: new Date(2026, 11, 1).getTime(), buckets: 30 } });
  assert.deepEqual(summaryArgs('this-year', now), { summary: { since: new Date(2026, 0, 1).getTime(), buckets: 52 } });
  assert.deepEqual(summaryArgs('all', now), { summary: { since: 0, buckets: 60 } });
  assert.deepEqual(
    summaryArgs('custom', now, { from: '2026-11-01', to: '2026-11-30' }),
    { summary: { since: new Date(2026, 10, 1).getTime(), until: new Date(2026, 11, 1).getTime(), buckets: 30 } },
    'a custom range runs through the end of its last day',
  );
  assert.deepEqual(summaryArgs('custom', now, { from: '2026-12-05', to: '2026-12-01' }), { summary: { since: now - 7 * 24 * 3600_000, buckets: 28 } }, 'a reversed range falls back to 7 days');
});

test('a plan found on the machine is read with where billing came from', () => {
  const b = budgetFrom({
    decision: 'allow',
    settings: {
      enabled: true, monthly: 60, currency: 'EUR', usdPerEur: 1.08, billing: 'subscription', workingDays: 22,
      billingSource: 'detected', plan: { vendor: 'claude', name: 'Claude Max 20x', monthlyUsd: 200, source: '~/.claude.json' },
    },
    month: { spentUsd: 1708, projectedUsd: 3000, budgetUsd: 64.8, remainingUsd: -1643, usagePercent: 2636, workingDays: 22, elapsedWorkingDays: 9, fxKnown: true, resetAt: null, spentBeforeResetUsd: 0 },
  }, '');
  assert.equal(b?.settings?.billingSource, 'detected');
  assert.equal(b?.settings?.plan?.name, 'Claude Max 20x');
  assert.equal(b?.percentUsed, 2636, 'the API budget share stays next to the plan');
  assert.equal(apiValueMultiple(1708, b?.settings?.plan ?? null), 8.54);
  const old = budgetFrom({ decision: 'allow', settings: { enabled: true, monthly: 60, currency: 'USD', billing: 'api', workingDays: 22 } }, '');
  assert.equal(old?.settings?.plan, null);
  assert.equal(old?.settings?.billingSource, 'configured');
});

test('the API value is a multiple of the plan price only with a price and spend', () => {
  const plan = { vendor: 'claude', name: 'Claude Team', monthlyUsd: null, source: '' };
  assert.equal(apiValueMultiple(100, plan), null);
  assert.equal(apiValueMultiple(0, { ...plan, monthlyUsd: 20 }), null);
  assert.equal(apiValueMultiple(100, null), null);
  assert.equal(apiValueMultiple(50, { ...plan, monthlyUsd: 20 }), 2.5);
  assert.equal(apiValueMultiple(0.1, { ...plan, monthlyUsd: 200 }), null, 'too small to show as a multiple');
});

test('the savings breakdowns are read with readable names, and an older ax gives none', () => {
  const s = callSummaryFrom({ summary: {
    calls: 3, saved: 300, withoutAx: 400, sent: 100, countingCalls: 3,
    perTool: [{ tool: 'ax_node', calls: 3, sent: 100, withoutAx: 400, saved: 300 }],
    byKind: [{ key: 'files', calls: 2, sent: 60, withoutAx: 300, saved: 240 }, { key: 'cache', calls: 1, sent: 40, withoutAx: 100, saved: 60 }],
    byTransport: [{ key: 'mcp', calls: 3, sent: 100, withoutAx: 400, saved: 300 }],
    byAgent: [{ key: 'unknown', calls: 3, sent: 100, withoutAx: 400, saved: 300 }],
    bySession: [{ key: 's1', label: 'Fix budget', calls: 3, sent: 100, withoutAx: 400, saved: 300 }],
    flow: { inboundSent: 100, inboundWithoutAx: 400, outboundRequest: 12, outboundKnownCalls: 1 },
  } });
  assert.equal(s?.byKind[0]?.label, 'Files not read');
  assert.equal(s?.byKind[0]?.percent, 80);
  assert.equal(s?.byKind[1]?.label, 'Repeated call, from the chat cache');
  assert.equal(s?.byTransport[0]?.label, 'MCP');
  assert.equal(s?.byAgent[0]?.label, 'Unknown (call without a session)');
  assert.equal(s?.bySession[0]?.label, 'Fix budget');
  assert.deepEqual(s?.flow, { inboundSent: 100, inboundWithoutAx: 400, outboundRequest: 12, outboundKnownCalls: 1 });
  assert.equal(toolGroups(s?.perTool ?? [])[0]?.label, 'ax_node');
  const old = callSummaryFrom({ summary: { calls: 1 } });
  assert.deepEqual(old?.byKind, []);
  assert.equal(old?.flow, null);
  assert.equal(groupLabel('copilot', ''), 'copilot');
});

test('the savings tile prices tokens at the reference input rate and splits the saving by kind', () => {
  const month = { calls: 1, graphCalls: 1, callsWithSavings: 1, cliCalls: 0, tokensSaved: 1_000_000, withoutAxTokens: 1_100_000, sentTokens: 100_000, costSavedUsd: 3, referenceModel: 'claude-sonnet', topTools: [] };
  assert.equal(inputUsdPerToken(month), 0.000003);
  assert.equal(inputUsdPerToken({ ...month, tokensSaved: 0 }), null);
  assert.equal(inputUsdPerToken(null), null);
  const groups = [
    { key: 'files', label: 'Files not read', calls: 2, sent: 1, withoutAx: 9, saved: 75, percent: 0 },
    { key: 'cache', label: 'Cache', calls: 1, sent: 1, withoutAx: 9, saved: 25, percent: 0 },
    { key: 'answer', label: 'Smaller', calls: 1, sent: 1, withoutAx: 1, saved: 0, percent: 0 },
  ];
  assert.deepEqual(savingShares(groups, 100).map((x) => [x.key, x.percent]), [['files', 75], ['cache', 25]]);
  assert.deepEqual(savingShares(groups, 0), []);
});

test('the chart splits each slice\'s saved tokens, biggest series first, the rest as Other', () => {
  const s = callSummaryFrom({ summary: { calls: 2, timeline: [
    { start: 0, end: 1, saved: 100, sent: 5, calls: 1, savedByKind: { files: 70, cache: 30 }, savedByTool: { ax_explore: 60, ax_node: 25, ax_search: 15 }, savedByAgent: {}, savedByTransport: { mcp: 100 } },
    { start: 1, end: 2, saved: 50, sent: 5, calls: 1, savedByKind: { files: 50 }, savedByTool: { ax_explore: 50 }, savedByAgent: {}, savedByTransport: { cli: 50 } },
  ] } })!;
  const kind = chartSeries(s.timeline, 'kind');
  assert.deepEqual(kind.map((x) => [x.key, x.total]), [['files', 120], ['cache', 30]]);
  assert.equal(kind[0]!.label, 'Files not read');
  assert.deepEqual(seriesValues(s.timeline[0]!, 'kind', kind), [70, 30]);
  const tool = chartSeries(s.timeline, 'tool', 2);
  assert.deepEqual(tool.map((x) => x.label), ['ax_explore', 'Other']);
  assert.deepEqual(seriesValues(s.timeline[0]!, 'tool', tool), [60, 40]);
  assert.deepEqual(chartSeries(s.timeline, 'agent'), []);
});

test('a breakdown row links to its chart series, or to Other, only on the same split', () => {
  const series = [{ key: 'crates/ax-mcp', label: 'crates/ax-mcp', total: 9 }, { key: OTHER_SERIES, label: 'Other', total: 2 }];
  assert.equal(seriesOfRow('crates/ax-mcp', series, true), 'crates/ax-mcp');
  assert.equal(seriesOfRow('crates/ax-tia', series, true), OTHER_SERIES);
  assert.equal(seriesOfRow('crates/ax-mcp', series, false), null);
  assert.equal(seriesOfRow('crates/ax-tia', series.slice(0, 1), true), null);
  assert.equal(seriesOfRow('x', [], true), null);
});
