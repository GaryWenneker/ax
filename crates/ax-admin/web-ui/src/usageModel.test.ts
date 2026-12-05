import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  adviceFrom, budgetDraftFrom, budgetDraftProblem, budgetFrom, budgetResetArgs, budgetSetArgs, economicsFrom, hasMonthUsage, hasSessionUse, meterReading, money,
  monthUsageFrom, overBudgetUsd,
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
  assert.deepEqual(budgetSetArgs({ ...draft, monthly: '49,5', currency: 'EUR', usdPerEur: '1.08' }), { action: 'set', enabled: true, monthly: 49.5, currency: 'EUR', workingDays: 22, usdPerEur: 1.08 });
  assert.equal(budgetDraftProblem({ ...draft, enabled: false }), null, 'switching off needs no amount');
  assert.deepEqual(budgetSetArgs({ ...draft, enabled: false }), { action: 'set', enabled: false });
  const back = budgetDraftFrom({ enabled: true, monthly: 75, currency: 'USD', usdPerEur: null, workingDays: 20 });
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
