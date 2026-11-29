import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  NO_FILTER, countItems, draftFrom, draftProblem, filterFrom, filterItems, groupOptions, groupsFrom, itemArgument, resolveGroup, rulesFrom,
  sectionsOf, skillsFrom, sortItems, summaryOf, withGroups, readOnlyReason } from './policyModel.ts';

const RULES = {
  audits: {},
  rules: [
    { id: 'english-only', level: 'warning', enabled: true, alwaysApply: true, priority: 70, scope: 'project', tags: ['lang'], triggers: [], globs: [], body: '# English only\n\nAll docs stay English.' },
    { id: 'utf8-no-bom', level: 'CRITICAL', enabled: true, priority: 90, scope: 'project', tags: [], body: '# UTF-8\n\nNo BOM.' },
    { id: 'old', level: 'INFO', enabled: false, priority: 10, scope: 'company', body: 'Retired.' },
    { level: 'INFO' },
    'garbage',
  ],
};

test('rules are read defensively and get a summary from their body', () => {
  const rules = rulesFrom(RULES);
  assert.equal(rules.length, 3);
  assert.equal(rules[0]?.level, 'WARNING');
  assert.equal(rules[0]?.description, 'All docs stay English.');
  assert.equal(rulesFrom(null).length, 0);
  assert.equal(rulesFrom({ rules: 'x' }).length, 0);
});

test('skills come by name without bodies', () => {
  const skills = skillsFrom({ skills: [{ name: 'startup', description: 'Turn protocol', enabled: true }, { description: 'nameless' }] });
  assert.equal(skills.length, 1);
  assert.equal(skills[0]?.id, 'startup');
  assert.equal(skills[0]?.body, null);
});

test('filters combine', () => {
  const rules = rulesFrom(RULES);
  const ids = (list: { id: string }[]) => list.map((r) => r.id).sort();
  assert.deepEqual(ids(filterItems(rules, NO_FILTER)), ['english-only', 'old', 'utf8-no-bom']);
  assert.deepEqual(ids(filterItems(rules, { ...NO_FILTER, state: 'disabled' })), ['old']);
  assert.deepEqual(ids(filterItems(rules, { ...NO_FILTER, level: 'CRITICAL' })), ['utf8-no-bom']);
  assert.deepEqual(ids(filterItems(rules, { ...NO_FILTER, scope: 'company' })), ['old']);
  assert.deepEqual(ids(filterItems(rules, { ...NO_FILTER, text: 'LANG english' })), ['english-only']);
  assert.deepEqual(countItems(rules), { total: 3, enabled: 2, disabled: 1, critical: 1, always: 1 });
});

test('a stored filter from before groups still works', () => {
  const old = { text: '', level: 'all', state: 'all', scope: 'all' } as const;
  assert.equal(filterFrom(old).group, 'all');
  assert.equal(filterItems(rulesFrom(RULES), filterFrom(old)).length, 3);
});

test('switching an item on or off never moves it', () => {
  const rules = rulesFrom(RULES);
  for (const key of ['name', 'level', 'priority', 'scope'] as const) {
    for (const dir of ['asc', 'desc'] as const) {
      const before = sortItems(rules, { key, dir }).map((r) => r.id);
      const flipped = rules.map((r) => ({ ...r, enabled: !r.enabled }));
      assert.deepEqual(sortItems(flipped, { key, dir }).map((r) => r.id), before, `${key} ${dir}`);
    }
  }
  assert.deepEqual(sortItems(rules).map((r) => r.id), ['english-only', 'old', 'utf8-no-bom']);
  assert.deepEqual(sortItems(rules, { key: 'level', dir: 'asc' }).map((r) => r.id), ['utf8-no-bom', 'english-only', 'old']);
});

test('an item switched off under the On filter stays listed while kept', () => {
  const rules = rulesFrom(RULES).map((r) => (r.id === 'english-only' ? { ...r, enabled: false } : r));
  const on = { ...NO_FILTER, state: 'enabled' as const };
  assert.deepEqual(filterItems(rules, on).map((r) => r.id), ['utf8-no-bom']);
  assert.deepEqual(filterItems(rules, on, new Set(['english-only'])).map((r) => r.id).sort(), ['english-only', 'utf8-no-bom']);
});

