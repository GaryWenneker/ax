import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  editedSchedule, EMPTY_SCHEDULE, FINISHED, NOT_FIRING, scheduleBody, scheduleContextOf, scheduleForm, scheduleHistoryArgs, scheduleProblems, scheduleRows, scheduleStatusBadge, scheduleTargetOf, scheduleWorkflowRuns, upcomingOf,
  workflowChoices, workflowTriggers,
} from './orchestrationModel.ts';
import { eventDetailOf, listeningRunTarget, withScheduleTargets, workflowsItemOf } from './orchestrationPagesModel.ts';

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

const running = scheduleContextOf({ killSwitch: false, readiness: { service: 'running' } });

test('10-02: the schedules that start a workflow, each with its kind, words and state', () => {
  const triggers = workflowTriggers(listed, 'e2e-release', running);
  assert.deepEqual(triggers.map((t) => t.id), ['release-nightly', 'release-on-spec']);
  const [nightly, onSpec] = triggers as [typeof triggers[0], typeof triggers[0]];
  assert.equal(nightly.kind, 'cron');
  assert.equal(nightly.status, 'paused');
  assert.deepEqual(nightly.sentences, []);
  assert.equal(nightly.description, 'every day at 03:00');
  assert.equal(onSpec.kind, 'event');
  assert.equal(onSpec.status, 'active');
  assert.deepEqual(workflowTriggers(listed, 'nobody', running), []);
  assert.deepEqual(workflowTriggers(null, 'e2e-release', running), []);
});

// Review 10-R8 F2: "Started by" says what the Schedules page says: an enabled schedule whose last fire
// was refused, or whose next fire cannot be worked out, is Not firing with the server's sentence; one
// with no fire time left is finished; the kill switch and a missing host are said; without the
// overview the host is not reported, never "active".
const truthful = {
  schedules: [
    { schedule: { id: 'refused', workflow: 'e2e-release', trigger: { kind: 'manual' }, timezone: 'UTC' }, enabled: true, version: 1, nextFire: null,
      lastFire: { at: 5, outcome: 'refused', reason: 'agent `e2e-writer` is disabled', runId: null, notFiring: 'Not firing: agent `e2e-writer` is disabled — enable it or pause this schedule' },
      description: { trigger: 'by hand' } },
    { schedule: { id: 'done', workflow: 'e2e-release', trigger: { kind: 'once', at: 1000 }, timezone: 'UTC' }, enabled: true, version: 1, nextFire: null, nextFireError: null,
      description: { trigger: 'once at 1970-01-01 00:00' } },
    { schedule: { id: 'broken', workflow: 'e2e-release', trigger: { kind: 'cron', expression: '0 3 * * *' }, timezone: 'Nowhere/Gone' }, enabled: true, version: 1, nextFire: null,
      nextFireError: 'unknown time zone Nowhere/Gone', description: { trigger: 'every day at 03:00' } },
    // Review 10-R9 A1: Not firing for two reasons says both, as the Schedules page does.
    { schedule: { id: 'both', workflow: 'e2e-release', trigger: { kind: 'cron', expression: '0 3 * * *' }, timezone: 'Nowhere/Gone' }, enabled: true, version: 1, nextFire: null,
      nextFireError: 'unknown time zone Nowhere/Gone',
      lastFire: { at: 5, outcome: 'refused', reason: 'agent `e2e-writer` is disabled', runId: null, notFiring: 'Not firing: agent `e2e-writer` is disabled — enable it or pause this schedule' },
      description: { trigger: 'every day at 03:00' } },
    { schedule: { id: 'nightly', workflow: 'e2e-release', trigger: { kind: 'cron', expression: '0 3 * * *' }, timezone: 'UTC' }, enabled: true, version: 1,
      nextFire: { at: 9_000_000_000_000, overdue: false }, description: { trigger: 'every day at 03:00' } },
  ],
};

