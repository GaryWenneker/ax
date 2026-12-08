import assert from 'node:assert/strict';
import { test } from 'node:test';
import { GOVERNANCE_ARGS, governanceShown } from './governanceModel.ts';

test('the governance page follows the answer of ax_admin governance', () => {
  assert.deepEqual(GOVERNANCE_ARGS, { action: 'governance' });
  assert.equal(governanceShown({ state: 'disabled', reason: 'governance.stateFile is not set' }), false);
  assert.equal(governanceShown({ phases: [], pinkGate: { status: 'PAUSED' } }), true);
  for (const raw of [null, undefined, 'on', []]) assert.equal(governanceShown(raw), null, JSON.stringify(raw));
});
