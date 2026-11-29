import assert from 'node:assert/strict';
import { test } from 'node:test';
import { adviceFrom, budgetDraftFrom, budgetDraftProblem, budgetFrom, budgetSetArgs, economicsFrom, money } from './usageModel.ts';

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
