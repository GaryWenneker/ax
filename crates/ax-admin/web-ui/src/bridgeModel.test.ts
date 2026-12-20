import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  approvalBadge, canDecide, decisionArgs, decisionLine, decisionsOf, parseOverview, parseThread, stateTone,
} from './bridgeModel.ts';

const OVERVIEW = {
  threads: [{ threadId: 'T-001', title: 'Check the inbox', messages: 3, participants: ['copilot', 'claude'], lastSeq: 3,
    updatedAt: '2026-12-19T10:00:00Z', sessions: [{ threadId: 'T-001', agent: 'claude', sessionId: 'axs_1', projectRoot: '/p', firstSeq: 2 }] }],
  tasks: [
    { taskId: 'T-001', title: 'Check the inbox', state: 'accepted', approval: 'needed', requester: 'copilot', assignee: 'claude',
      requestId: 'copilot-20261219T100000Z-aaaa', threadId: 'T-001', durable: [{ agent: 'claude', sessionId: 'axs_1', durableTask: 'tsk_1', state: 'running' }] },
    { taskId: 'T-002', title: 'Ship', state: 'done', approval: 'granted', approvalCounts: true, approvalBy: 'oauth:gary', approvalAt: '2026-12-19T11:00:00Z', approvalOrigin: 'local' },
    { taskId: 'T-003', title: 'Imported', state: 'requested', approval: 'granted (import)', approvalCounts: false, approvalOrigin: 'import' },
    { title: 'no id' },
  ],
  findings: [{ findingId: 'F-001', title: 'Bug', state: 'fixed', severity: 'high', version: '2026.13.8' }],
  messages: [{ seq: 3, messageId: 'user-20261219T110000Z-bbbb', threadId: 'T-002', type: 'approval.grant', from: 'user', to: 'claude', origin: 'local', countsAsUser: true, readBy: ['claude'] }],
  decisions: [
    { seq: 3, messageId: 'user-20261219T110000Z-bbbb', type: 'approval.grant', target: 'copilot-20261219T100000Z-cccc', taskId: 'T-002', decidedBy: 'oauth:gary', decidedAt: '2026-12-19T11:00:00Z', origin: 'local', countsAsUser: true },
    { seq: 4, messageId: 'user-20261218T110000Z-dddd', type: 'approval.grant', target: 'x', taskId: 'T-003', origin: 'import', countsAsUser: false },
  ],
  pending: [{ taskId: 'T-001', approval: 'needed' }],
  total: 9,
};

test('the overview is read field by field; rows without an id are left out', () => {
  const o = parseOverview(OVERVIEW);
  assert.ok(o);
  assert.equal(o.tasks.length, 3);
  assert.equal(o.threads[0]?.sessions[0]?.sessionId, 'axs_1');
  assert.equal(o.tasks[0]?.durable[0]?.durableTask, 'tsk_1');
  assert.equal(o.findings[0]?.version, '2026.13.8');
  assert.equal(o.messages[0]?.countsAsUser, true);
  assert.equal(o.pending.length, 1);
  assert.equal(o.total, 9);
  assert.equal(parseOverview({ text: 'nothing' }), null);
  assert.equal(parseOverview(null), null);
});

test('only a local approval reads as approved; one from elsewhere is marked not local', () => {
  const [waiting, approved, imported] = parseOverview(OVERVIEW)!.tasks;
  assert.deepEqual(approvalBadge(waiting!), { label: 'waiting for approval', icon: 'warning', tone: 'warn' });
  assert.deepEqual(approvalBadge(approved!), { label: 'approved', icon: 'pass', tone: 'ok' });
  assert.equal(approvalBadge(imported!).label, 'granted elsewhere (not local)');
  assert.equal(approvalBadge({ approval: 'denied', approvalCounts: true, approvalOrigin: 'local' }).tone, 'danger');
  // An old server without approvalCounts: the "(remote)" suffix still marks it.
  assert.equal(approvalBadge({ approval: 'granted (remote)', approvalCounts: null, approvalOrigin: null }).tone, 'warn');
  assert.equal(canDecide(waiting!), true);
  assert.equal(canDecide(approved!), false);
  // A transferred approval does not decide here: the user still can.
  assert.equal(canDecide(imported!), true);
  assert.equal(canDecide({ approval: 'not needed', approvalCounts: null }), false);
});

test('decision calls carry what the tool needs and refuse what it would refuse', () => {
  assert.deepEqual(decisionArgs('approve', { message: 'm1', note: ' ok ' }), { ok: true, args: { action: 'approve', message: 'm1', note: 'ok' } });
  assert.deepEqual(decisionArgs('deny', { message: 'm1', reason: '' }), { ok: false, error: 'A denial needs a reason.' });
  assert.deepEqual(decisionArgs('deny', { message: null, task: 'T-001', reason: 'no' }), { ok: true, args: { action: 'deny', message: 'T-001', reason: 'no' } });
  assert.deepEqual(decisionArgs('move', { task: 'T-001', state: 'done' }), { ok: true, args: { action: 'move', task: 'T-001', state: 'done' } });
  assert.equal(decisionArgs('move', { task: 'T-001', state: 'failed' }).ok, false);
  assert.equal(decisionArgs('move', { task: null, state: 'done' }).ok, false);
});

test('a decision line says who decided, when, and whether it counts', () => {
  const o = parseOverview(OVERVIEW)!;
  const when = (iso: string | null) => iso ?? '–';
  const [local, imported] = o.decisions;
  assert.equal(decisionLine(local!, when), 'Approved by oauth:gary · 2026-12-19T11:00:00Z');
  assert.match(decisionLine(imported!, when), /import, not local: shown, not counted$/);
  assert.equal(decisionsOf(o.tasks[1]!, o.decisions).length, 1);
  assert.equal(decisionsOf({ taskId: 'T-009', requestId: 'x' }, o.decisions).length, 1);
});

test('a thread answer and task states', () => {
  const t = parseThread({ threadId: 'T-001', messages: [{ seq: 1, messageId: 'copilot-20261219T100000Z-aaaa', envelope: { type: 'task.request' } }], sessions: [], decisions: [] });
  assert.equal(t?.messages[0]?.envelope?.type, 'task.request');
  assert.equal(parseThread({}), null);
  assert.equal(stateTone('done'), 'ok');
  assert.equal(stateTone('failed'), 'danger');
  assert.equal(stateTone('weird'), undefined);
});
