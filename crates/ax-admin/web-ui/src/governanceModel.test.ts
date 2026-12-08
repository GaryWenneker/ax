import assert from 'node:assert/strict';
import { test } from 'node:test';
import { GOVERNANCE_ARGS, PINK_GATE, governanceFrom, governanceShown, pinkGateWarnings } from './governanceModel.ts';

const PAUSED = { status: 'PAUSED', threshold: null, scoringEnabled: false, automaticActivation: false, automaticCorrectiveRounds: false };

/** An enabled answer in the shape of P13-R04. */
const ENABLED = {
  state: 'enabled',
  reason: null,
  stateFile: 'specs/state.json',
  phases: [
    { id: 'P13', title: 'Admin', status: 'in_progress', steps: [{ id: 'A', status: 'done' }, { id: 'B', status: null }, { status: 'x' }], ownerDecisions: ['OD-35'] },
    { title: 'no id' },
  ],
  ownerDecisions: ['OD-33', 'OD-35'],
  pinkGate: PAUSED,
  warnings: [],
  text: 'Governance from specs/state.json: 1 phases, 2 owner decisions. Pink Gate is PAUSED.',
};

test('the governance page follows the answer of ax_admin governance', () => {
  assert.deepEqual(GOVERNANCE_ARGS, { action: 'governance' });
  assert.equal(governanceShown(ENABLED), true);
  for (const raw of [null, undefined, 'on', [], { error: 'forbidden' }, { phases: [], pinkGate: PAUSED }]) assert.equal(governanceShown(raw), null, JSON.stringify(raw));
  const view = governanceFrom(ENABLED);
  assert.ok(view);
  assert.equal(view.stateFile, 'specs/state.json');
  assert.deepEqual(view.phases, [
    { id: 'P13', title: 'Admin', status: 'in_progress', steps: [{ id: 'A', status: 'done' }, { id: 'B', status: null }], ownerDecisions: ['OD-35'] },
  ]);
  assert.deepEqual(view.ownerDecisions, ['OD-33', 'OD-35']);
  assert.deepEqual(view.warnings, []);
});

test('disabled governance hides the page', () => {
  const disabled = { state: 'disabled', reason: 'governance is internal unless the project opts in', stateFile: null, phases: [], ownerDecisions: [], pinkGate: PAUSED, warnings: [] };
  assert.equal(governanceShown(disabled), false);
  assert.equal(governanceFrom(disabled)?.state, 'disabled');
  assert.equal(governanceFrom(disabled)?.reason, 'governance is internal unless the project opts in');
  // An invalid setting or file is shown, with its reason, so the owner can fix it.
  const invalid = { ...disabled, state: 'invalid', reason: 'the governance state file is not valid JSON', stateFile: 'state.json' };
  assert.equal(governanceShown(invalid), true);
  assert.deepEqual([governanceFrom(invalid)?.state, governanceFrom(invalid)?.reason, governanceFrom(invalid)?.phases], ['invalid', 'the governance state file is not valid JSON', []]);
  assert.equal(governanceFrom({ ...disabled, state: 'unknown' }), null);
});

test('pink gate is shown paused with no control', () => {
  // Whatever the answer says, the view holds the constant: a status and read-only facts, nothing to switch.
  const active = { ...ENABLED, pinkGate: { status: 'ACTIVE', threshold: 0.8, scoringEnabled: true, automaticActivation: false, automaticCorrectiveRounds: false }, warnings: ['the file sets pink_gate.status to ACTIVE'] };
  const view = governanceFrom(active);
  assert.ok(view);
  assert.equal(view.pinkGate, PINK_GATE);
  assert.equal(view.pinkGate.status, 'PAUSED');
  assert.deepEqual(Object.keys(view.pinkGate).sort(), ['facts', 'status']);
  for (const [, value] of view.pinkGate.facts) assert.ok(value === 'none' || value === 'off', value);
  // The server's warning is kept, and each field that disagrees is named.
  assert.equal(view.warnings[0], 'the file sets pink_gate.status to ACTIVE');
  assert.equal(view.warnings.length, 4);
  assert.ok(view.warnings.some((w) => w.includes('status') && w.includes('ACTIVE')));
  assert.ok(view.warnings.some((w) => w.includes('threshold')));
  assert.ok(view.warnings.some((w) => w.includes('scoringEnabled')));
  // A paused answer adds nothing; an unreadable one is shown PAUSED with a warning.
  assert.deepEqual(pinkGateWarnings(ENABLED), []);
  assert.equal(pinkGateWarnings({ ...ENABLED, pinkGate: 'on' }).length, 1);
  assert.equal(governanceFrom({ ...ENABLED, pinkGate: 'on' })?.pinkGate.status, 'PAUSED');
});
