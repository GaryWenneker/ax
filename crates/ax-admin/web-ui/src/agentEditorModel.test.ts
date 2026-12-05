import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  agentSchedules, contextItems, controlText, filterItems, itemOrigins, previewArgs, readinessFrom, readinessText, runnableVendors, schedulingState,
} from './agentEditorModel.ts';

// SPEC-08 scenario 5: what each control says for the chosen vendor.
test('a control says whether the runtime enforces it, and a claim is named as one', () => {
  assert.deepEqual(controlText({ key: 'network', label: 'Network', restricted: true, enforced: false, claim: null }), { text: 'Cannot be enforced on this runtime: an instruction only', tone: 'warn' });
  assert.deepEqual(controlText({ key: 'tools', label: 'Tool lists', restricted: true, enforced: true, claim: 'claimed, not verified' }), { text: 'Claimed, not verified', tone: 'warn' });
  assert.deepEqual(controlText({ key: 'git', label: 'Git', restricted: true, enforced: true, claim: null }), { text: 'Enforced by the runtime', tone: 'ok' });
  assert.deepEqual(controlText({ key: 'deploy', label: 'Deployment', restricted: false, enforced: false, claim: null }), { text: 'Not restricted', tone: 'muted' });
});

// SPEC-08 scenario 4: a vendor that is detected but not runnable is shown so, and cannot be chosen.
const READINESS = {
  readiness: [
    { vendor: 'claude', name: 'Claude Code', installed: true, version: '2.0.1', runtime: true, runnable: true, matrixRuntime: 'not_verified', verified: false, authentication: 'not checked' },
    { vendor: 'codex', name: 'Codex', installed: true, version: '1.0', runtime: false, runnable: false, matrixRuntime: 'not_verified', verified: false, authentication: 'not checked' },
    { vendor: 'gemini', name: 'Gemini CLI', installed: false, version: null, runtime: false, runnable: false, matrixRuntime: 'not_verified', verified: false, authentication: 'not checked' },
  ],
};

test('readiness says what keeps a vendor from running, and only runnable vendors can be chosen', () => {
  const rows = readinessFrom(READINESS);
  assert.ok(rows);
  assert.deepEqual(runnableVendors(rows), ['claude']);
  assert.equal(readinessText(rows[0]!), 'Runnable here; runtime not verified; authentication not checked');
  assert.equal(readinessText(rows[1]!), 'Not runnable: installed, but ax has no runtime for it here');
  assert.equal(readinessText(rows[2]!), 'Not runnable: not installed');
  // A malformed answer is not an empty list.
  assert.equal(readinessFrom({ readiness: 'x' }), null);
  assert.equal(readinessFrom(null), null);
});

const OPTIONS = {
  rules: [
    { id: 'slim-only', level: 'CRITICAL', alwaysApply: true, scope: 'project', enabled: true, status: 'approved', tags: ['build'] },
    { id: 'old-coder', level: 'HIGH', alwaysApply: false, scope: 'global', enabled: true, status: 'approved', tags: [] },
  ],
  skills: [
    { name: 'ax-cli', description: 'The ax command line', alwaysApply: false, scope: 'project', enabled: true, status: 'approved', tags: ['cli'] },
    { name: 'review', description: 'Reviews code', alwaysApply: false, scope: 'global', enabled: false, status: 'draft', tags: [] },
  ],
  specs: [{ id: 'billing', title: 'Billing', status: 'approved', approvedVersion: 2 }],
  plans: [{ id: 'ledger', title: 'Ledger', spec: 'billing', status: 'draft' }],
  memoryTags: [{ tag: 'deploy', count: 3 }],
};

// SPEC-08 U3: pickers with search and filters.
test('context items are searched by name, description and tags, and filtered by scope', () => {
  const skills = contextItems(OPTIONS, 'skills');
  assert.ok(skills);
  assert.deepEqual(skills.map((item) => item.id), ['ax-cli', 'review']);
  assert.equal(skills[1]!.note, 'off, draft');
  assert.deepEqual(filterItems(skills, { query: 'command', scope: 'all' }).map((i) => i.id), ['ax-cli']);
  assert.deepEqual(filterItems(skills, { query: 'CLI', scope: 'all' }).map((i) => i.id), ['ax-cli'], 'tags and any case');
  assert.deepEqual(filterItems(skills, { query: '', scope: 'global' }).map((i) => i.id), ['review']);
  const rules = contextItems(OPTIONS, 'rules')!;
  assert.equal(rules[0]!.note, 'CRITICAL, always applies');
  assert.equal(contextItems(OPTIONS, 'plans')![0]!.detail, 'Ledger (billing)');
  assert.equal(contextItems(OPTIONS, 'memoryTags')![0]!.detail, '3 memories');
  assert.equal(contextItems({ rules: 'x' }, 'rules'), null, 'a malformed read is not an empty list');
});

