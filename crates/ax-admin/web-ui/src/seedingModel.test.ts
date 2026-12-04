import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  groupCount, originLabel, toggleGroup,
  draftChanges, filterRows, groupRows, parsePlan, parseStatus, planLines, profileKeys, requestFor, stateLabel, statusSummary,
} from './seedingModel.ts';

const answer = {
  scope: 'project',
  profile: 'custom',
  components: [
    { key: 'skill:startup', kind: 'skill', id: 'startup', description: 'Start of a turn', category: 'core', requires: [], recommended: true, state: 'enabled', modified: false, missing: false, conflict: false, new: false, requiredBy: [] },
    { key: 'rule:utf8-no-bom', kind: 'rule', id: 'utf8-no-bom', description: 'Write UTF-8', category: 'files', requires: [], recommended: true, state: 'disabled', modified: true, missing: false, conflict: false, new: false, requiredBy: [] },
    { key: 'rule:kubernetes-safety', kind: 'rule', id: 'kubernetes-safety', description: 'Cluster changes', category: 'ops', requires: ['skill:startup'], recommended: false, state: 'available', modified: false, missing: false, conflict: false, new: true, requiredBy: [] },
    { key: 'agent:x', kind: 'agent', id: 'x' },
  ],
};

test('a list answer reads into sorted rows and skips what is not a rule or skill', () => {
  const status = parseStatus(answer);
  assert.ok(status);
  assert.deepEqual(status.rows.map((r) => r.key), ['rule:utf8-no-bom', 'rule:kubernetes-safety', 'skill:startup']);
  assert.equal(status.rows.find((r) => r.id === 'kubernetes-safety')?.isNew, true);
  assert.equal(parseStatus({ nope: true }), null);
  assert.equal(statusSummary(status), 'Profile custom: 0 of 2 rules and 1 of 1 skills enabled.');
});

test('profiles, drafts and requests', () => {
  const rows = parseStatus(answer)!.rows;
  assert.deepEqual([...profileKeys(rows, 'recommended')].sort(), ['rule:utf8-no-bom', 'skill:startup']);
  assert.equal(profileKeys(rows, 'clean').size, 0);
  assert.deepEqual(requestFor(rows, new Set()), { profile: 'clean', withDeps: true });
  assert.deepEqual(requestFor(rows, new Set(rows.map((r) => r.key))), { profile: 'full', withDeps: true });
  assert.deepEqual(requestFor(rows, new Set(['skill:startup'])), { select: ['skill:startup'], withDeps: true });
  assert.deepEqual(draftChanges(rows, new Set(['rule:kubernetes-safety'])), { on: ['rule:kubernetes-safety'], off: ['skill:startup'] });
});

test('filter and groups', () => {
  const rows = parseStatus(answer)!.rows;
  assert.deepEqual(filterRows(rows, 'cluster').map((r) => r.id), ['kubernetes-safety']);
  assert.deepEqual(filterRows(rows, '', 'skill').map((r) => r.id), ['startup']);
  assert.deepEqual(groupRows(rows).map((g) => g.label), ['Rules · files', 'Rules · ops', 'Skills · core']);
});

test('a plan is put in words, blocked first', () => {
  const rows = parseStatus(answer)!.rows;
  const parsed = parsePlan({
    plan: { profile: 'custom', activate: ['rule:kubernetes-safety', 'skill:x'], deactivate: ['rule:utf8-no-bom'], addedDependencies: ['skill:x'], cascaded: [], blocked: [], enabledAfter: [] },
    applied: false,
  });
  assert.ok(parsed);
  assert.deepEqual(planLines(parsed.plan, rows), [
    'Switch on kubernetes-safety.',
    'Also switch on skill:x, which your choice needs.',
    'Switch off utf8-no-bom.',
    'Your changes to utf8-no-bom are kept in .ax/policy-inactive/ and come back when you switch it on again.',
  ]);
  const blocked = parsePlan({ plan: { blocked: [{ key: 'rule:kubernetes-safety', reason: 'needs skill:startup' }] } })!;
  assert.deepEqual(planLines(blocked.plan, rows), ['kubernetes-safety cannot change: needs skill:startup.']);
  assert.equal(parsePlan({}), null);
});

test('state labels', () => {
  const rows = parseStatus(answer)!.rows;
  assert.equal(stateLabel(rows.find((r) => r.id === 'utf8-no-bom')!), 'off, your changes kept');
  assert.equal(stateLabel(rows.find((r) => r.id === 'startup')!), 'on');
  assert.equal(stateLabel(rows.find((r) => r.id === 'kubernetes-safety')!), 'not selected');
});

test('group counts, group toggle and origin labels', () => {
  const rows = parseStatus({ components: [
    { key: 'rule:a', kind: 'rule', id: 'a', category: 'x', origin: 'template', version: '3', state: 'enabled' },
    { key: 'rule:b', kind: 'rule', id: 'b', category: 'x', origin: 'architecture-seed', state: 'available' },
  ] })!.rows;
  const draft = new Set(['rule:a']);
  assert.equal(groupCount(rows, draft), '1 of 2 on');
  assert.deepEqual([...toggleGroup(rows, draft)].sort(), ['rule:a', 'rule:b']);
  assert.deepEqual([...toggleGroup(rows, new Set(['rule:a', 'rule:b']))], []);
  assert.equal(originLabel(rows[0]!), 'ax template · v3');
  assert.equal(originLabel(rows[1]!), 'architecture seed');
});
