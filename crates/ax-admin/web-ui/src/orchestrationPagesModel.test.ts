import assert from 'node:assert/strict';
import { test } from 'node:test';
import { auditRows, budgetView, eventRows, healthRows, knownCost, limitBody, limitForm, limitName, NO_RUNS_FILTER, overviewFacts, removeBody, replayable, runDetailFacts, runsFilterProblem, runsQueryArgs } from './orchestrationPagesModel.ts';
import { runsPageOf } from './orchestrationModel.ts';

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

const HEALTH = {
  checkedAt: 1_700_000_010_000,
  ready: false,
  blockers: ['the kill switch is on: no run starts until it is turned off'],
  module: { enabled: true },
  service: { state: 'running', live: true, owner: 'remote-mcp-1-ab', host: 'remote-mcp', heartbeatAgeMs: 4_000, slots: 4, busy: 1 },
  components: {
    scheduler: { lastOkAt: 1_700_000_007_000, ageMs: 3_000, consecutiveFailures: 0, runs: 9, restarts: 0 },
    workers: { lastOkAt: 1_700_000_000_000, ageMs: 10_000, consecutiveFailures: 3, runs: 2, restarts: 0, lastError: 'claim failed' },
  },
  runtimes: { ready: true, checkedAt: 1_700_000_000_000, found: [{ vendor: 'claude', version: '2.1.0' }] },
  database: { schemaVersion: 17, expectedVersion: 17, busyErrors: 2, walBytes: 2048, incident: null },
  runs: { queueDepth: 7, queued: 5, retrying: 1, pending: 1, active: 2, waitingForApproval: 1, blocked: 3 },
  killSwitch: true,
};

test('SPEC-11 U5: the health card shows each field of the health model with its source field', () => {
  const rows = healthRows({ ...OVERVIEW, health: HEALTH });
  assert.ok(rows);
  const byField = new Map(rows.map((row) => [row.field, row]));
  assert.equal(byField.get('health.ready')?.ok, false);
  assert.match(byField.get('health.ready')?.value ?? '', /kill switch is on/);
  assert.match(byField.get('health.service')?.value ?? '', /running in remote-mcp-1-ab \(remote-mcp\), heartbeat 4 s ago/);
  assert.equal(byField.get('health.service')?.ok, true);
  assert.match(byField.get('health.components.scheduler')?.value ?? '', /last ok 3 s ago/);
  assert.equal(byField.get('health.components.scheduler')?.ok, true);
  assert.match(byField.get('health.components.workers')?.value ?? '', /3 failures in a row: claim failed/);
  assert.equal(byField.get('health.components.workers')?.ok, false);
  assert.equal(byField.get('health.database.schemaVersion')?.value, 'step 17 of 17');
  assert.equal(byField.get('health.database.busyErrors')?.value, '2 since the server started');
  assert.equal(byField.get('health.database.walBytes')?.value, '2.0 KB');
  assert.equal(byField.get('health.database.incident')?.value, 'none recorded');
  assert.equal(byField.get('health.runs.queueDepth')?.value, '7 (5 queued, 1 retrying, 1 pending)');
  assert.match(byField.get('health.runtimes')?.value ?? '', /claude 2\.1\.0/);
  // An incident and an old schema are named, not hidden.
  const bad = healthRows({ health: { ...HEALTH, database: { ...HEALTH.database, schemaVersion: 16, incident: { ok: false, findings: [{ code: 'sql_error' }] } } } });
  const badByField = new Map((bad ?? []).map((row) => [row.field, row]));
  assert.equal(badByField.get('health.database.schemaVersion')?.ok, false);
  assert.equal(badByField.get('health.database.incident')?.ok, false);
  assert.match(badByField.get('health.database.incident')?.value ?? '', /ax db repair/);
  // Without the model (an older server, or the module off) there is no card, and nothing is made up.
  assert.equal(healthRows(OVERVIEW), null);
  const off = healthRows({ health: { ready: false, blockers: ['the module is off: off'], module: { enabled: false }, service: { state: 'not read' }, components: {}, runtimes: null, database: null, runs: null } });
  assert.deepEqual(off?.map((row) => row.field), ['health.ready', 'health.service']);
});