// SPEC-08 U3: each selected item says whether it is set here or inherited.
test('a selected item is set here or inherited from the layers that set the field', () => {
  const origins = {
    skills: [
      { kind: 'agent', scope: 'project', id: 'base', version: 1 },
      { kind: 'agent', scope: 'project', id: 'child', version: 3 },
    ],
  };
  const resolved = { id: 'child', skills: ['shared', 'mine'] };
  assert.deepEqual(itemOrigins('skills', ['mine'], resolved, origins), [
    { id: 'shared', origin: 'inherited from base' },
    { id: 'mine', origin: 'set here' },
  ]);
  // Set here but not in the resolved list (a replace that a later layer overrides) is still said.
  assert.deepEqual(itemOrigins('skills', ['gone'], { id: 'child', skills: [] }, {}), [{ id: 'gone', origin: 'set here' }]);
  const vendorLayer = { skills: [{ kind: 'vendorOverride', scope: 'project', id: 'child', version: 3 }] };
  assert.deepEqual(itemOrigins('skills', [], { id: 'child', skills: ['v'] }, vendorLayer), [{ id: 'v', origin: 'inherited from the vendor override' }]);
});

// SPEC-08 U4: the preview of the draft, not of the stored agent.
test('the preview is asked for the draft item, the vendor and the prompt', () => {
  const draft = { frontmatter: { name: 'a', description: 'b' }, body: 'Do it.', version: 2 };
  assert.deepEqual(previewArgs(draft, 'claude', 'hello'), { action: 'agentPreview', item: { frontmatter: { name: 'a', description: 'b' }, body: 'Do it.' }, vendor: 'claude', prompt: 'hello' });
  assert.deepEqual(previewArgs(draft, '', ''), { action: 'agentPreview', item: { frontmatter: { name: 'a', description: 'b' }, body: 'Do it.' }, prompt: '' });
});

// Review 08-4 finding 4 (SPEC-08 C2): the Scheduling section lists the agent's own schedules,
// and an answer without a list is unreadable (null), never an empty list.
test("an agent's schedules are read from the answer, and an answer without a list is not read as none", () => {
  const answer = { schedules: [
    { schedule: { id: 'nightly', agent: 'writer' }, enabled: true },
    { schedule: { id: 'other', agent: 'reviewer' }, enabled: false },
    { schedule: { id: 'paused', agent: 'writer' }, enabled: false },
    { schedule: { agent: 'writer' } },
    'not a record',
  ] };
  assert.deepEqual(agentSchedules(answer, 'writer')?.map((row) => [row.id, row.status]), [['nightly', 'active'], ['paused', 'paused']]);
  assert.deepEqual(agentSchedules({ schedules: [] }, 'writer'), []);
  assert.equal(agentSchedules({}, 'writer'), null);
  assert.equal(agentSchedules({ schedules: 'none' }, 'writer'), null);
  assert.equal(agentSchedules(null, 'writer'), null);
});

// SPEC-09 09-E (U4, U7): the Scheduling section reads its schedules as the Schedules page does, so it has
// the server's description and the last fire that makes a status "Last fire refused ...".
test("an agent's schedules carry the server's description and the last fire, as the Schedules page's rows", () => {
  const answer = { schedules: [{
    schedule: { id: 'idle-manual', agent: 'idle', trigger: { kind: 'manual' }, timezone: 'UTC' }, enabled: true, nextRunAt: null,
    description: { text: 'Runs idle only when triggered. If a run is still going: skip this one.', trigger: 'Only when triggered' },
    lastFire: { at: 7, outcome: 'refused', reason: 'agent idle is disabled' },
  }] };
  const [row] = agentSchedules(answer, 'idle') ?? [];
  assert.equal(row?.description, 'Runs idle only when triggered. If a run is still going: skip this one.');
  assert.equal(row?.trigger, 'Only when triggered');
  assert.equal(row?.lastOutcome, 'refused');
  assert.equal(row?.lastReason, 'agent idle is disabled');
  assert.equal(row?.lastFireAt, 7);
});

// Review 08-5 finding 4: the Scheduling section read the schedules on the module state alone, while History
// also needs the tool offered to this key; a key without it got a tool error instead of a hint.
test('the Scheduling section reads the schedules only with the module on and the tool offered to this key', () => {
  assert.equal(schedulingState({ name: null, tool: true, module: true }), 'unsaved');
  assert.equal(schedulingState({ name: 'writer', tool: true, module: false }), 'off');
  assert.equal(schedulingState({ name: 'writer', tool: false, module: true }), 'unavailable');
  assert.equal(schedulingState({ name: 'writer', tool: false, module: false }), 'off');
  assert.equal(schedulingState({ name: 'writer', tool: true, module: true }), 'list');
});
