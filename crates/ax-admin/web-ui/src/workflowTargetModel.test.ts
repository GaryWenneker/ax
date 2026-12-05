import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  editedSchedule, EMPTY_SCHEDULE, scheduleBody, scheduleForm, scheduleProblems, scheduleRows, scheduleTargetOf, scheduleWorkflowRuns, upcomingOf,
  workflowChoices, workflowTriggers, workflowTriggerText,
} from './orchestrationModel.ts';
import { eventDetailOf, withScheduleTargets } from './orchestrationPagesModel.ts';

// SPEC-10 U2 (AOO-10-02), admin side: a schedule or an event trigger can start a workflow
// (`workflow: id` beside `agent`), and the designer names the schedules that start a workflow.

const base = { ...EMPTY_SCHEDULE, id: 'nightly-release', agent: 'e2e-writer' };

test('10-02: a new schedule starts an agent by default', () => {
  assert.equal(EMPTY_SCHEDULE.target, 'agent');
  assert.equal(EMPTY_SCHEDULE.workflow, '');
  const body = scheduleBody(base);
  assert.equal(body.agent, 'e2e-writer');
  assert.equal('workflow' in body, false);
});

test('10-02: a workflow target is stored as workflow, without an agent', () => {
  const body = scheduleBody({ ...base, target: 'workflow', workflow: 'e2e-release', prompt: 'v1.2' });
  assert.equal(body.workflow, 'e2e-release');
  assert.equal('agent' in body, false);
  // The prompt is the workflow's {{input}}: it is kept.
  assert.equal(body.prompt, 'v1.2');
});

