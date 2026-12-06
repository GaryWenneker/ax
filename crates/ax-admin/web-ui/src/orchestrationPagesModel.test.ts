import assert from 'node:assert/strict';
import { test } from 'node:test';
import { auditRows, budgetView, eventRows, knownCost, limitsBody, limitsForm, overviewFacts } from './orchestrationPagesModel.ts';

const OVERVIEW = {
  orchestrationEnabled: true,
  killSwitch: false,
  window: { counted: 200, limit: 200, latest: true },
  running: 2, queued: 1, waitingForApproval: 3, workflowApprovals: 1, blocked: 4, recentFailures: 5,
  successRate: 0.75, knownCostUsd: 1.5, runsWithUnknownCost: 2,
  agents: 6, enabledAgents: 4, schedules: 3, activeSchedules: 2,
  readiness: {
    module: { enabled: true },
    service: 'running',
    runtimes: [{ vendor: 'claude', version: '2.1.0', executable: '/usr/bin/claude' }],
    runtimesCheckedAt: 1_700_000_000_000,
  },
  upcoming: [{ schedule: 'nightly', at: 1_700_000_100_000 }],
};

test('scenario 12: every overview figure names the server field it comes from', () => {
  const view = overviewFacts(OVERVIEW);
  const byField = new Map(view.facts.map((fact) => [fact.field, fact.value]));
  assert.equal(byField.get('running'), '2');
  assert.equal(byField.get('queued'), '1');
  assert.equal(byField.get('waitingForApproval'), '3 (1 in workflows)');
  assert.equal(byField.get('blocked'), '4');
  assert.equal(byField.get('recentFailures'), '5');
  assert.equal(byField.get('successRate'), '75%');
  assert.equal(byField.get('knownCostUsd'), '$1.50 + 2 unknown');
  assert.equal(byField.get('enabledAgents'), '4 of 6');
  assert.equal(byField.get('activeSchedules'), '2 of 3');
  for (const fact of view.facts) assert.ok(fact.field && fact.label, JSON.stringify(fact));
  // The window is said: these figures count the latest runs only.
  assert.equal(view.window, 'Run figures count the latest 200 runs (at most 200).');
  assert.deepEqual(view.readiness.map((item) => [item.field, item.ok]), [
    ['readiness.module', true], ['readiness.service', true], ['readiness.runtimes', true], ['killSwitch', true],
  ]);
  assert.match(view.readiness[2]?.detail ?? '', /claude 2\.1\.0/);
  assert.equal(view.upcoming.length, 1);
});

test('a missing figure reads "not reported", never 0; readiness says what is missing', () => {
  const view = overviewFacts({ running: 1, readiness: { module: { enabled: false, reason: 'orchestration.enabled is not set' }, service: 'absent', runtimes: [] }, killSwitch: true });
  const byField = new Map(view.facts.map((fact) => [fact.field, fact.value]));
  assert.equal(byField.get('running'), '1');
  assert.equal(byField.get('queued'), 'not reported');
  assert.equal(byField.get('blocked'), 'not reported');
  assert.equal(byField.get('successRate'), 'no finished run');
  assert.equal(view.window, null);
  const readiness = new Map(view.readiness.map((item) => [item.field, item]));
  assert.equal(readiness.get('readiness.module')?.ok, false);
  assert.match(readiness.get('readiness.module')?.detail ?? '', /orchestration\.enabled is not set/);
  assert.equal(readiness.get('readiness.service')?.ok, false);
  assert.match(readiness.get('readiness.service')?.detail ?? '', /no orchestration service/i);
  assert.equal(readiness.get('readiness.runtimes')?.ok, false);
  assert.equal(readiness.get('killSwitch')?.ok, false);
  assert.equal(view.killSwitch, true);
});

test('U8: cost is known, unknown, or both, never zero for unknown', () => {
  assert.equal(knownCost(1.5, 0), '$1.50');
  assert.equal(knownCost(0, 3), 'unknown (3 runs)');
  assert.equal(knownCost(null, null), 'not reported');
  assert.equal(knownCost(2, 1), '$2.00 + 1 unknown');
  assert.equal(knownCost(0, 0), '$0.00');
});

test('events and audit entries read as rows', () => {
  const events = eventRows({ events: [{ id: 'e1', type: 'git.push', source: 'git', at: 5, correlationId: 'c', causationRun: 'r1', originAgent: 'fixer', depth: 1, payload: { branch: 'main' }, processed: false }] });
  // SPEC-09 G12: the one boolean `processed` became the outcome per schedule, said in words.
  assert.deepEqual(events[0], { id: 'e1', type: 'git.push', source: 'git', at: 5, correlation: 'c', origin: 'fixer (run r1)', causeRun: 'r1', depth: 1, outcome: 'waiting to be handled', payload: '{"branch":"main"}' });
  assert.deepEqual(eventRows({ events: [{ id: 'e2', type: 't', source: 's', at: 1, payload: null, processed: true, depth: 0 }] })[0]?.origin, null);
  assert.deepEqual(eventRows(null), []);
  const audit = auditRows({ entries: [{ id: 7, at: 9, actor: 'key:3', action: 'workflow.delete', subject: 'review', detail: '' }] });
  assert.deepEqual(audit[0], { id: '7', at: 9, actor: 'key:3', action: 'workflow.delete', subject: 'review', detail: null });
  assert.deepEqual(auditRows({ entries: 'nope' }), []);
});

