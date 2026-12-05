import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  LIVE_STATES, canCancel, isLive, liveStateOf, nodeActions, nodeNote, outputSummary, parseLiveRun, questionAfter, questionGone, reasonCount, reasonLength, reasonOver, REJECT_REASON_MAX, stateLabel, stateTone,
} from './workflowRunModel.ts';

const RUN = {
  id: 'run-1', workflowId: 'flow', workflowVersion: 2, state: 'running', createdAt: 10, endedAt: null,
  nodes: [
    { node: 'write', state: 'completed', liveState: 'completed', message: '', runId: 'r1', output: { verdict: 'ship', score: 9 }, attempt: 1, retriesUsed: 0 },
    { node: 'gate', state: 'waiting_for_approval', liveState: 'approval-required', message: '', runId: null, attempt: 1, retriesUsed: 0 },
    { node: 'ask', state: 'running', liveState: 'approval-required', message: '', runId: 'r2', attempt: 1, retriesUsed: 0 },
    { node: 'spend', state: 'blocked', liveState: 'blocked', message: 'blocked: the period budget is used up; tried again on each pass', runId: null, attempt: 1, retriesUsed: 0 },
    { node: 'broke', state: 'failed', liveState: 'failed', message: 'run r3 ended failed: e2e: the stand-in runtime fails on request', runId: 'r3', attempt: 2, retriesUsed: 1 },
    { node: 'stop', state: 'cancelled', liveState: 'cancelled', message: 'cancelled by gary', runId: null, attempt: 1, retriesUsed: 0 },
    { node: 'later', state: 'pending', liveState: 'pending', message: '', runId: null, attempt: 1, retriesUsed: 0 },
    { node: 'wait', state: 'running', liveState: 'queued', message: '', runId: 'r4', attempt: 1, retriesUsed: 0 },
    { node: 'skip', state: 'skipped', liveState: 'skipped', message: 'its guard was not met', runId: null, attempt: 1, retriesUsed: 0 },
  ],
  workflow: { id: 'flow', nodes: [{ id: 'write', kind: 'agent', agent: 'writer' }], layout: { write: { x: 1, y: 2 } } },
};

const run = parseLiveRun(RUN)!;
const node = (id: string) => run.nodes.find((n) => n.node === id)!;

test('a workflow run read is parsed with its nodes and the definition it started with', () => {
  assert.equal(run.id, 'run-1');
  assert.equal(run.workflowId, 'flow');
  assert.equal(run.version, 2);
  assert.equal(run.state, 'running');
  assert.equal(run.nodes.length, 9);
  assert.deepEqual(run.definition, RUN.workflow);
  assert.equal(node('broke').attempt, 2);
  assert.equal(parseLiveRun(null), null);
  assert.equal(parseLiveRun({ nodes: [] }), null, 'a read without an id is not a run');
  assert.equal(parseLiveRun({ id: 'x', nodes: [] })!.definition, null, 'an older server sends no definition');
});

test('every live state has a text label and a tone; colour is never the only sign', () => {
  const states = ['pending', 'queued', 'running', 'approval-required', 'blocked', 'completed', 'failed', 'skipped', 'cancelled'];
  assert.deepEqual(Object.keys(LIVE_STATES).sort(), [...states].sort());
  for (const state of states) {
    assert.ok(stateLabel(state).length > 0, state);
    assert.ok(stateTone(state), state);
  }
  assert.equal(stateLabel('approval-required'), 'Approval required');
  assert.equal(stateLabel('queued'), 'Queued');
  assert.equal(stateTone('failed'), 'danger');
  assert.equal(stateTone('completed'), 'ok');
  assert.equal(stateTone('blocked'), 'warn');
  // A state this admin does not know yet is shown in words, not hidden.
  assert.equal(stateLabel('paused_for_review'), 'paused for review');
  assert.equal(stateTone('paused_for_review'), 'dim');
});

test('the live state comes from the server, and from the stored state when an older server sends none', () => {
  assert.equal(liveStateOf(node('wait')), 'queued');
  assert.equal(liveStateOf({ state: 'waiting_for_approval', liveState: '' }), 'approval-required');
  assert.equal(liveStateOf({ state: 'running', liveState: '' }), 'running');
});

test('Approve and Reject only where a node waits in a run that goes on; Retry only for failed, blocked or cancelled nodes', () => {
  assert.deepEqual(nodeActions(run, node('gate')), ['approve', 'reject']);
  assert.deepEqual(nodeActions(run, node('ask')), ['approve', 'reject'], 'an agent node whose run waits for run approval');
  assert.deepEqual(nodeActions(run, node('spend')), ['retry']);
  assert.deepEqual(nodeActions(run, node('broke')), ['retry']);
  assert.deepEqual(nodeActions(run, node('stop')), ['retry']);
  for (const id of ['write', 'later', 'wait', 'skip']) assert.deepEqual(nodeActions(run, node(id)), [], id);
  // A run that ended: nothing waits any more, but a failed or cancelled node can still be retried.
  const ended = { ...run, state: 'cancelled' };
  assert.deepEqual(nodeActions(ended, node('gate')), []);
  assert.deepEqual(nodeActions(ended, node('stop')), ['retry']);
});

