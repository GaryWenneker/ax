import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  deleteArgs, deleteAsk, draftChanged, draftOf, draftProblem, emptyDraft, emptyFilterText, filterRows, grantAsk, kindCounts, levelTone, listSummary,
  parseCapability, parseItem, parseList, parseManagers, revokeAsk, saveArgs, saveAsk, versionLabel, type GlobalItem,
} from './globalPolicyModel.ts';

const RULE = { kind: 'rule', id: 'no-secrets', frontmatter: { id: 'no-secrets', level: 'CRITICAL', enabled: true }, version: 3, changedMs: 5, copies: 2, problem: null };
const SKILL = { kind: 'skill', id: 'deploy', frontmatter: { name: 'deploy', description: 'How to deploy.', enabled: false }, version: 1, copies: 1, problem: null };
const GOT = {
  kind: 'rule',
  id: 'no-secrets',
  item: { frontmatter: { id: 'no-secrets', level: 'CRITICAL', alwaysApply: true, triggers: ['secret', 'token'], globs: ['**/*.env'], priority: 90, scope: 'company', tags: ['security'] }, body: 'Never commit secrets.\n', raw: '---\n---\n' },
  version: 3,
  copies: 2,
};
const item = (): GlobalItem => parseItem(GOT)!;

test('D1: what the credential may do is read, and anything unreadable means read only', () => {
  assert.deepEqual(parseCapability({ can: { read: true, manage: true, appoint: true }, reason: null }), { manage: true, appoint: true, reason: '' });
  assert.deepEqual(parseCapability({ can: { manage: true, appoint: false } }), { manage: true, appoint: false, reason: '' });
  const denied = parseCapability({ can: { manage: false, appoint: false }, reason: 'Only an owner can.' });
  assert.deepEqual(denied, { manage: false, appoint: false, reason: 'Only an owner can.' });
  // Appointing without managing does not exist; odd answers never grant.
  assert.equal(parseCapability({ can: { manage: false, appoint: true } }).appoint, false);
  for (const raw of [null, undefined, 'x', [], {}, { can: 'yes' }, { can: { manage: 'true' } }]) {
    const read = parseCapability(raw);
    assert.equal(read.manage, false);
    assert.equal(read.appoint, false);
    assert.match(read.reason, /owner or a global policy manager/);
  }
});

test('D1: the list is read, rules before skills, by id', () => {
  const rows = parseList({ items: [SKILL, { ...RULE, id: 'zeta' }, RULE] });
  assert.deepEqual(rows?.map((r) => `${r.kind}:${r.id}`), ['rule:no-secrets', 'rule:zeta', 'skill:deploy']);
  assert.deepEqual(rows?.[0], { kind: 'rule', id: 'no-secrets', summary: 'CRITICAL', level: 'CRITICAL', description: '', alwaysApply: false, enabled: true, version: 3, copies: 2, changedMs: 5, problem: '' });
  assert.deepEqual(rows?.[2], { kind: 'skill', id: 'deploy', summary: 'How to deploy.', level: '', description: 'How to deploy.', alwaysApply: false, enabled: false, version: 1, copies: 1, changedMs: 0, problem: '' });
  assert.deepEqual(parseList({ items: [] }), []);
  for (const raw of [null, 'x', [], {}, { items: {} }]) assert.equal(parseList(raw), null);
});

test('D1: odd rows are skipped or read safely, and a broken row keeps its problem', () => {
  assert.deepEqual(
    parseList({ items: ['x', { kind: 'other', id: 'a' }, { kind: 'rule', id: '' }, { kind: 'rule', id: 'broken', frontmatter: 7, version: -1, copies: 0, problem: 'not a rule' }] }),
    [{ kind: 'rule', id: 'broken', summary: '', level: '', description: '', alwaysApply: false, enabled: true, version: 0, copies: 1, changedMs: 0, problem: 'not a rule' }],
  );
});

test('D2: one item is read for editing', () => {
  assert.deepEqual(item(), { kind: 'rule', id: 'no-secrets', frontmatter: GOT.item.frontmatter, body: 'Never commit secrets.\n', version: 3, copies: 2 });
  for (const raw of [null, {}, { ...GOT, item: null }, { ...GOT, kind: 'x' }, { ...GOT, item: { frontmatter: {}, body: 7 } }, { ...GOT, item: { frontmatter: [], body: '' } }]) {
    assert.equal(parseItem(raw), null);
  }
});

