import { test } from 'node:test';
import assert from 'node:assert/strict';
import { agentLine, howLine, policyUseFrom, useSummary } from './policyStatsModel.ts';

const answer = {
  since: 1, calls: 10, observedCalls: 4,
  items: [
    { id: 'Build-Gate', kind: 'rule', deliveredBody: 6, deliveredPointer: 2, scored: 4, used: 3, opened: 1, missed: 1, chars: 900, useRate: 0.75, lastSeen: 50, agents: { claude: 2, 'copilot-cli': 6 }, how: { 'reported used': 2, opened: 1 } },
    { kind: 'skill' },
  ],
};

test('the per-item figures are read by lower-case id, and a broken answer is not', () => {
  const use = policyUseFrom(answer);
  assert.equal(use?.calls, 10);
  assert.equal(use?.byId.size, 1);
  const gate = use?.byId.get('build-gate');
  assert.equal(gate?.useRate, 0.75);
  assert.equal(gate?.deliveredPointer, 2);
  assert.equal(policyUseFrom({ entries: [] }), null);
  assert.equal(policyUseFrom(null), null);
});

test('the summary says how often it was sent, used and missed', () => {
  const use = policyUseFrom(answer)!;
  const gate = use.byId.get('build-gate');
  assert.equal(
    useSummary(gate, use.calls),
    'Sent in 8 of 10 preflight calls (2 by name only); used in 3 of 4 turns with evidence (75%); fetched 1× when preflight had not sent it.',
  );
  assert.equal(useSummary(undefined, 10), 'Not sent in 10 preflight calls.');
  assert.equal(useSummary(undefined, 0), 'No preflight calls in this period.');
  assert.equal(agentLine(gate!), 'copilot-cli 6, claude 2');
  assert.equal(howLine(gate!), 'reported used 2, opened 1');
});