test('the run is live and can be cancelled only while it is running', () => {
  assert.equal(isLive(run), true);
  assert.equal(canCancel(run), true);
  for (const state of ['completed', 'failed', 'cancelled']) {
    assert.equal(isLive({ ...run, state }), false, state);
    assert.equal(canCancel({ ...run, state }), false, state);
  }
});

test('a node says why it is blocked, why it failed, and what it produced', () => {
  assert.equal(nodeNote(node('spend')), 'Reason: the period budget is used up; tried again on each pass');
  assert.equal(nodeNote(node('broke')), 'Error: run r3 ended failed: e2e: the stand-in runtime fails on request');
  assert.equal(nodeNote(node('later')), null);
  assert.equal(nodeNote(node('stop')), 'cancelled by gary');
  assert.equal(nodeNote({ ...node('broke'), message: '' }), 'Error: no reason was recorded');
  assert.equal(outputSummary(node('write').output), 'verdict: "ship", score: 9');
  assert.equal(outputSummary(undefined), null);
  assert.equal(outputSummary({}), null);
  const long = outputSummary({ text: 'x'.repeat(200) })!;
  assert.ok(long.length <= 80 && long.endsWith('…'), long);
});

test('a question asked on a run is gone once a read shows its action is no longer offered (review 10-R4 A4)', () => {
  // Still offered: the question stays.
  assert.equal(questionGone(run, { kind: 'approve', node: 'gate' }), null);
  assert.equal(questionGone(run, { kind: 'reject', node: 'ask' }), null);
  assert.equal(questionGone(run, { kind: 'cancel' }), null);
  assert.equal(questionGone(run, null), null);
  // Approved, rejected or ended elsewhere: the question closes with what happened.
  const moved = { ...run, nodes: run.nodes.map((n) => (n.node === 'gate' ? { ...n, state: 'completed', liveState: 'completed' } : n)) };
  assert.equal(questionGone(moved, { kind: 'approve', node: 'gate' }), 'gate is no longer waiting for approval: it is completed now.');
  assert.equal(questionGone(moved, { kind: 'reject', node: 'gate' }), 'gate is no longer waiting for approval: it is completed now.');
  assert.equal(questionGone(run, { kind: 'approve', node: 'gone' }), 'gone is no longer in this run.');
  const ended = { ...run, state: 'cancelled' };
  assert.equal(questionGone(ended, { kind: 'approve', node: 'gate' }), 'gate is no longer waiting for approval: the run is cancelled.');
  assert.equal(questionGone(ended, { kind: 'cancel' }), 'The run is no longer running: it is cancelled.');
});

// Review round 5, A2: a refused Reject keeps its dialog open with the typed reason; other questions
// and every accepted action close. The reason field says how much of the server's limit is used.
test('a refused reject keeps its question open; everything else closes', () => {
  const reject = { kind: 'reject', node: 'gate' } as const;
  assert.deepEqual(questionAfter(reject, false), reject);
  assert.equal(questionAfter(reject, true), null);
  assert.equal(questionAfter({ kind: 'approve', node: 'gate' }, false), null);
  assert.equal(questionAfter({ kind: 'cancel' }, false), null);
  assert.equal(questionAfter(null, false), null);
});

test('the reason counter says the length against the limit of 2000', () => {
  assert.equal(REJECT_REASON_MAX, 2000);
  assert.equal(reasonCount(''), '0 of 2000 characters.');
  assert.equal(reasonCount('x'.repeat(2000)), '2000 of 2000 characters: the limit.');
  assert.equal(reasonCount('abc', 10), '3 of 10 characters.');
});

test('the reason is counted as the server counts it: trimmed, in Unicode characters (10-R6 finding 1)', () => {
  // 1000 emoji are 2000 UTF-16 units but 1000 characters: under the limit.
  const emoji = '\u{1F600}'.repeat(1000);
  assert.equal(emoji.length, 2000);
  assert.equal(reasonLength(emoji), 1000);
  assert.equal(reasonCount(emoji), '1000 of 2000 characters.');
  assert.equal(reasonOver(emoji), '');
  // Whitespace around the reason is not sent as part of it.
  assert.equal(reasonLength(`  ${'x'.repeat(2000)}\n\t `), 2000);
  assert.equal(reasonCount(`  ${'x'.repeat(2000)}\n\t `), '2000 of 2000 characters: the limit.');
  assert.equal(reasonOver(`${'x'.repeat(2000)}   `), '');
  // Over the limit, it says by how much.
  assert.equal(reasonCount('x'.repeat(2100)), '2100 of 2000 characters.');
  assert.equal(reasonOver('x'.repeat(2100)), '100 characters over the limit.');
  assert.equal(reasonOver('x'.repeat(2001)), '1 character over the limit.');
  assert.equal(reasonOver('\u{1F600}'.repeat(2001)), '1 character over the limit.');
  assert.equal(reasonOver('abcd', 3), '1 character over the limit.');
});