test('SPEC-11 U5: the window names the figures it counts; the others count every run', () => {
  const view = overviewFacts({ ...OVERVIEW, window: { counted: 120, limit: 200, latest: true, fields: ['recentFailures', 'successRate', 'knownCostUsd', 'runsWithUnknownCost'] } });
  assert.equal(view.window, 'Failures, success rate and cost count the latest 120 runs (at most 200); running, queued, waiting and blocked count every run.');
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

test('SPEC-11 U3: a scoped limit is read into the form, checked and sent as limitsSet takes it', () => {
  const stored = { scope: 'agent', target: 'reviewer', period: 'week', maxCostUsd: 20, perRunDefaultUsd: 2, source: 'ax.json' };
  const form = limitForm(stored);
  assert.deepEqual(form, { scope: 'agent', target: 'reviewer', period: 'week', maxRuns: '', maxCostUsd: '20', perRunDefaultUsd: '2' });
  // An empty field is no limit: it is left out.
  assert.deepEqual(limitBody(form), { body: { scope: 'agent', target: 'reviewer', period: 'week', maxCostUsd: 20, perRunDefaultUsd: 2 }, problems: [] });
  // Project and installation limits name no target.
  assert.deepEqual(limitBody({ ...form, scope: 'installation', target: '', maxRuns: '5' }).body,
    { scope: 'installation', period: 'week', maxRuns: 5, maxCostUsd: 20, perRunDefaultUsd: 2 });
  const bad = limitBody({ scope: 'agent', target: ' ', period: 'fortnight', maxRuns: '2.5', maxCostUsd: '-1', perRunDefaultUsd: 'two' });
  assert.equal(bad.body, null);
  assert.deepEqual(bad.problems, [
    'An agent limit names the agent.',
    'The period is a day, a week or a month.',
    'Runs is a whole number above 0.',
    'Cost is an amount in dollars above 0.',
    'Per-run default is an amount in dollars above 0.',
  ]);
  assert.deepEqual(limitBody({ ...form, maxCostUsd: '', perRunDefaultUsd: '' }).problems, ['Set runs, cost or a per-run default.']);
  assert.deepEqual(limitBody({ ...form, maxRuns: '0' }).problems, ['Runs is a whole number above 0.']);
  assert.deepEqual(limitForm(null), { scope: 'project', target: '', period: 'day', maxRuns: '', maxCostUsd: '', perRunDefaultUsd: '' });
});

test('SPEC-11 U3: a limit is removed by its scope, target and period, and named in words', () => {
  const limit = { scope: 'schedule', target: 'nightly', period: 'day', maxRuns: 1, maxCostUsd: null, perRunDefaultUsd: null, source: 'ax.json' };
  assert.deepEqual(removeBody(limit), { scope: 'schedule', target: 'nightly', period: 'day', remove: true });
  assert.deepEqual(removeBody({ ...limit, scope: 'project', target: null }), { scope: 'project', period: 'day', remove: true });
  assert.equal(limitName(limit), 'schedule nightly, per UTC day');
  assert.equal(limitName({ ...limit, scope: 'installation', target: null, period: 'month' }), 'installation, per calendar month (UTC)');
  assert.equal(limitName({ ...limit, scope: 'vendor', target: 'claude', period: 'week' }), 'vendor claude, per ISO week (UTC)');
});

const REPORT = {
  source: 'settings', raw: null, error: null, errors: [],
  limits: [
    { scope: 'agent', target: 'helper', period: 'week', maxCostUsd: 20, source: 'ax.json' },
    { scope: 'project', period: 'day', maxRuns: 4, maxCostUsd: 10, perRunDefaultUsd: 2, source: 'ax.json' },
  ],
  usage: [
    { key: 'maxCostUsd', label: 'agent helper: cost per ISO week (UTC)', scope: 'agent', target: 'helper', period: 'week', kind: 'hard', unit: 'usd', limit: 20, used: 3, remaining: 17 },
    { key: 'maxRuns', label: 'project: runs per UTC day', scope: 'project', period: 'day', kind: 'hard', unit: 'runs', limit: 4, used: 2, remaining: 2 },
    { key: 'maxCostUsd', label: 'project: cost per UTC day', scope: 'project', period: 'day', kind: 'hard', unit: 'usd', limit: 10, used: 4, remaining: 6, reservedUsd: 4 },
    { key: 'budget.maxCostUsd', label: 'per-run cost cap (post-hoc)', kind: 'estimate', unit: 'usd', limit: null, used: null, remaining: null, note: 'checked after the run' },
  ],
  agents: [{ id: 'helper', knownCostUsd: 0, runsWithUnknownCost: 2, cost: 'unknown (2 runs)' }],
};

test('SPEC-11 scenario 8 and 5: each scoped limit reads with its kind, used and remaining', () => {
  const view = budgetView(REPORT);
  assert.equal(view.source, 'settings');
  assert.equal(view.unreadable, null);
  const textOf = ({ id, limit, kind, used, remaining }: { id: string; limit: string; kind: string; used: string; remaining: string }) => ({ id, limit, kind, used, remaining });
  assert.deepEqual(view.usage.map(textOf), [
    { id: 'agent/helper/week/maxCostUsd', limit: 'agent helper: cost per ISO week (UTC)', kind: 'hard', used: '$3.00 of $20.00', remaining: '$17.00' },
    { id: 'project//day/maxRuns', limit: 'project: runs per UTC day', kind: 'hard', used: '2 of 4', remaining: '2' },
    { id: 'project//day/maxCostUsd', limit: 'project: cost per UTC day', kind: 'hard', used: '$4.00 of $10.00 ($4.00 reserved, cost not reported yet)', remaining: '$6.00' },
    { id: 'budget.maxCostUsd', limit: 'per-run cost cap (post-hoc)', kind: 'estimate', used: 'checked after the run', remaining: '—' },
  ]);
  // The figures behind the text, for the bars: used and limit, unit and period.
  assert.deepEqual(view.usage.slice(0, 2).map((row) => [row.usedValue, row.limitValue, row.unit, row.period]), [[3, 20, 'usd', 'week'], [2, 4, 'runs', 'day']]);
  assert.deepEqual(view.limits.map((limit) => [limit.scope, limit.target, limit.period, limit.maxRuns, limit.maxCostUsd, limit.perRunDefaultUsd, limit.source]), [
    ['agent', 'helper', 'week', null, 20, null, 'ax.json'],
    ['project', null, 'day', 4, 10, 2, 'ax.json'],
  ]);
  assert.equal(view.agents[0]?.cost, 'unknown (2 runs)');
  // A figure the server did not send is said, never 0.
  assert.deepEqual(textOf(budgetView({ usage: [{ key: 'maxCostUsd', label: 'project: cost per UTC day', scope: 'project', period: 'day', kind: 'hard', unit: 'usd', limit: 10 }] }).usage[0]!),
    { id: 'project//day/maxCostUsd', limit: 'project: cost per UTC day', kind: 'hard', used: 'not reported', remaining: 'not reported' });
  assert.deepEqual(budgetView(null), { source: null, unreadable: null, errors: [], limits: [], usage: [], agents: [] });
});

test('SPEC-11 scenario 4: limits that cannot be read are shown with their file, text and error', () => {
  const view = budgetView({ source: 'unreadable', raw: '[{"maxRuns":"ten"}]', error: 'invalid type', usage: [], agents: [],
    errors: [{ file: 'ax.json', raw: '[{"maxRuns":"ten"}]', error: 'invalid type' }, { file: 'config.json', raw: '7', error: 'not a list' }] });
  assert.deepEqual(view.unreadable, { raw: '[{"maxRuns":"ten"}]', error: 'invalid type' });
  assert.deepEqual(view.errors, [
    { file: 'ax.json', raw: '[{"maxRuns":"ten"}]', error: 'invalid type' },
    { file: 'config.json', raw: '7', error: 'not a list' },
  ]);
  // An 11-A server sends no file list: the one error is still shown.
  assert.deepEqual(budgetView({ source: 'unreadable', raw: 'not json', error: 'expected value', usage: [], agents: [] }).errors,
    [{ file: 'the stored limits', raw: 'not json', error: 'expected value' }]);
});

test('SPEC-11 U6: the Runs filters are sent to the server; the dates are whole UTC days', () => {
  assert.deepEqual(runsQueryArgs(NO_RUNS_FILTER), {});
  assert.deepEqual(runsQueryArgs({ state: 'failed', trigger: 'schedule', agent: 'writer', vendor: 'claude', from: '2026-10-01', to: '2026-10-03', query: '  disk full ' }), {
    state: 'failed', trigger: 'schedule', id: 'writer', vendor: 'claude',
    from: Date.UTC(2026, 9, 1), to: Date.UTC(2026, 9, 4), query: 'disk full',
  });
  // An empty field is no filter, not an empty value.
  assert.deepEqual(runsQueryArgs({ ...NO_RUNS_FILTER, query: '   ', to: '2026-02-28' }), { to: Date.UTC(2026, 2, 1) });
  assert.equal(runsFilterProblem(NO_RUNS_FILTER), null);
  assert.equal(runsFilterProblem({ ...NO_RUNS_FILTER, from: '2026-10-05', to: '2026-10-01' }), 'The From date is after the To date.');
  assert.equal(runsFilterProblem({ ...NO_RUNS_FILTER, from: '2026-13-01' }), 'From is not a date (YYYY-MM-DD).');
  // A date that cannot be read is not sent at all.
  assert.deepEqual(runsQueryArgs({ ...NO_RUNS_FILTER, from: 'yesterday' }), {});
});

test('SPEC-11 U6: a page of runs carries the cursor of the next page; the last page has none', () => {
  const page = runsPageOf({ runs: [{ id: 'r-1', agentId: 'a', state: 'failed', triggerKind: 'manual', createdAt: 5 }], nextCursor: '5:r-1' });
  assert.equal(page.rows.length, 1);
  assert.equal(page.rows[0]?.id, 'r-1');
  assert.equal(page.nextCursor, '5:r-1');
  assert.equal(runsPageOf({ runs: [], nextCursor: null }).nextCursor, null);
  assert.deepEqual(runsPageOf(null), { rows: [], nextCursor: null, total: null });
  assert.equal(runsPageOf({ runs: [], nextCursor: null, total: 12_000 }).total, 12_000, 'a window carries the total it scrolls over');
});

test('SPEC-11 U6: the run detail shows revision, runtime, model, trigger, blocking reason, snapshot and cost with its kind', () => {
  const facts = runDetailFacts({
    run: { agentVersion: 3, vendor: 'claude', model: 'sonnet', triggerKind: 'schedule', triggerRef: 'nightly@5', costUsd: 0.25, costKind: 'reported', attempt: 2 },
    blockingReason: 'the agent requires approval',
    snapshot: { hash: 'abc123', manifestId: 'm-1' },
  });
  const byField = new Map(facts.map((fact) => [fact.field, fact.value]));
  assert.equal(byField.get('run.agentVersion'), 'v3');
  assert.equal(byField.get('run.vendor'), 'claude');
  assert.equal(byField.get('run.model'), 'sonnet');
  assert.equal(byField.get('run.trigger'), 'schedule (nightly@5)');
  assert.equal(byField.get('run.cost'), '$0.25 (reported)');
  assert.equal(byField.get('blockingReason'), 'the agent requires approval');
  assert.equal(byField.get('snapshot'), 'abc123 (manifest m-1)');
  assert.equal(byField.get('run.attempt'), '2');
  // What the server did not send or does not know is said, never blank or $0.00.
  const bare = new Map(runDetailFacts({ run: { triggerKind: 'manual', costKind: 'unknown' }, blockingReason: null, snapshot: null }).map((fact) => [fact.field, fact.value]));
  assert.equal(bare.get('run.agentVersion'), 'unknown');
  assert.equal(bare.get('run.model'), "the runtime's default");
  assert.equal(bare.get('run.cost'), 'unknown');
  assert.equal(bare.get('blockingReason'), 'none');
  assert.equal(bare.get('snapshot'), 'none');
  assert.deepEqual(runDetailFacts(null), []);
});

test('SPEC-11 U6: Replay is offered for a finished run with a snapshot only', () => {
  assert.equal(replayable('completed', { hash: 'h' }), true);
  assert.equal(replayable('failed', { hash: 'h' }), true);
  assert.equal(replayable('running', { hash: 'h' }), false);
  assert.equal(replayable('completed', null), false);
});
