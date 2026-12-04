import assert from 'node:assert/strict';
import { test } from 'node:test';
import { limitText, runStartArgs, runStateText, startProblem, unacceptedLabels, vendorChoice } from './runDialogModel.ts';
import type { VendorReadiness } from './agentEditorModel.ts';

const vendor = (name: string, runnable: boolean): VendorReadiness => ({
  vendor: name, name, installed: runnable, version: null, runtime: runnable, runnable, matrixRuntime: 'not_verified', verified: false,
});
const ROWS = [vendor('claude', true), vendor('cursor', false), vendor('codex', true)];

// SPEC-08 U9, scenario 4: only runnable vendors can be chosen; the agent's own comes first.
test('the vendor is chosen among the runnable ones', () => {
  assert.deepEqual(vendorChoice(ROWS, 'codex'), { options: ['claude', 'codex'], chosen: 'codex' });
  assert.deepEqual(vendorChoice(ROWS, 'cursor'), { options: ['claude', 'codex'], chosen: 'claude' }, 'a vendor that cannot run is not chosen');
  assert.deepEqual(vendorChoice(ROWS, null), { options: ['claude', 'codex'], chosen: 'claude' });
  assert.deepEqual(vendorChoice([vendor('cursor', false)], 'cursor'), { options: [], chosen: null });
});

const PREVIEW = {
  controls: [
    { key: 'network', label: 'Network', restricted: true, enforced: false, granted: false },
    { key: 'tools', label: 'Tool lists', restricted: true, enforced: true, granted: false },
    { key: 'git', label: 'Git commit and push', restricted: true, enforced: false, granted: false },
  ],
  readiness: { vendor: 'claude', runnable: true, blockers: [], unaccepted: ['network', 'git'] },
};

test('the controls a run would be refused on are named by their label', () => {
  assert.deepEqual(unacceptedLabels(PREVIEW), ['Network', 'Git commit and push']);
  assert.deepEqual(unacceptedLabels({ ...PREVIEW, readiness: { ...PREVIEW.readiness, unaccepted: [] } }), []);
  assert.equal(unacceptedLabels({ controls: [] }), null, 'an answer without the list is not "nothing to accept"');
});

// SPEC-08 U9, scenario 9 and the error cases: Start waits for the checks and is refused with the reason.
test('Start is refused until validation and the preview for this prompt allow it', () => {
  const ready = { validation: { valid: true }, vendors: { options: ['claude'] }, vendor: 'claude', preview: { key: 'k', value: PREVIEW }, key: 'k', accepted: true };
  assert.equal(startProblem(ready), null);
  assert.equal(startProblem({ ...ready, validation: null }), 'Checking the agent…');
  assert.equal(startProblem({ ...ready, validation: { error: 'store locked' } }), 'The agent could not be checked: store locked');
  assert.equal(startProblem({ ...ready, validation: { valid: false, problem: 'skill ghost does not exist' } }), 'The agent is not valid: skill ghost does not exist');
  assert.equal(startProblem({ ...ready, vendor: null }), 'No vendor can run here');
  assert.equal(startProblem({ ...ready, preview: null }), 'Reading the preview for this prompt…');
  assert.equal(startProblem({ ...ready, preview: { key: 'k', error: 'timeout' } }), 'The preview could not be read: timeout');
  assert.equal(startProblem({ ...ready, key: 'other' }), 'Reading the preview for this prompt…', 'a preview of another prompt does not count');
  const blocked = { key: 'k', value: { ...PREVIEW, readiness: { ...PREVIEW.readiness, runnable: false, blockers: ['agent x is disabled'] } } };
  assert.equal(startProblem({ ...ready, preview: blocked }), 'It cannot run: agent x is disabled');
  assert.equal(startProblem({ ...ready, accepted: false }), 'Accept that Network and Git commit and push are not enforced, or give the agent grants for them');
});

test('runStart carries the vendor, and acceptUnenforced only when accepted', () => {
  assert.deepEqual(runStartArgs('a', 'go', 'claude', false), { action: 'runStart', id: 'a', prompt: 'go', vendor: 'claude' });
  assert.deepEqual(runStartArgs('a', 'go', 'claude', true), { action: 'runStart', id: 'a', prompt: 'go', vendor: 'claude', acceptUnenforced: true });
});

test('the state of a started run is said, and whether it is over', () => {
  assert.deepEqual(runStateText({ id: 'r1', state: 'queued' }), { id: 'r1', state: 'queued', over: false });
  assert.deepEqual(runStateText({ id: 'r1', state: 'completed' }), { id: 'r1', state: 'completed', over: true });
  assert.deepEqual(runStateText({ id: 'r1', state: 'waiting_for_approval' }), { id: 'r1', state: 'waiting for approval', over: false });
  assert.equal(runStateText({ state: 'queued' }), null, 'an answer without a run id is not a run');
});

// Review 08-1: the preview names where a turn or timeout limit comes from, so a
// machine default is not mistaken for the agent's own limit.
test('a limit names its source', () => {
  assert.equal(limitText({ maxTurns: 17, maxTurnsFrom: 'machine default' }, 'maxTurns', ''), '17 (machine default)');
  assert.equal(limitText({ timeoutSecs: 60, timeoutFrom: 'agent' }, 'timeoutSecs', ' s'), '60 s (agent)');
  assert.equal(limitText({ maxTurns: 5 }, 'maxTurns', ''), '5', 'an older server without the source still shows the value');
  assert.equal(limitText({ maxTurns: null, maxTurnsFrom: null }, 'maxTurns', ''), 'No limit set');
  assert.equal(limitText({}, 'timeoutSecs', ' s'), 'No limit set');
});

// Review 08-3 finding 1: a failed vendors read is said as one, never as "no vendor can run".
test('review 08-3: Start says why there is no vendor: still reading, a failed read, or none runnable', () => {
  const ready = { validation: { valid: true }, vendors: { options: ['claude'] }, vendor: 'claude', preview: { key: 'k', value: PREVIEW }, key: 'k', accepted: true };
  assert.equal(startProblem({ ...ready, vendors: null, vendor: null }), 'Reading the vendors…');
  assert.equal(startProblem({ ...ready, vendors: { error: 'orchestration: refused' }, vendor: null }), 'The vendors could not be read: orchestration: refused');
  assert.equal(startProblem({ ...ready, vendors: { options: [] }, vendor: null }), 'No vendor can run here');
  assert.equal(startProblem({ ...ready, validation: { error: 'store locked' }, vendors: { error: 'x' }, vendor: null }), 'The agent could not be checked: store locked', 'the check is said first');
});