test('D2: the form shows the item and a save keeps what the form does not show', () => {
  const draft = draftOf(item());
  assert.deepEqual(draft, { kind: 'rule', id: 'no-secrets', level: 'CRITICAL', description: '', alwaysApply: true, triggers: 'secret\ntoken', globs: '**/*.env', body: 'Never commit secrets.\n' });
  const args = saveArgs({ ...draft, level: 'WARNING', triggers: 'secret, key\n\n token ', body: 'New text.' }, item());
  assert.deepEqual(args, {
    action: 'save',
    kind: 'rule',
    item: {
      // priority and tags were not in the form and stay; scope is the server's to set.
      frontmatter: { id: 'no-secrets', level: 'WARNING', alwaysApply: true, triggers: ['secret', 'key', 'token'], globs: ['**/*.env'], priority: 90, tags: ['security'] },
      body: 'New text.',
    },
    expected_version: 3,
  });
});

test('D2: editing never renames, and a new item expects that nothing exists', () => {
  assert.equal((saveArgs({ ...draftOf(item()), id: 'other-name' }, item()).item as { frontmatter: { id: string } }).frontmatter.id, 'no-secrets');
  const skill = saveArgs({ ...emptyDraft('skill'), id: ' deploy ', description: ' How to deploy. ', body: 'Steps.' }, null);
  assert.deepEqual(skill, {
    action: 'save',
    kind: 'skill',
    item: { frontmatter: { name: 'deploy', description: 'How to deploy.', alwaysApply: false, triggers: [] }, body: 'Steps.' },
    expected_version: 0,
  });
});

test('D2: a draft that cannot be saved says why', () => {
  const rows = parseList({ items: [RULE, SKILL] })!;
  const rule = { ...emptyDraft('rule'), id: 'new-rule', body: 'Text.', alwaysApply: true };
  assert.equal(draftProblem(rule, rows, null), null);
  assert.match(draftProblem({ ...rule, id: ' ' }, rows, null)!, /Give the rule an id/);
  assert.match(draftProblem({ ...rule, id: 'Bad Name' }, rows, null)!, /lowercase letters/);
  assert.match(draftProblem({ ...rule, id: '../x' }, rows, null)!, /lowercase letters/);
  assert.match(draftProblem({ ...rule, id: 'no-secrets' }, rows, null)!, /exists already/);
  // A skill may share a rule's name, and the item being edited is not in its own way.
  assert.equal(draftProblem({ ...emptyDraft('skill'), id: 'no-secrets', description: 'd', body: 'b' }, rows, null), null);
  assert.equal(draftProblem(draftOf(item()), rows, item()), null);
  assert.match(draftProblem({ ...rule, level: 'LOUD' }, rows, null)!, /Choose a level/);
  // A rule that nothing brings in is refused before it reaches the server.
  assert.match(draftProblem({ ...rule, alwaysApply: false }, rows, null)!, /trigger or a file pattern/);
  assert.equal(draftProblem({ ...rule, alwaysApply: false, triggers: 'invoice' }, rows, null), null);
  assert.equal(draftProblem({ ...rule, alwaysApply: false, globs: '**/*.rs' }, rows, null), null);
  assert.match(draftProblem({ ...rule, body: ' \n' }, rows, null)!, /Write the text of the rule/);
  assert.match(draftProblem({ ...emptyDraft('skill'), id: 'x', body: 'b' }, rows, null)!, /Describe when/);
});

test('D3: a delete names the version that was shown', () => {
  assert.deepEqual(deleteArgs({ kind: 'skill', id: 'deploy', version: 4 }), { action: 'delete', kind: 'skill', id: 'deploy', expected_version: 4 });
});

test('D3: every change says that it reaches the whole machine', () => {
  const create = saveAsk('staging', { ...emptyDraft('rule'), id: 'new-rule' }, null);
  assert.equal(create.title, 'Create the global rule new-rule?');
  assert.equal(create.confirm, 'Create');
  assert.match(create.message, /every project on the machine behind staging/);
  const save = saveAsk('staging', draftOf(item()), item());
  assert.equal(save.title, 'Save the global rule no-secrets?');
  assert.equal(save.confirm, 'Save');
  const one = deleteAsk('staging', { kind: 'skill', id: 'deploy', copies: 1 });
  assert.match(one.message, /every project on the machine behind staging/);
  assert.doesNotMatch(one.message, /copies/);
  assert.match(deleteAsk('staging', { kind: 'rule', id: 'no-secrets', copies: 2 }).message, /All 2 global copies/);
});

