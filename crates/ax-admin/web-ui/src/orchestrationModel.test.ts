import assert from 'node:assert/strict';
import { test } from 'node:test';
import { agentRows, capabilityLabel, cost, describeTrigger, percent, runRows, scheduleRows, sortRows, stateTone, vendorRows, workflowRunRows } from './orchestrationModel.ts';

test('rows sort by a column in both directions with empty cells last', () => {
  const rows = [{ id: 'b', n: 2 }, { id: 'a', n: null }, { id: 'c', n: 10 }];
  assert.deepEqual(sortRows(rows, 'n', false).map((r) => r.id), ['b', 'c', 'a']);
  assert.deepEqual(sortRows(rows, 'n', true).map((r) => r.id), ['c', 'b', 'a']);
  assert.deepEqual(sortRows(rows, 'id', true).map((r) => r.id), ['c', 'b', 'a']);
});

test('unknown cost is said and never shown as zero', () => {
  assert.equal(cost(null), 'unknown');
  assert.equal(cost(0), '$0.00');
  assert.equal(cost(1.5, 'estimated'), '$1.50 (estimated)');
  assert.equal(percent(null), '-');
  assert.equal(percent(0.5), '50%');
});

test('an agents answer becomes rows with the twelve columns', () => {
  const rows = agentRows({ agents: [{ id: 'a', name: 'A', scope: 'project', vendor: 'claude', model: null, status: 'enabled', schedules: 2, lastRun: 5, nextRun: null, successRate: 0.5, knownCostUsd: 1, version: 3 }] });
  assert.equal(Object.keys(rows[0] ?? {}).length, 12);
  assert.equal(rows[0]?.model, null);
  assert.deepEqual(agentRows('nonsense'), []);
});

test('a trigger is described in one line', () => {
  assert.equal(describeTrigger({ kind: 'cron', expression: '30 2 * * *' }, 'Europe/Amsterdam'), 'cron 30 2 * * * (Europe/Amsterdam)');
  assert.equal(describeTrigger({ kind: 'interval', everySecs: 1800 }, 'UTC'), 'every 30 min');
  assert.equal(describeTrigger({ kind: 'interval', everySecs: 7200 }, 'UTC'), 'every 2 h');
  assert.equal(describeTrigger({ kind: 'event', eventType: 'git.push' }, 'UTC'), 'on event git.push');
  assert.equal(describeTrigger(null, 'UTC'), 'unknown trigger');
  const rows = scheduleRows({ schedules: [{ schedule: { id: 's', agent: 'a', trigger: { kind: 'manual' } }, enabled: false, version: 1 }] });
  assert.equal(rows[0]?.status, 'paused');
  assert.equal(rows[0]?.trigger, 'only when triggered');
});

test('runs keep unknown cost as null and compute their duration', () => {
  const rows = runRows({ runs: [{ id: 'r', agentId: 'a', state: 'completed', triggerKind: 'manual', attempt: 1, createdAt: 1, startedAt: 1000, endedAt: 4000, costUsd: null, costKind: 'unknown' }] });
  assert.equal(rows[0]?.costUsd, null);
  assert.equal(rows[0]?.seconds, 3);
  assert.equal(stateTone('completed'), 'ok');
  assert.equal(stateTone('failed'), 'danger');
  assert.equal(stateTone('waiting_for_approval'), 'warn');
});

test('the vendor matrix keeps every state and marks what is installed', () => {
  const parsed = vendorRows({
    matrix: { capabilities: ['configExport', 'headlessExecution'], vendors: [{ id: 'claude', name: 'Claude Code', configuration: 'partial', runtime: 'not_verified', adapter: true, capabilities: { configExport: { state: 'supported' } } }] },
    detected: [{ vendor: 'claude', version: '2.1' }],
  });
  assert.equal(parsed.vendors[0]?.capabilities.configExport, 'supported');
  assert.equal(parsed.vendors[0]?.capabilities.headlessExecution, 'not_verified');
  assert.equal(parsed.vendors[0]?.installed, '2.1');
  assert.equal(capabilityLabel('headlessExecution'), 'Headless execution');
  assert.equal(workflowRunRows({ workflowRuns: [{ id: 'w', workflowId: 'f', state: 'running', nodes: [{ node: 'gate', state: 'waiting_for_approval', message: '' }] }] })[0]?.nodes[0]?.state, 'waiting_for_approval');
});

import { calendar, describeCron, parseSource, scheduleBody, scheduleProblems, show, workflowGraph, EMPTY_SCHEDULE, CRON_PRESETS } from './orchestrationModel.ts';