const CATALOG = groupsFrom({
  groups: [
    { id: 'ungrouped', label: 'Ungrouped', order: 999, aliases: [] },
    { id: 'conventions', label: 'Conventions & style', order: 140, aliases: ['english-only', 'utf8-no-bom'] },
    { id: 'session-protocol', label: 'Session & protocol', order: 10, aliases: ['startup'] },
    { label: 'no id' },
  ],
});

test('groups resolve like the Command Center and sections follow the catalog', () => {
  assert.deepEqual(CATALOG.map((g) => g.id), ['session-protocol', 'conventions', 'ungrouped']);
  assert.equal(resolveGroup({ id: 'english-only', group: '', tags: [] }, CATALOG), 'conventions');
  assert.equal(resolveGroup({ id: 'x', group: '', tags: ['STARTUP'] }, CATALOG), 'session-protocol');
  assert.equal(resolveGroup({ id: 'x', group: 'made-up', tags: [] }, CATALOG), 'ungrouped');
  assert.equal(resolveGroup({ id: 'x', group: 'mine', tags: [] }, []), 'mine');
  const rules = withGroups(rulesFrom(RULES), CATALOG);
  const sections = sectionsOf(rules, 'group', { key: 'name', dir: 'asc' }, CATALOG);
  assert.deepEqual(sections.map((s) => [s.label, s.items.map((r) => r.id)]), [
    ['Conventions & style', ['english-only', 'utf8-no-bom']],
    ['Ungrouped', ['old']],
  ]);
  assert.deepEqual(groupOptions(rules, CATALOG).map((g) => [g.id, g.count]), [['conventions', 2], ['ungrouped', 1]]);
  assert.deepEqual(filterItems(rules, { ...NO_FILTER, group: 'ungrouped' }).map((r) => r.id), ['old']);
  assert.deepEqual(sectionsOf(rules, 'level', { key: 'name', dir: 'asc' }, CATALOG).map((s) => s.label), ['critical', 'warning', 'info']);
  assert.deepEqual(sectionsOf(rules, 'none', { key: 'name', dir: 'desc' }, CATALOG)[0]?.items.map((r) => r.id), ['utf8-no-bom', 'old', 'english-only']);
});

test('a draft round-trips into the save argument with project scope', () => {
  const [rule] = rulesFrom(RULES);
  assert.ok(rule);
  const draft = draftFrom(rule, rule.body ?? '');
  assert.equal(draftProblem('rule', draft), null);
  const arg = itemArgument('rule', { ...draft, triggers: ' a, b ,, c ' });
  assert.equal(arg.frontmatter.scope, 'project');
  assert.equal(arg.frontmatter.id, 'english-only');
  assert.deepEqual(arg.frontmatter.triggers, ['a', 'b', 'c']);
  const skill = itemArgument('skill', { ...draftFrom(null, 'Body'), id: 'my-skill', description: ' Does it ' });
  assert.equal(skill.frontmatter.name, 'my-skill');
  assert.equal(skill.frontmatter.description, 'Does it');
  assert.equal(skill.frontmatter.scope, 'project');
});

test('bad drafts are refused before anything is sent', () => {
  const base = draftFrom(null, 'text');
  assert.match(draftProblem('rule', base) ?? '', /id/);
  for (const id of ['../x', 'a/b', 'has space', '.hidden', 'x'.repeat(129)]) assert.ok(draftProblem('rule', { ...base, id }), id);
  assert.match(draftProblem('rule', { ...base, id: 'ok', priority: '101' }) ?? '', /Priority/);
  assert.match(draftProblem('skill', { ...base, id: 'ok', body: '  ' }) ?? '', /empty/);
  assert.equal(draftProblem('skill', { ...base, id: 'ok.v2_final-1' }), null);
});

test('summaries skip headings, quotes and tables', () => {
  assert.equal(summaryOf('# Title\n\n> note\n| a | b |\nThe **real** line.'), 'The real line.');
  assert.equal(summaryOf('# Only heading'), 'Only heading');
  assert.equal(summaryOf(''), '');
  assert.equal(summaryOf('# Shape\n\n```json\n{"a":1}\n```\nUse this shape.'), 'Use this shape.');
  assert.equal(summaryOf('```text\nonly code\n```'), '');
});

test('only project items can be changed remotely', () => {
  assert.equal(readOnlyReason({ scope: 'project', kind: 'rule' }), null);
  assert.match(readOnlyReason({ scope: 'private_user', kind: 'rule' }) ?? '', /private scope \(private_user\)/);
  assert.match(readOnlyReason({ scope: 'company', kind: 'skill' }) ?? '', /company scope.*project skills/);
});