test('D4: owners, managers and who could be appointed are read', () => {
  const read = parseManagers({
    owners: [{ memberId: 'o1', displayName: 'Olga' }],
    managers: [{ memberId: 'm1', displayName: 'Max', role: 'member', active: true, grantedBy: 'o1', grantedAt: '2026-01-02 03:04:05' }, { memberId: 'm2', role: 'readonly', active: false }, { displayName: 'nobody' }],
    candidates: [{ memberId: 'a1', displayName: 'Ada', role: 'admin' }],
  });
  assert.deepEqual(read, {
    owners: [{ memberId: 'o1', name: 'Olga', role: '' }],
    managers: [
      { memberId: 'm1', name: 'Max', role: 'member', active: true, grantedBy: 'o1', grantedAt: '2026-01-02 03:04:05' },
      { memberId: 'm2', name: 'm2', role: 'readonly', active: false, grantedBy: '', grantedAt: '' },
    ],
    candidates: [{ memberId: 'a1', name: 'Ada', role: 'admin' }],
  });
  assert.deepEqual(parseManagers({ managers: [] }), { owners: [], managers: [], candidates: [] });
  for (const raw of [null, {}, { managers: 'none' }]) assert.equal(parseManagers(raw), null);
});

test('D4: appointing and revoking say what the member can do afterwards', () => {
  const ada = { memberId: 'a1', name: 'Ada', role: 'admin' };
  const grant = grantAsk('staging', ada);
  assert.equal(grant.title, 'Appoint Ada as global policy manager?');
  assert.match(grant.message, /every project on the machine behind staging/);
  assert.equal(grant.confirm, 'Appoint');
  const revoke = revokeAsk('staging', ada);
  assert.equal(revoke.title, 'Revoke Ada as global policy manager?');
  assert.match(revoke.message, /at once/);
  assert.equal(revoke.confirm, 'Revoke');
});

test('the summary counts rules and skills', () => {
  assert.equal(listSummary([]), 'No global rule or skill exists yet.');
  assert.equal(listSummary(parseList({ items: [RULE, SKILL] })!), '1 global rule and 1 global skill.');
  assert.equal(listSummary(parseList({ items: [RULE, { ...RULE, id: 'b' }] })!), '2 global rules and 0 global skills.');
});

test('the list filters by kind and by every word of the search, case ignored', () => {
  const always = { ...RULE, id: 'always-on', frontmatter: { id: 'always-on', level: 'WARNING', alwaysApply: true, description: 'Plain English only.' } };
  const rows = parseList({ items: [RULE, SKILL, always] })!;
  assert.equal(rows.find((row) => row.id === 'always-on')?.alwaysApply, true);
  assert.equal(rows.find((row) => row.id === 'always-on')?.description, 'Plain English only.');
  assert.deepEqual(kindCounts(rows), { all: 3, rule: 2, skill: 1 });
  assert.deepEqual(kindCounts([]), { all: 0, rule: 0, skill: 0 });
  const ids = (kind: 'all' | 'rule' | 'skill', query: string) => filterRows(rows, kind, query).map((row) => row.id);
  assert.deepEqual(ids('all', ''), ['always-on', 'no-secrets', 'deploy']);
  assert.deepEqual(ids('rule', '  '), ['always-on', 'no-secrets']);
  assert.deepEqual(ids('skill', ''), ['deploy']);
  assert.deepEqual(ids('all', 'DEPLOY'), ['deploy']);
  assert.deepEqual(ids('all', 'critical'), ['no-secrets']);
  assert.deepEqual(ids('all', 'english plain'), ['always-on']);
  assert.deepEqual(ids('skill', 'secrets'), []);
  assert.deepEqual(ids('all', 'secrets nowhere'), []);
});

test('an empty filter result says what was looked for', () => {
  assert.equal(emptyFilterText('all', ' cents '), 'No global rule or skill matches \u201ccents\u201d.');
  assert.equal(emptyFilterText('skill', 'x'), 'No global skill matches \u201cx\u201d.');
  assert.equal(emptyFilterText('rule', ''), 'No global rule exists yet.');
});

test('levels get a tone and versions a short label', () => {
  assert.equal(levelTone('CRITICAL'), 'danger');
  assert.equal(levelTone('warning'), 'warn');
  assert.equal(levelTone('INFO'), 'info');
  assert.equal(levelTone(''), undefined);
  assert.equal(levelTone('LOUD'), undefined);
  assert.equal(versionLabel(9), 'v9');
  assert.equal(versionLabel(0), 'new');
});

test('a draft is changed only when a field differs from what was opened', () => {
  assert.equal(draftChanged(draftOf(item()), item()), false);
  assert.equal(draftChanged({ ...draftOf(item()), body: 'Other.' }, item()), true);
  assert.equal(draftChanged({ ...draftOf(item()), alwaysApply: false }, item()), true);
  assert.equal(draftChanged(emptyDraft('skill'), null), false);
  assert.equal(draftChanged({ ...emptyDraft('skill'), id: 'x' }, null), true);
});