test('a cron expression is described in words and never beyond what it says', () => {
  assert.equal(describeCron('*/30 * * * *'), 'Every 30 minutes');
  // Review 09-16: a step that does not divide the hour is not "every N minutes".
  assert.equal(describeCron('*/45 * * * *'), 'Every hour at minutes 0 and 45');
  assert.equal(describeCron('*/7 * * * *'), 'Every hour at minutes 0, 7, 14, 21, 28, 35, 42, 49 and 56');
  assert.equal(describeCron('*/60 * * * *'), 'Every hour, on the hour');
  assert.equal(describeCron('0 * * * *'), 'Every hour, on the hour');
  assert.equal(describeCron('30 2 * * *'), 'Every day at 02:30');
  assert.equal(describeCron('0 9 * * 1-5'), 'Weekdays at 09:00');
  assert.equal(describeCron('0 8 * * 1'), 'Every Monday at 08:00');
  assert.equal(describeCron('0 6 1 * *'), 'Day 1 of every month at 06:00');
  // The same words as the server's describe::cron (crates/ax-orchestrator/src/describe.rs, SPEC-09 U4).
  assert.equal(describeCron('15 * * * *'), 'Every hour at minute 15');
  assert.equal(describeCron('0 12 * * 7'), 'Every Sunday at 12:00');
  assert.equal(describeCron('5 4 1,15 * *'), 'minute 5, hour 4, day of month 1,15, month *, day of week *');
  assert.match(describeCron('* *'), /five fields/);
  for (const preset of CRON_PRESETS) assert.equal(describeCron(preset.expression), preset.label === 'Every hour' ? 'Every hour, on the hour' : preset.label === 'Mondays at 08:00' ? 'Every Monday at 08:00' : preset.label === 'First day of the month at 06:00' ? 'Day 1 of every month at 06:00' : preset.label);
});

test('the schedule form says what is missing and builds the stored definition', () => {
  assert.deepEqual(scheduleProblems(EMPTY_SCHEDULE), ['The id is 1 to 64 of a-z, 0-9 and -.', 'Choose an agent.']);
  const form = { ...EMPTY_SCHEDULE, id: 'nightly', agent: 'reviewer' };
  assert.deepEqual(scheduleProblems(form), []);
  assert.deepEqual(scheduleBody(form).trigger, { kind: 'cron', expression: '*/30 * * * *' });
  assert.deepEqual(scheduleBody({ ...form, kind: 'interval', everyMinutes: 30 }).trigger, { kind: 'interval', everySecs: 1800 });
  assert.deepEqual(scheduleBody({ ...form, kind: 'event', eventType: 'git.commit' }).trigger, { kind: 'event', eventType: 'git.commit' });
  assert.deepEqual(scheduleBody({ ...form, kind: 'manual' }).trigger, { kind: 'manual' });
  assert.deepEqual(scheduleProblems({ ...form, kind: 'once' }), ['Choose a date and time.']);
  assert.deepEqual(scheduleProblems({ ...form, kind: 'interval', everyMinutes: 0.1 }), ['An interval is at least 10 seconds.']);
});

test('fire times group per day for the calendar', () => {
  const day = new Date(2027, 0, 5, 9, 0).getTime();
  const grouped = calendar([day, day + 3_600_000, day + 86_400_000]);
  assert.equal(grouped.length, 2);
  assert.equal(grouped[0]?.times.length, 2);
});

test('a workflow lays out in columns and a cycle or a missing node is named', () => {
  const graph = workflowGraph({ nodes: [
    { id: 'plan', kind: 'agent', agent: 'planner' },
    { id: 'build', kind: 'agent', agent: 'developer', needs: ['plan'] },
    { id: 'review', kind: 'agent', agent: 'reviewer', needs: ['plan'] },
    { id: 'gate', kind: 'approval', needs: ['build', 'review'] },
  ] });
  assert.equal(graph.error, null);
  assert.deepEqual(graph.nodes.map((n) => [n.id, n.column, n.row]), [['plan', 0, 0], ['build', 1, 0], ['review', 1, 1], ['gate', 2, 0]]);
  assert.equal(graph.columns, 3);
  assert.equal(graph.rows, 2);
  assert.match(workflowGraph({ nodes: [{ id: 'a', kind: 'approval', needs: ['b'] }, { id: 'b', kind: 'approval', needs: ['a'] }] }).error ?? '', /wait for each other/);
  assert.match(workflowGraph({ nodes: [{ id: 'a', kind: 'approval', needs: ['ghost'] }] }).error ?? '', /does not exist/);
  assert.match(workflowGraph({ nodes: [{ id: 'a', kind: 'approval' }, { id: 'a', kind: 'approval' }] }).error ?? '', /own id/);
  assert.equal(workflowGraph(null).error, null);
});

test('the structured source is JSON and says why it is not', () => {
  assert.deepEqual(parseSource('{"id":"a"}').value, { id: 'a' });
  assert.equal(parseSource('').error, 'The definition is empty.');
  assert.equal(parseSource('[1]').error, 'A definition is a JSON object.');
  assert.ok(parseSource('{').error);
  assert.equal(show([]), 'none');
  assert.equal(show(['a', 'b']), 'a, b');
  assert.equal(show(null), '-');
  assert.equal(show({ a: 1 }), '{"a":1}');
});