test('U11: the period limits form reads, checks and sends the three limits', () => {
  const form = limitsForm({ maxRunsPerDay: 50, maxCostPerDayUsd: 10 });
  assert.deepEqual(form, { maxRunsPerDay: '50', maxCostPerDayUsd: '10', maxCostPer30DaysUsd: '', perRunDefaultUsd: '' });
  // An empty field is no limit: it is left out.
  assert.deepEqual(limitsBody(form), { body: { maxRunsPerDay: 50, maxCostPerDayUsd: 10 }, problems: [] });
  const bad = limitsBody({ maxRunsPerDay: '2.5', maxCostPerDayUsd: '-1', maxCostPer30DaysUsd: 'ten', perRunDefaultUsd: '' });
  assert.equal(bad.body, null);
  assert.deepEqual(bad.problems, [
    'Runs per day is a whole number of 0 or more.',
    'Cost per day is an amount in dollars of 0 or more.',
    'Cost per 30 days is an amount in dollars of 0 or more.',
  ]);
  assert.deepEqual(limitsBody({ maxRunsPerDay: ' ', maxCostPerDayUsd: '', maxCostPer30DaysUsd: '0.5', perRunDefaultUsd: '' }), { body: { maxCostPer30DaysUsd: 0.5 }, problems: [] });
  assert.deepEqual(limitsForm(null), { maxRunsPerDay: '', maxCostPerDayUsd: '', maxCostPer30DaysUsd: '', perRunDefaultUsd: '' });
});

test('SPEC-11 U1: the per-run default is read, checked and sent with the limits', () => {
  const form = limitsForm({ maxCostPerDayUsd: 10, perRunDefaultUsd: 2 });
  assert.equal(form.perRunDefaultUsd, '2');
  assert.deepEqual(limitsBody(form), { body: { maxCostPerDayUsd: 10, perRunDefaultUsd: 2 }, problems: [] });
  assert.deepEqual(limitsBody({ ...form, perRunDefaultUsd: 'two' }).problems, ['Per-run default is an amount in dollars of 0 or more.']);
});

const REPORT = {
  maxRunsPerDay: 4, maxCostPerDayUsd: 10, perRunDefaultUsd: 2, source: 'project', raw: null, error: null,
  usage: [
    { key: 'maxRunsPerDay', label: 'runs per UTC day', kind: 'hard', unit: 'runs', limit: 4, used: 2, remaining: 2 },
    { key: 'maxCostPerDayUsd', label: 'cost per UTC day', kind: 'hard', unit: 'usd', limit: 10, used: 4, remaining: 6, reservedUsd: 4 },
    { key: 'budget.maxCostUsd', label: 'per-run cost cap (post-hoc)', kind: 'estimate', unit: 'usd', limit: null, used: null, remaining: null, note: 'checked after the run' },
  ],
  agents: [{ id: 'helper', knownCostUsd: 0, runsWithUnknownCost: 2, cost: 'unknown (2 runs)' }],
};

test('SPEC-11 scenario 8: each limit reads with its kind, used and remaining', () => {
  const view = budgetView(REPORT);
  assert.equal(view.source, 'project');
  assert.equal(view.unreadable, null);
  assert.deepEqual(view.usage, [
    { id: 'maxRunsPerDay', limit: 'runs per UTC day', kind: 'hard', used: '2 of 4', remaining: '2' },
    { id: 'maxCostPerDayUsd', limit: 'cost per UTC day', kind: 'hard', used: '$4.00 of $10.00 ($4.00 reserved, cost not reported yet)', remaining: '$6.00' },
    { id: 'budget.maxCostUsd', limit: 'per-run cost cap (post-hoc)', kind: 'estimate', used: 'checked after the run', remaining: '-' },
  ]);
  assert.equal(view.agents[0]?.cost, 'unknown (2 runs)');
  // A figure the server did not send is said, never 0.
  assert.deepEqual(budgetView({ usage: [{ key: 'maxCostPerDayUsd', label: 'cost per UTC day', kind: 'hard', unit: 'usd', limit: 10 }] }).usage[0],
    { id: 'maxCostPerDayUsd', limit: 'cost per UTC day', kind: 'hard', used: 'not reported', remaining: 'not reported' });
  assert.deepEqual(budgetView(null), { source: null, unreadable: null, usage: [], agents: [] });
});

test('SPEC-11 scenario 4: limits that cannot be parsed are shown with their text and error', () => {
  const view = budgetView({ source: 'unreadable', raw: 'not json', error: 'expected value at line 1 column 1', usage: [], agents: [] });
  assert.deepEqual(view.unreadable, { raw: 'not json', error: 'expected value at line 1 column 1' });
});
