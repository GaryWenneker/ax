import assert from 'node:assert/strict';
import { test } from 'node:test';
import { itemName, removedItems, removedSummary } from './policyHistoryModel.ts';

const event = (kind: string, item_id: string, action: string, at: number) => ({ kind, item_id, action, catalog_version: 3, at });

test('the latest event of an item decides: removed is listed, restored is not', () => {
  const items = removedItems({
    count: 6,
    entries: [
      event('rule', 'rules/english-only.mdc', 'present', 10),
      event('rule', 'rules/english-only.mdc', 'removed', 20),
      event('skill', 'skills/startup/SKILL.md', 'removed', 30),
      event('rule', 'rules/utf8-no-bom.mdc', 'removed', 40),
      event('rule', 'rules/utf8-no-bom.mdc', 'restored', 50),
      event('rule', 'rules/calm.mdc', 'present', 60),
    ],
  });
  assert.deepEqual(items, [
    { id: 'skills/startup/SKILL.md', kind: 'skill', name: 'startup', at: 30 },
    { id: 'rules/english-only.mdc', kind: 'rule', name: 'english-only', at: 20 },
  ]);
});

test('a rule and a skill with the same name are two items', () => {
  const items = removedItems({ entries: [event('rule', 'rules/subagents.mdc', 'removed', 5), event('skill', 'skills/subagents/SKILL.md', 'removed', 5), event('skill', 'skills/subagents/SKILL.md', 'restored', 9)] })!;
  assert.deepEqual(items.map((i) => i.id), ['rules/subagents.mdc']);
});

test('what is not of the project, or not a history, is left out', () => {
  for (const raw of [null, undefined, 'x', [], {}, { entries: {} }, { count: 0 }]) assert.equal(removedItems(raw), null);
  assert.deepEqual(removedItems({ entries: [] }), []);
  assert.deepEqual(
    removedItems({ entries: ['x', { kind: 'global-rule', item_id: 'old-coder-mandatory', action: 'removed', at: 1 }, { kind: 'rule', item_id: '', action: 'removed' }, { kind: 'rule', item_id: 'rules/a.mdc', action: 'removed', at: 'now' }] }),
    [{ id: 'rules/a.mdc', kind: 'rule', name: 'a', at: 0 }],
  );
});

test('an id is shown by the name a person knows', () => {
  assert.equal(itemName('rules/english-only.mdc'), 'english-only');
  assert.equal(itemName('skills/startup/SKILL.md'), 'startup');
  assert.equal(itemName('skills/pr'), 'pr');
  assert.equal(itemName('other/thing.txt'), 'other/thing.txt');
});

test('the summary counts rules and skills', () => {
  assert.equal(removedSummary([]), 'No bundled rule or skill is removed from this project.');
  assert.equal(removedSummary([{ id: 'rules/a.mdc', kind: 'rule', name: 'a', at: 0 }]), '1 rule that came with Ax is removed from this project.');
  assert.equal(
    removedSummary([{ id: 'rules/a.mdc', kind: 'rule', name: 'a', at: 0 }, { id: 'rules/b.mdc', kind: 'rule', name: 'b', at: 0 }, { id: 'skills/s/SKILL.md', kind: 'skill', name: 's', at: 0 }]),
    '2 rules and 1 skill that came with Ax are removed from this project.',
  );
});