test('10-R8 F2, 10-R9 A1: Started by says Not firing (every reason), finished and the kill switch as the Schedules page does', () => {
  const by = (ctx: Parameters<typeof workflowTriggers>[2]) => Object.fromEntries(workflowTriggers(truthful, 'e2e-release', ctx).map((t) => [t.id, t]));
  const shown = by(running);
  assert.equal(shown.refused!.status, NOT_FIRING);
  assert.deepEqual(shown.refused!.sentences, ['Not firing: agent `e2e-writer` is disabled — enable it or pause this schedule']);
  assert.equal(shown.done!.status, FINISHED);
  assert.deepEqual(shown.done!.sentences, ['No fire time left: the once time has passed.']);
  assert.equal(shown.broken!.status, NOT_FIRING);
  assert.equal(shown.broken!.sentences.length, 1);
  assert.match(shown.broken!.sentences[0] ?? '', /next fire time cannot be worked out: unknown time zone Nowhere\/Gone/);
  // Review 10-R9 A1: a refused last fire and a next fire that cannot be worked out: both sentences, refused first.
  assert.equal(shown.both!.status, NOT_FIRING);
  assert.equal(shown.both!.sentences.length, 2);
  assert.equal(shown.both!.sentences[0], 'Not firing: agent `e2e-writer` is disabled — enable it or pause this schedule');
  assert.match(shown.both!.sentences[1] ?? '', /next fire time cannot be worked out: unknown time zone Nowhere\/Gone/);
  assert.equal(shown.nightly!.status, 'active');
  assert.deepEqual(shown.nightly!.sentences, []);
  const killed = by(scheduleContextOf({ killSwitch: true, readiness: { service: 'running' } }));
  assert.equal(killed.nightly!.status, 'not running: kill switch');
  assert.equal(killed.refused!.status, 'not running: kill switch');
  assert.equal(by(scheduleContextOf({ killSwitch: false, readiness: { service: 'absent' } })).nightly!.status, 'not running: no host');
  // No overview read (yet, or it failed): never "active".
  assert.equal(by(scheduleContextOf(null)).nightly!.status, 'enabled; host not reported');
  assert.equal(by(undefined).nightly!.status, 'enabled; host not reported');
  // Said in words with a mark, not by colour alone; only active is green.
  assert.deepEqual(scheduleStatusBadge(NOT_FIRING), { icon: 'warning', tone: 'danger' });
  assert.deepEqual(scheduleStatusBadge(FINISHED), { icon: 'check', tone: undefined });
  assert.deepEqual(scheduleStatusBadge('active'), { icon: 'pass', tone: 'ok' });
  assert.deepEqual(scheduleStatusBadge('paused'), { icon: 'debug-pause', tone: 'warn' });
  assert.deepEqual(scheduleStatusBadge('not running: kill switch'), { icon: 'circle-slash', tone: 'warn' });
  assert.deepEqual(scheduleStatusBadge('enabled; host not reported'), { icon: 'question', tone: undefined });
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
  assert.deepEqual(scheduleWorkflowRuns(raw)?.map((r) => r.id), ['w2', 'w3', 'w1']);
});

// Review 10-R8 F1: the History of a workflow schedule is the server's `scheduleHistory`, whose
// `workflowRuns` the server reads by the schedule's id, so another schedule of the same workflow does
// not push them out. An answer without `workflowRuns` (an older server) is not "no runs yet".
test('10-R8 F1: a workflow schedule\'s history is the server\'s scheduleHistory, not a filter of the workflow\'s runs', () => {
  assert.deepEqual(scheduleHistoryArgs('release-nightly'), { action: 'scheduleHistory', id: 'release-nightly', limit: 20 });
  const answer = { id: 'release-nightly', runs: [], lastFire: null, workflowRuns: [
    { id: 'w3', workflowId: 'e2e-release', state: 'failed', triggerKind: 'schedule', scheduleId: 'release-nightly', createdAt: 20, nodes: [] },
    { id: 'w1', workflowId: 'e2e-release', state: 'completed', triggerKind: 'schedule', scheduleId: 'release-nightly', createdAt: 10, nodes: [] },
  ] };
  assert.deepEqual(scheduleWorkflowRuns(answer)?.map((r) => r.id), ['w3', 'w1']);
  assert.deepEqual(scheduleWorkflowRuns({ ...answer, workflowRuns: [] }), []);
  assert.equal(scheduleWorkflowRuns({ id: 'release-nightly', runs: [], lastFire: null }), null);
  assert.equal(scheduleWorkflowRuns(null), null);
});

// Review 10-R8 F3: the Workflows page opens a workflow run (`run:<id>`) or a workflow (`workflow:<id>`)
// from its address; a Listening-schedule row whose schedule is unknown links no run.
test('10-R8 F3: the Workflows page address names a workflow run or a workflow', () => {
  assert.deepEqual(workflowsItemOf('run:w9'), { run: 'w9', workflow: null });
  assert.deepEqual(workflowsItemOf('workflow:e2e-release'), { run: null, workflow: 'e2e-release' });
  assert.deepEqual(workflowsItemOf('run:'), { run: null, workflow: null });
  assert.deepEqual(workflowsItemOf('other'), { run: null, workflow: null });
  assert.deepEqual(workflowsItemOf(null), { run: null, workflow: null });
});

test('10-R8 F3: a listening row links its run by what the schedule starts, and an unknown one not at all', () => {
  const event = eventDetailOf({ id: 'e1', type: 'spec.updated', rows: [
    { scheduleId: 'release-on-spec', workflow: 'e2e-release', outcome: 'started', reason: 'r', runId: 'w9', recorded: true },
    { scheduleId: 'e2e-nightly', agent: 'e2e-writer', outcome: 'started', reason: 'r', runId: 'r1', recorded: true },
    { scheduleId: 'deleted-flow', outcome: 'started', reason: 'started workflow run w8', runId: 'w8', recorded: true },
  ] });
  assert.deepEqual(event.rows.map(listeningRunTarget), ['workflow', 'agent', 'unknown']);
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

// Review 10-R12 S1: the server names what a row's run is a run of. A row it names an agent for is an
// agent run's, also when its schedule starts a workflow now: the schedules read does not relabel it.
test('10-R12 S1: a row the server names an agent for is not relabelled by the schedule as it is now', () => {
  const listed = { schedules: [{ schedule: { id: 'deploys', workflow: 'e2e-release' } }] };
  const event = eventDetailOf({ id: 'e1', type: 'custom.deploy', rows: [
    { scheduleId: 'deploys', agent: 'e2e-writer', workflow: null, outcome: 'started', reason: 'run r1 is queued', runId: 'r1', recorded: true },
  ] });
  const rows = withScheduleTargets(event.rows, listed);
  assert.equal(rows[0]!.workflow, null);
  assert.equal(rows[0]!.agent, 'e2e-writer');
  assert.equal(listeningRunTarget(rows[0]!), 'agent');
});
