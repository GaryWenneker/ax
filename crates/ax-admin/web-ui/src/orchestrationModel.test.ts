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
