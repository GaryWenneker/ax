import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as policyListUtils from './components/ui/policyListUtils.ts';

// T1: policy tables show every tag on one line. The compact helper that cut a row
// down to a few tags plus "+N" stays removed (tools/gauntlet-policy-table-oneline.sh).
test('the compact tag helper stays removed', () => {
  assert.equal('compactTagItems' in policyListUtils, false);
});