test('10-02: a stored workflow schedule opens with the workflow chosen, and saves back the same', () => {
  const stored = { id: 'nightly-release', workflow: 'e2e-release', trigger: { kind: 'cron', expression: '0 3 * * *' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'nightly' };
  const form = scheduleForm(stored);
  assert.equal(form.target, 'workflow');
  assert.equal(form.workflow, 'e2e-release');
  assert.equal(form.agent, '');
  assert.deepEqual(editedSchedule(stored, form), stored);
});

test('10-02: changing the target drops the other one from an edited schedule', () => {
  const stored = { id: 's', agent: 'e2e-writer', trigger: { kind: 'manual' }, timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: '' };
  const toWorkflow = editedSchedule(stored, { ...scheduleForm(stored), target: 'workflow', workflow: 'e2e-release' });
  assert.equal(toWorkflow.workflow, 'e2e-release');
  assert.equal('agent' in toWorkflow, false);
  const flow = { ...stored, agent: undefined, workflow: 'e2e-release' };
  delete (flow as Record<string, unknown>).agent;
  const toAgent = editedSchedule(flow, { ...scheduleForm(flow), target: 'agent', agent: 'e2e-reviewer' });
  assert.equal(toAgent.agent, 'e2e-reviewer');
  assert.equal('workflow' in toAgent, false);
});

test('10-02: the form asks for a workflow when the target is a workflow, and not for an agent', () => {
  const problems = scheduleProblems({ ...base, agent: '', target: 'workflow', workflow: '' });
  assert.ok(problems.includes('Choose a workflow.'), problems.join('; '));
  assert.ok(!problems.includes('Choose an agent.'), problems.join('; '));
  assert.deepEqual(scheduleProblems({ ...base, agent: '', target: 'workflow', workflow: 'e2e-release' }), []);
  assert.ok(scheduleProblems({ ...base, agent: '' }).includes('Choose an agent.'));
});

const listed = {
  schedules: [
    { schedule: { id: 'e2e-nightly', agent: 'e2e-writer', trigger: { kind: 'cron', expression: '30 2 * * *' }, timezone: 'Europe/Amsterdam' }, enabled: true, version: 1, description: { trigger: 'every day at 02:30', text: 'Every day at 02:30 Europe/Amsterdam.' } },
    { schedule: { id: 'release-nightly', workflow: 'e2e-release', trigger: { kind: 'cron', expression: '0 3 * * *' }, timezone: 'UTC' }, enabled: false, version: 2, description: { trigger: 'every day at 03:00', target: 'It starts workflow e2e-release.', text: 'Every day at 03:00 UTC. It starts workflow e2e-release.' } },
    { schedule: { id: 'release-on-spec', workflow: 'e2e-release', trigger: { kind: 'event', eventType: 'spec.updated' }, timezone: 'UTC' }, enabled: true, version: 1, description: { trigger: 'on spec.updated', text: 'When spec.updated is recorded. It starts workflow e2e-release.' } },
    { schedule: { id: 'other-flow', workflow: 'other', trigger: { kind: 'manual' }, timezone: 'UTC' }, enabled: true, version: 1, description: { trigger: 'by hand', text: 'By hand.' } },
  ],
};

test('10-02: a schedule row says what it starts: an agent or a workflow', () => {
  const rows = scheduleRows(listed);
  const agent = rows.find((row) => row.id === 'e2e-nightly')!;
  const flow = rows.find((row) => row.id === 'release-nightly')!;
  assert.equal(agent.agent, 'e2e-writer');
  assert.equal(agent.workflow, null);
  assert.equal(agent.starts, 'agent e2e-writer');
  assert.equal(flow.agent, '');
  assert.equal(flow.workflow, 'e2e-release');
  assert.equal(flow.starts, 'workflow e2e-release');
  assert.deepEqual(scheduleTargetOf(flow), { kind: 'workflow', id: 'e2e-release' });
  assert.deepEqual(scheduleTargetOf(agent), { kind: 'agent', id: 'e2e-writer' });
});

test('10-02: the schedules that start a workflow, each with its kind, words and state', () => {
  const triggers = workflowTriggers(listed, 'e2e-release');
  assert.deepEqual(triggers.map((t) => t.id), ['release-nightly', 'release-on-spec']);
  const [nightly, onSpec] = triggers as [typeof triggers[0], typeof triggers[0]];
  assert.equal(nightly.kind, 'cron');
  assert.equal(nightly.status, 'paused');
  assert.equal(nightly.description, 'every day at 03:00');
  assert.equal(onSpec.kind, 'event');
  assert.equal(onSpec.status, 'active');
  assert.equal(workflowTriggerText(onSpec), 'release-on-spec: event, on spec.updated, active');
  assert.equal(workflowTriggerText(nightly), 'release-nightly: cron, every day at 03:00, paused');
  assert.deepEqual(workflowTriggers(listed, 'nobody'), []);
  assert.deepEqual(workflowTriggers(null, 'e2e-release'), []);
});

test('10-02: the workflow picker lists the stored workflows by id, with their name', () => {
  const choices = workflowChoices({ workflows: [{ workflow: { id: 'e2e-release', name: 'E2E release', nodes: [] }, version: 1 }, { workflow: { id: 'b', nodes: [] }, version: 1 }] });
  assert.deepEqual(choices, [{ id: 'b', label: 'b' }, { id: 'e2e-release', label: 'e2e-release (E2E release)' }]);
  assert.deepEqual(workflowChoices(null), []);
});

test('10-02: the runs a workflow schedule started are its workflow runs, newest first', () => {
  const raw = { workflowRuns: [
    { id: 'w1', workflowId: 'e2e-release', state: 'completed', triggerKind: 'schedule', scheduleId: 'release-nightly', createdAt: 10, nodes: [] },
    { id: 'w2', workflowId: 'e2e-release', state: 'running', triggerKind: 'manual', createdAt: 30, nodes: [] },
    { id: 'w3', workflowId: 'e2e-release', state: 'failed', triggerKind: 'schedule', scheduleId: 'release-nightly', createdAt: 20, nodes: [] },
  ] };
  assert.deepEqual(scheduleWorkflowRuns(raw, 'release-nightly').map((r) => r.id), ['w3', 'w1']);
  assert.deepEqual(scheduleWorkflowRuns(null, 'release-nightly'), []);
});

test('10-02: an upcoming time of a workflow schedule names its workflow', () => {
  const read = upcomingOf({ entries: [{ scheduleId: 'release-nightly', agent: '', workflow: 'e2e-release', at: 1000, atUtc: 'x', local: 'y', timezone: 'UTC', offset: '+00:00', dstShift: false, trigger: 't', overlap: 'o', missed: 'm' }] });
  assert.equal(read.entries[0]!.workflow, 'e2e-release');
  assert.equal(upcomingOf({ entries: [{ scheduleId: 'a', agent: 'x', at: 1 }] }).entries[0]!.workflow, null);
});

test('10-02: an event detail row of a workflow schedule names its workflow from the schedules read', () => {
  const event = eventDetailOf({ id: 'e1', type: 'spec.updated', rows: [
    { scheduleId: 'release-on-spec', outcome: 'started', reason: 'started workflow run w9', runId: 'w9', recorded: true, at: 5 },
    { scheduleId: 'e2e-nightly', agent: 'e2e-writer', outcome: 'paused', reason: 'the schedule is paused', recorded: false },
  ] });
  assert.equal(event.rows[0]!.workflow, null);
  const rows = withScheduleTargets(event.rows, listed);
  assert.equal(rows[0]!.workflow, 'e2e-release');
  assert.equal(rows[1]!.workflow, null);
  assert.equal(rows[1]!.agent, 'e2e-writer');
  // Without a schedules read the rows stay as the server sent them.
  assert.deepEqual(withScheduleTargets(event.rows, null), event.rows);
});
